//! A diagnostic parent ring: each processor checks its successor at VM exit.
//!
//! Five seconds without a VMRUN trips exactly once. This deliberately is not
//! an idle-safe liveness test: a legitimate HLT, ACPI sleep or wait for SIPI
//! lasting five seconds can trip it. There is no sleep-progress heartbeat.
//! A parent that never exits cannot check its child, and a single-CPU machine
//! has no separate parent to render a report. This watchdog is for testing.
//!
//! The winning parent claims the crash report, requests one physical NMI from
//! its child, and waits at most 100 ms. Only the requested child captures;
//! other NMIs follow the existing forwarding or crash-freeze path.

use alloc::{boxed::Box, vec::Vec};
use core::{
    fmt::{self, Write},
    hint::spin_loop,
    sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};

use apic::{Command, Delivery, Target};
use clock::{Frequency, Kind};
use descriptors::Interrupt;
use spin::{Mutex, Once};
use vcpu::{
    Vcpu,
    watchdog::{Guest, Observation, Retired, State},
};
use x86_64::{VirtAddr, instructions::interrupts, registers::rflags::RFlags};

use crate::{Cause, Context, freeze, index, station, stations};

/// Nanoseconds without a VMRUN before a parent trips.
const STALE_NANOS: u64 = 5_000_000_000;
/// Nanoseconds allowed for the requested NMI to publish its capture.
const CAPTURE_NANOS: u64 = 100_000_000;
/// Stack return-address candidates retained.
const RETURNS: usize = 16;
/// Stack bytes examined, stopping earlier at an unmapped page.
const SCAN_BYTES: u64 = 4096;
/// A request that has no target.
const NOBODY: usize = usize::MAX;
/// Space reserved for the independently curated single-code summary.
const SUMMARY_LIMIT: usize = 2000;
/// Release metadata binds this identifier to the exact image hash and symbols.
const BUILD_ID: Option<&str> = option_env!("PULZAR_BUILD_ID");

/// Only one parent may diagnose a stale child.
static TRIPPED: AtomicBool = AtomicBool::new(false);
/// The only processor whose next NMI belongs to the watchdog.
static TARGET: AtomicUsize = AtomicUsize::new(NOBODY);
/// Publication of the child's completed sample.
static READY: AtomicBool = AtomicBool::new(false);
/// Whether the parent received the sample within its deadline.
static RECEIVED: AtomicBool = AtomicBool::new(false);
/// Whether hardware accepted the physical NMI command.
static SENT: AtomicBool = AtomicBool::new(false);
/// The one sample, written by the child and read by its parent.
static SAMPLE: Once<Sample> = Once::new();
/// What the parent observed before the diagnostic NMI could cause a new exit.
static SUSPECT: Once<(u64, Observation)> = Once::new();
/// The relocated image, as the loader described it.
static IMAGE: Once<Image> = Once::new();
/// Calibrated physical TSC units, fixed before any guest runs.
static TIMING: Once<Timing> = Once::new();
/// One bounded durable pre-port record per roster CPU, allocated at boot.
static PRE_PORT: Once<Box<[PortSlot]>> = Once::new();
/// Runtime feature discovery, saved before an NMI can interrupt its cache.
static PROCESSOR: Once<RuntimeProcessor> = Once::new();
/// One reporting-CPU capture, reused unchanged by detail and rotating summary.
static REPORT_CAPTURE: Once<ReportCapture> = Once::new();

/// Boot-time hardware discovery from the processor running this image.
struct RuntimeProcessor {
    identity: processor::Identity,
    features: processor::Features,
    signature: Option<u32>,
    thermal_eax: Option<u32>,
}

impl RuntimeProcessor {
    /// Raw optional-leaf absence remains distinct from a reported zero.
    fn capture() -> Self {
        const MAX_BASIC_LEAF: u32 = 0;
        const SIGNATURE_LEAF: u32 = 1;
        const THERMAL_LEAF: u32 = 6;
        let maximum = processor::cpuid(MAX_BASIC_LEAF, 0).eax;
        Self {
            identity: processor::identity(),
            features: processor::features(),
            signature: (maximum >= SIGNATURE_LEAF).then(|| processor::cpuid(SIGNATURE_LEAF, 0).eax),
            thermal_eax: (maximum >= THERMAL_LEAF).then(|| processor::cpuid(THERMAL_LEAF, 0).eax),
        }
    }
}

/// Image addresses used to report relocation-independent code offsets.
struct Image {
    base: VirtAddr,
    bytes: u64,
}

/// Calibrated timeout lengths.
struct Timing {
    frequency: Frequency,
    stale: u64,
    capture: u64,
}

/// The child's immutable NMI capture.
struct Sample {
    tsc: u64,
    end_tsc: u64,
    observation: Observation,
    rip: u64,
    rsp: u64,
    rflags: u64,
    stack: Stack,
    delivery: Option<vlapic::WatchdogStatus>,
    physical: Option<apic::WatchdogSnapshot>,
}

/// Last completed pre-port capture, written only by the CPU that sleeps.
#[derive(Clone, Copy)]
struct PrePort {
    sequence: u64,
    start_tsc: u64,
    end_tsc: u64,
    retired: Retired,
    access: svm::exit::IoAccess,
    progress: Observation,
    delivery: Option<vlapic::WatchdogStatus>,
    physical: Option<apic::WatchdogSnapshot>,
}

/// Readers never wait for a writer interrupted by their NMI.
struct PortSlot {
    attempts: AtomicU64,
    sample: Mutex<Option<PrePort>>,
}

impl PortSlot {
    /// No attempted or completed port capture.
    const fn new() -> Self {
        Self {
            attempts: AtomicU64::new(0),
            sample: Mutex::new(None),
        }
    }

    /// Retains the old completed record until the new payload is publishable.
    fn record(&self, capture: impl FnOnce(u64) -> PrePort) {
        let sequence = self.attempts.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        let sample = capture(sequence);
        if let Some(mut saved) = self.sample.try_lock() {
            *saved = Some(sample);
        }
    }

    /// One bounded read, with a previous record explicitly marked as previous.
    fn read(&self) -> PortRead {
        let before = self.attempts.load(Ordering::Acquire);
        let sample = self.sample.try_lock().map(|sample| *sample).ok_or(());
        let after = self.attempts.load(Ordering::Acquire);
        PortRead {
            sample,
            attempted: after,
            current: before == after
                && sample.as_ref().is_ok_and(|sample| {
                    sample
                        .as_ref()
                        .is_some_and(|sample| sample.sequence == after)
                }),
        }
    }
}

/// An error is a busy publication lock; an absent payload is never captured.
struct PortRead {
    sample: Result<Option<PrePort>, ()>,
    attempted: u64,
    current: bool,
}

/// Never captured from NMI: the reporting CPU gathers this after freeze.
struct ReportCapture {
    delivery: Option<vlapic::WatchdogStatus>,
    port: Option<PortRead>,
}

/// Bounded raw stack words and possible return addresses, not an unwind.
#[derive(Default)]
struct Stack {
    words: [u64; RETURNS],
    words_read: usize,
    returns: [u64; RETURNS],
    count: usize,
    scanned: bool,
}

/// Remembers the relocated image and the calibrated TSC before first entry.
///
/// Returns false if there is no calibrated invariant TSC; the watchdog then
/// stays unarmed rather than treating another counter's frequency as the TSC's.
#[must_use]
pub fn install(base: VirtAddr, bytes: u64) -> bool {
    IMAGE.call_once(|| Image { base, bytes });
    PROCESSOR.call_once(RuntimeProcessor::capture);
    if let Ok(roster) = cpu::roster() {
        PRE_PORT.call_once(|| {
            (0..roster.entries().len())
                .map(|_| PortSlot::new())
                .collect::<Vec<_>>()
                .into_boxed_slice()
        });
    }
    let Some(source) = clock::source().filter(|source| source.kind() == Kind::Tsc) else {
        return false;
    };
    let frequency = source.frequency();
    TIMING.call_once(|| Timing {
        frequency,
        stale: frequency.ticks_ceil(STALE_NANOS),
        capture: frequency.ticks_ceil(CAPTURE_NANOS),
    });
    true
}

/// Gives this vCPU the shared record its NMI handler and parent can read.
pub fn attach(vcpu: &mut Vcpu) {
    if let Some(station) = station() {
        vcpu.watch(&station.watchdog);
    }
}

/// Records the owning CPU immediately before its IF-masked port wait.
///
/// The exit handler supplies a safe shared borrow after retiring the guest
/// instruction. No NMI ever borrows that vCPU; readers see only this durable
/// copy. Every lock attempt is nonblocking, and neither interrupt delivery nor
/// timer ownership is changed. Hardware and remote CPUs can change shared
/// banks during the sweep, and the raw TSC reads are unordered.
pub fn record_pre_port(vcpu: &Vcpu) {
    if interrupts::are_enabled() {
        return;
    }
    let (Some(slot), Some(progress)) = (
        index().and_then(|index| PRE_PORT.get()?.get(index)),
        vcpu.watchdog(),
    ) else {
        return;
    };
    slot.record(|sequence| {
        let start_tsc = processor::timestamp();
        let retired = vcpu::watchdog::retired(vcpu);
        let progress = progress.observe();
        let physical = apic::local().ok().map(apic::LocalApic::watchdog_snapshot);
        let delivery = index().and_then(vlapic::watchdog_status);
        PrePort {
            sequence,
            start_tsc,
            end_tsc: processor::timestamp(),
            retired,
            access: svm::exit::IoAccess::from_bits(vcpu.control().exit_info_1),
            progress,
            physical,
            delivery,
        }
    });
}

/// Checks this processor's one child after every hardware VM exit.
pub(crate) fn check() {
    let (Some(me), Some(stations), Some(timing)) = (index(), stations(), TIMING.get()) else {
        return;
    };
    let Some(child) = child(me, stations.len()) else {
        return;
    };
    let Some(station) = stations.get(child) else {
        return;
    };
    if !stale(
        station.watchdog.last_vmrun_tsc(),
        processor::timestamp(),
        timing.stale,
    ) || TRIPPED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    interrupts::disable();
    if freeze::claim(Some(me)) != freeze::Claim::Owner {
        freeze::here(Some(me), x86_64::instructions::read_rip().as_u64(), 0);
    }
    SUSPECT.call_once(|| (processor::timestamp(), station.watchdog.observe()));
    // A pending request identifies the next NMI on this child. Hardware does
    // not attach a source tag to NMIs; an unrelated one racing the command
    // can satisfy the capture, as it can satisfy an ordinary crash freeze.
    TARGET.store(child, Ordering::Release);
    let sent = cpu::roster()
        .ok()
        .and_then(|roster| roster.entries().get(child))
        .is_some_and(|entry| {
            apic::local()
                .and_then(|local| {
                    local.send(Command::new(
                        Delivery::NonMaskable,
                        Target::One(entry.apic_id()),
                    ))
                })
                .is_ok()
        });
    SENT.store(sent, Ordering::Relaxed);
    let started = processor::timestamp();
    while processor::timestamp().wrapping_sub(started) < timing.capture {
        if READY.load(Ordering::Acquire) {
            RECEIVED.store(true, Ordering::Relaxed);
            break;
        }
        spin_loop();
    }
    crate::stop(Cause::Watchdog { child }, Context::NONE)
}

/// Captures only an outstanding watchdog request, otherwise changes nothing.
pub(crate) fn interrupt(interrupt: &Interrupt) {
    let requested = TARGET.load(Ordering::Acquire);
    if requested == NOBODY || index() != Some(requested) {
        return;
    }
    // Claimed before inspecting memory so a nested NMI cannot re-enter the
    // single-writer capture. It will follow the existing freeze path instead.
    if TARGET
        .compare_exchange(requested, NOBODY, Ordering::AcqRel, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let Some(station) = station() else {
        return;
    };
    let frame = interrupt.frame();
    let observation = station.watchdog.observe();
    let mut sample = Sample {
        tsc: processor::timestamp(),
        end_tsc: 0,
        observation,
        rip: frame.instruction_pointer.as_u64(),
        rsp: frame.stack_pointer.as_u64(),
        rflags: frame.cpu_flags.bits(),
        stack: Stack::default(),
        delivery: vlapic::watchdog_status(requested),
        physical: apic::local().ok().map(apic::LocalApic::watchdog_snapshot),
    };
    sample.end_tsc = processor::timestamp();
    if observation.guest_nmi.is_none() {
        // SAFETY: the NMI frame names this CPU's private host stack. This
        // handler never returns to the interrupted code, so references it
        // held are never used again; no other CPU executes on this stack.
        unsafe { scan(sample.rsp, &mut sample.stack) };
    }
    SAMPLE.call_once(|| sample);
    READY.store(true, Ordering::Release);
    freeze::here(
        Some(requested),
        frame.instruction_pointer.as_u64(),
        frame.stack_pointer.as_u64(),
    )
}

/// Deliberately wedges this processor with IF clear and GIF still set.
///
/// Reached only by the trusted-guest test hypercall after its VM exit. It
/// never invokes the reporter: this processor's parent must find the hang.
#[cold]
#[inline(never)]
pub fn test_hang() -> ! {
    interrupts::disable();
    loop {
        spin_loop();
    }
}

/// Whether a separate parent and a calibrated deadline exist for testing.
#[must_use]
pub fn testable() -> bool {
    TIMING.get().is_some() && stations().is_some_and(|stations| stations.len() > 1)
}

/// Curated single-code text, bounded to 2000 UTF-8 bytes including truncation.
///
/// Full registers and trace history belong in [`report`], never in this code.
pub(crate) fn summary(out: &mut impl Write, cause: &Cause<'_>) -> fmt::Result {
    let mut text = crate::buffer::Buffer::<SUMMARY_LIMIT>::new();
    if summary_text(&mut text, cause).is_err() {
        text.truncate();
    }
    out.write_str(text.text())?;
    if text.truncated() {
        Err(fmt::Error)
    } else {
        Ok(())
    }
}

/// Keeps the uncertainty statement ahead of optional diagnostic detail.
fn summary_text(out: &mut impl Write, cause: &Cause<'_>) -> fmt::Result {
    writeln!(
        out,
        "PULZAR diagnostic summary; full detail in numbered QR parts (serial optional)"
    )?;
    writeln!(
        out,
        "Not a root-cause finding; snapshots are not hardware/remote-CPU atomic."
    )?;
    identity(out)?;
    let Cause::Watchdog { child } = cause else {
        let reason = match cause {
            Cause::GuestDoubleFault => "guest double fault",
            Cause::GuestShutdown => "guest shutdown",
            Cause::InnerShutdown => "nested shutdown",
            Cause::DeliveryShutdown => "delivery shutdown",
            Cause::Requested => "requested test",
            Cause::Host(_) => "host exception",
            Cause::Panic(_) => "host panic",
            Cause::Stopped(_) => "processor stopped",
            Cause::Watchdog { .. } => "watchdog inactivity",
        };
        return writeln!(out, "Stop: {reason}; see full report for the message.");
    };
    writeln!(
        out,
        "Victim cpu {child}: >5 s without VMRUN, not proof of a lost timer."
    )?;
    if let Some((tsc, seen)) = SUSPECT.get() {
        writeln!(
            out,
            "Detection TSC {tsc:#x} {:?}/{:?} entry/exit seq {}/{} coherent={}",
            seen.state, seen.level, seen.entry_sequence, seen.exit_sequence, seen.coherent
        )?;
    }
    let sample = RECEIVED
        .load(Ordering::Relaxed)
        .then(|| SAMPLE.get())
        .flatten();
    let (shared, physical) = if let Some(sample) = sample {
        writeln!(
            out,
            "NMI TSC {:#x}..{:#x} host RIP {} guest-NMI={:?} record-coherent={}",
            sample.tsc,
            sample.end_tsc,
            Address(sample.rip),
            sample.observation.guest_nmi,
            sample.observation.coherent
        )?;
        (sample.delivery.as_ref(), sample.physical)
    } else {
        writeln!(
            out,
            "NMI sample unavailable; send accepted={}; remote shared reads only.",
            SENT.load(Ordering::Relaxed)
        )?;
        (
            REPORT_CAPTURE
                .get()
                .and_then(|capture| capture.delivery.as_ref()),
            None,
        )
    };
    summary_status(out, shared, physical)?;
    if let Some(port) = REPORT_CAPTURE
        .get()
        .and_then(|capture| capture.port.as_ref())
    {
        summary_port(out, port)?;
    } else {
        writeln!(out, "Pre-IN unavailable (not installed).")?;
    }
    Ok(())
}

/// The key wake/timer state, without full bitmaps or flight history.
fn summary_status(
    out: &mut impl Write,
    shared: Option<&vlapic::WatchdogStatus>,
    physical: Option<apic::WatchdogSnapshot>,
) -> fmt::Result {
    if let Some(state) = shared {
        writeln!(
            out,
            "Stored LVT={:#x} initial={:#x} divide={:#x} base={:#x} SVR={:#x} TPR/PPR={:x}/{:x}",
            state.timer_lvt,
            state.timer_initial,
            state.timer_divide,
            state.base,
            state.spurious,
            state.task_priority.get(),
            state.processor_priority.get()
        )?;
        let counts = [state.irr, state.isr, state.tmr, state.external]
            .map(|bank| bank.iter().map(|word| word.count_ones()).sum::<u32>());
        let valid = state
            .acceleration
            .and_then(|acceleration| acceleration.entry)
            .map(|entry| svm::avic::PhysicalApicEntry::from_bits(entry).valid());
        writeln!(
            out,
            "IRR/ISR/TMR/external counts={counts:?} NMI={} away={} AVIC valid/running={valid:?}/{:?} epoch={}->{}",
            state.nmis, state.away, state.is_running, state.epoch_start, state.epoch_end
        )?;
        writeln!(
            out,
            "Timer held={} due={:#x} stray={} failed={} vector={:?}",
            state.timer.held,
            state.timer.due,
            state.timer.stray,
            state.timer.failed,
            state.timer.vector.map(descriptors::Vector::number)
        )?;
        if let Some(deadlines) = state.timer.deadlines {
            writeln!(
                out,
                "Held-only next/arm={:x?}/{:x?} host(Vtpm,Xhci,External,Wait)={:x?}",
                deadlines.guest_next,
                deadlines.armed,
                deadlines.host.map(|(_, when)| when)
            )?;
            if deadlines.guest_initial.is_none() {
                writeln!(
                    out,
                    "Held-only None does not describe the physical guest timer."
                )?;
            }
        } else {
            writeln!(out, "Deadlines unavailable (try-lock busy).")?;
        }
    } else {
        writeln!(out, "Shared controller unavailable.")?;
    }
    if let Some(physical) = physical {
        let local = physical.local;
        writeln!(
            out,
            "Physical LVT={:#x} initial/current={:x}/{:x} deadline={:?}",
            local.lvt_timer,
            local.timer_initial_count,
            local.timer_current_count,
            physical.deadline
        )?;
    } else {
        writeln!(out, "Physical LAPIC unavailable (not sampled).")?;
    }
    Ok(())
}

/// One pre-IN line and its safely retired instruction, not the full sweep.
fn summary_port(out: &mut impl Write, read: &PortRead) -> fmt::Result {
    if let Ok(Some(sample)) = &read.sample {
        writeln!(
            out,
            "Pre-IN port={:x} seq={} latest={} raw TSC={:x}..{:x} IF(host)=0 {:?} VMCB={:x}",
            sample.access.port(),
            sample.sequence,
            read.current,
            sample.start_tsc,
            sample.end_tsc,
            sample.retired.level,
            sample.retired.guest.vmcb.as_u64()
        )?;
        let guest = sample.retired.guest;
        writeln!(
            out,
            "Retired RIP={:x} RFLAGS={:x} VGIF/en={}/{} shadow={} SW-GIF(recorded)={:?}; IN execution not proven.",
            guest.rip,
            guest.rflags,
            guest.interrupts.virtual_gif(),
            guest.interrupts.virtual_gif_enable(),
            guest.shadow.interrupt_shadow(),
            sample.progress.injection.software_gif
        )?;
        writeln!(
            out,
            "Pre-IN initial guest/physical/current={:x?}/{:x?}/{:x?}",
            sample.delivery.as_ref().map(|state| state.timer_initial),
            sample
                .physical
                .as_ref()
                .map(|state| state.local.timer_initial_count),
            sample
                .physical
                .as_ref()
                .map(|state| state.local.timer_current_count)
        )
    } else {
        writeln!(
            out,
            "Pre-IN unavailable (never completed or publication busy)."
        )
    }
}

/// The compiled build identifier and runtime addresses, not inferred filenames.
fn identity(out: &mut impl Write) -> fmt::Result {
    match BUILD_ID.filter(|id| !id.is_empty()) {
        Some(id) => writeln!(
            out,
            "build ID {id} (image/symbol binding in build metadata)"
        )?,
        None => writeln!(out, "build ID unavailable (PULZAR_BUILD_ID unset or empty)")?,
    }
    if let Some(image) = IMAGE.get() {
        writeln!(
            out,
            "image base {:#018x} bytes {:#x}",
            image.base.as_u64(),
            image.bytes
        )?;
    } else {
        writeln!(out, "image base/size unavailable")?;
    }
    if let Some(processor) = PROCESSOR.get() {
        let cpu = processor.identity;
        let features = processor.features;
        writeln!(
            out,
            "runtime CPU family/model/stepping={:x}/{:x}/{:x} features={:#x} MONITORX={} deadline={} invariant-TSC={}",
            cpu.family(),
            cpu.model(),
            cpu.stepping(),
            features.bits(),
            features.contains(processor::Features::MONITORX),
            features.contains(processor::Features::TSC_DEADLINE),
            features.contains(processor::Features::INVARIANT_TSC)
        )?;
        writeln!(
            out,
            "runtime CPUID.1:EAX={:#x?} CPUID.6:EAX={:#x?} (raw, not a C-state timer guarantee)",
            processor.signature, processor.thermal_eax
        )?;
    }
    if let Some(timing) = TIMING.get() {
        writeln!(out, "runtime physical TSC {} Hz", timing.frequency.hz())?;
    }
    Ok(())
}

/// Writes the image base and, for a watchdog stop, the child's capture.
pub(crate) fn report(out: &mut impl Write, cause: &Cause<'_>) -> fmt::Result {
    identity(out)?;
    if let Some(timing) = TIMING.get() {
        writeln!(
            out,
            "physical TSC {} Hz; watchdog 5000 ms, NMI wait 100 ms",
            timing.frequency.hz()
        )?;
    }
    let Cause::Watchdog { child } = cause else {
        return Ok(());
    };
    let captured = REPORT_CAPTURE.call_once(|| ReportCapture {
        delivery: if RECEIVED.load(Ordering::Relaxed) {
            SAMPLE.get().and_then(|sample| sample.delivery)
        } else {
            vlapic::watchdog_status(*child)
        },
        port: PRE_PORT
            .get()
            .and_then(|slots| slots.get(*child))
            .map(PortSlot::read),
    });
    writeln!(out, "-- watchdog child cpu {child}")?;
    writeln!(
        out,
        "inactivity detection, not proof of a missed deadline or root cause"
    )?;
    pre_port(out, captured.port.as_ref())?;
    if RECEIVED.load(Ordering::Relaxed)
        && let Some(sample) = SAMPLE.get()
    {
        sampled(out, sample)?;
    } else {
        writeln!(
            out,
            "child NMI capture unavailable; why it did not arrive is unknown"
        )?;
        writeln!(
            out,
            "no live victim host RIP/RSP/stack or physical LAPIC was sampled"
        )?;
        if !SENT.load(Ordering::Relaxed) {
            writeln!(out, "physical NMI command could not be sent")?;
        }
        writeln!(
            out,
            "-- victim shared controller state (parent read, not an NMI sample)"
        )?;
        delivery(out, captured.delivery.as_ref())?;
    }
    if let Some((tsc, seen)) = SUSPECT.get() {
        writeln!(
            out,
            "-- last recorded vCPU state at detection, read TSC {tsc:#x}"
        )?;
        recorded(out, seen)?;
    }
    Ok(())
}

/// The victim's NMI sample, explicitly separate from recorded guest state.
fn sampled(out: &mut impl Write, sample: &Sample) -> fmt::Result {
    writeln!(
        out,
        "NMI sweep unordered TSC start {:#x} end {:#x}; not hardware/remote-CPU atomic",
        sample.tsc, sample.end_tsc
    )?;
    if let Some((rip, level)) = sample.observation.guest_nmi {
        writeln!(
            out,
            "#VMEXIT(NMI): interrupted guest {level:?} RIP {rip:#018x}"
        )?;
        writeln!(
            out,
            "host NMI delivery RIP {} (resumption, not guest hang site)",
            Address(sample.rip)
        )?;
    } else {
        writeln!(out, "LIVE interrupted host RIP {}", Address(sample.rip))?;
    }
    writeln!(
        out,
        "sampled host RSP {:#018x} RFLAGS {:#x}",
        sample.rsp, sample.rflags
    )?;
    phase(out, &sample.observation)?;
    if sample.observation.guest_nmi.is_none() {
        stack(out, sample.rsp, &sample.stack)?;
    }
    writeln!(
        out,
        "-- last recorded vCPU state at NMI (not live guest registers)"
    )?;
    recorded(out, &sample.observation)?;
    writeln!(out, "-- victim controller state sampled in NMI")?;
    delivery(out, sample.delivery.as_ref())?;
    physical(out, sample.physical.as_ref())
}

/// The recorded phase and the last hardware entry and exit, with both levels.
fn recorded(out: &mut impl Write, seen: &Observation) -> fmt::Result {
    if !seen.coherent {
        writeln!(
            out,
            "record update interrupted or raced: fields may be from different observations"
        )?;
    }
    phase(out, seen)?;
    writeln!(
        out,
        "last entry TSC {:#x} seq {}; last exit TSC {:#x} seq {}",
        seen.last_vmrun_tsc, seen.entry_sequence, seen.last_vmexit_tsc, seen.exit_sequence
    )?;
    writeln!(
        out,
        "exit {} ({:#x}) EXITINFO1 {:#x} EXITINFO2 {:#x}",
        seen.last_exit,
        seen.last_exit.bits(),
        seen.info1,
        seen.info2
    )?;
    writeln!(
        out,
        "selected {:?} VMCB PA {:#x} host VA {:#x}",
        seen.level,
        seen.selected_vmcb.as_u64(),
        seen.selected_address
    )?;
    for (level, guest) in [("L1", seen.l1), ("L2", seen.l2), ("service", seen.service)] {
        if let Some(guest) = guest {
            guest_state(out, level, guest)?;
        } else if level != "service" {
            writeln!(out, "{level}: not recorded")?;
        }
    }
    writeln!(
        out,
        "software injection recorded TSC {:#x}: queued NMI {} blocked {}",
        seen.injection_tsc, seen.injection.nmis, seen.injection.nmi_blocked
    )?;
    writeln!(
        out,
        "software GIF {:?}, pending redelivery {:#x}",
        seen.injection.software_gif,
        seen.injection.interrupted.into_bits()
    )
}

/// A phase and exactly when the owning CPU entered it.
fn phase(out: &mut impl Write, seen: &Observation) -> fmt::Result {
    if seen.state == State::Guest {
        write!(out, "phase running {:?}", seen.level)?;
    } else {
        write!(out, "phase {}", seen.state)?;
    }
    writeln!(out, ", began TSC {:#x}", seen.phase_tsc)
}

/// One recorded guest's instruction and interrupt state.
fn guest_state(out: &mut impl Write, level: &str, guest: Guest) -> fmt::Result {
    let interrupts = guest.interrupts;
    writeln!(
        out,
        "{level}: recorded TSC {:#x}, VMCB PA {:#x}, RIP {:#018x}",
        guest.tsc,
        guest.vmcb.as_u64(),
        guest.rip
    )?;
    writeln!(
        out,
        "  RFLAGS {:#x} IF={} VGIF={} (enabled={}) shadow={}",
        guest.rflags,
        guest.rflags & RFlags::INTERRUPT_FLAG.bits() != 0,
        interrupts.virtual_gif(),
        interrupts.virtual_gif_enable(),
        guest.shadow.interrupt_shadow()
    )?;
    writeln!(
        out,
        "  V_IRQ={} V_NMI={} V_NMI_MASK={} (VNMI enabled={})",
        interrupts.virtual_irq_pending(),
        interrupts.virtual_nmi_pending(),
        interrupts.virtual_nmi_masked(),
        interrupts.virtual_nmi_enable()
    )?;
    writeln!(
        out,
        "  EVENTINJ {:#x} valid={} EXITINTINFO {:#x} valid={}",
        guest.event.into_bits(),
        guest.event.valid(),
        guest.interrupted.into_bits(),
        guest.interrupted.valid()
    )
}

/// Raw stack words and image-address candidates, kept distinct.
fn stack(out: &mut impl Write, rsp: u64, stack: &Stack) -> fmt::Result {
    if !stack.scanned {
        return writeln!(
            out,
            "stack unavailable (address space busy or stack unmapped)"
        );
    }
    writeln!(out, "live stack words from sampled RSP (not guest memory):")?;
    for (index, word) in stack.words.iter().take(stack.words_read).enumerate() {
        write!(out, "  [{:#x}] ", rsp + (index * size_of::<u64>()) as u64)?;
        if image_address(*word) {
            writeln!(out, "{}", Address(*word))?;
        } else {
            writeln!(out, "{word:#018x}")?;
        }
    }
    // Release images need not have frame pointers or unwind tables. Saved
    // pointers or stale frames can look like returns, so this is not a call chain.
    writeln!(
        out,
        "stack image-address candidates (NOT AN UNWIND; may include data): {}",
        stack.count
    )?;
    for (index, address) in stack.returns.iter().take(stack.count).enumerate() {
        writeln!(out, "  #{index} {}", Address(*address))?;
    }
    Ok(())
}

/// Writes one compact line for every vCPU, before the longer flight records.
pub(crate) fn census(out: &mut impl Write) -> fmt::Result {
    let Some(stations) = stations() else {
        return Ok(());
    };
    writeln!(out, "-- vCPU watchdog states")?;
    let now = processor::timestamp();
    for (index, station) in stations.iter().enumerate() {
        observation(out, index, &station.watchdog.observe(), now)?;
    }
    Ok(())
}

/// A host code address in both runtime and relocation-independent form.
pub(crate) struct Address(pub(crate) u64);

impl fmt::Display for Address {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{:#018x}", self.0)?;
        match IMAGE.get() {
            Some(image) => {
                let rva = i128::from(self.0) - i128::from(image.base.as_u64());
                write!(out, " (RVA {rva:+#x})")
            }
            None => out.write_str(" (RVA unavailable)"),
        }
    }
}

/// The successor in the fixed ring, with no self-directed NMI.
fn child(parent: usize, count: usize) -> Option<usize> {
    if count < 2 || parent >= count {
        None
    } else if parent + 1 == count {
        Some(0)
    } else {
        Some(parent + 1)
    }
}

/// A guest that has actually been entered and has passed its deadline.
fn stale(last: u64, now: u64, deadline: u64) -> bool {
    // Saturation also avoids treating a peer's slightly later TSC sample as
    // an almost-u64::MAX age. The calibrated clock assumes synchronized TSCs.
    last != 0 && now.saturating_sub(last) > deadline
}

/// One processor's state, its actual guest-entry age and its last exit.
fn observation(out: &mut impl Write, index: usize, seen: &Observation, now: u64) -> fmt::Result {
    if seen.state == State::Guest {
        write!(out, "cpu {index}: running {:?}, VMRUN ", seen.level)?;
    } else {
        write!(out, "cpu {index}: {}, VMRUN ", seen.state)?;
    }
    match (seen.last_vmrun_tsc, TIMING.get()) {
        (0, _) => write!(out, "never")?,
        (last, Some(timing)) => {
            let millis = timing.frequency.nanos(now.saturating_sub(last)) / 1_000_000;
            write!(out, "{millis} ms ago")?;
        }
        (_, None) => write!(out, "age uncalibrated")?,
    }
    writeln!(
        out,
        ", exit {} ({:#x})",
        seen.last_exit,
        seen.last_exit.bits()
    )
}

/// The victim's shared interrupt controller, never the reporting CPU's.
fn delivery(out: &mut impl Write, delivery: Option<&vlapic::WatchdogStatus>) -> fmt::Result {
    let Some(delivery) = delivery else {
        return writeln!(out, "victim shared controller unavailable");
    };
    writeln!(
        out,
        "IsRunning={:?} away={} vIRR_nonzero={} queued NMI={}",
        delivery.is_running,
        delivery.away,
        delivery.irr.iter().any(|word| *word != 0),
        delivery.nmis
    )?;
    writeln!(
        out,
        "shared APIC_BASE {:#x} SVR {:#x} TPR {:#x} PPR(computed) {:#x} state {:?}",
        delivery.base,
        delivery.spurious,
        delivery.task_priority.get(),
        delivery.processor_priority.get(),
        delivery.state
    )?;
    writeln!(
        out,
        "reset epoch {} -> {}; news {} -> {}; summons {}; ledger {:?}",
        delivery.epoch_start,
        delivery.epoch_end,
        delivery.news_start,
        delivery.news_end,
        delivery.summons,
        delivery.ledger
    )?;
    writeln!(
        out,
        "shared fields are independent reads; equal epochs/news do not prove atomicity"
    )?;
    acceleration(out, delivery.acceleration)?;
    writeln!(out, "backing page PA {:#x}", delivery.backing_page.as_u64())?;
    bank(out, "backing IRR", &delivery.irr)?;
    bank(out, "backing ISR", &delivery.isr)?;
    bank(out, "backing TMR", &delivery.tmr)?;
    bank(out, "legacy external", &delivery.external)?;
    writeln!(
        out,
        "guest STORED timer LVT {:#x} divide {:#x} initial {:#x}; physical report bits not overlaid",
        delivery.timer_lvt, delivery.timer_divide, delivery.timer_initial
    )?;
    writeln!(
        out,
        "host owns timer={} due_mask={:#x} stray={} failed={} host vector={:?}",
        delivery.timer.held,
        delivery.timer.due,
        delivery.timer.stray,
        delivery.timer.failed,
        delivery.timer.vector
    )?;
    if let Some(deadlines) = delivery.timer.deadlines {
        writeln!(
            out,
            "timer flags precede try-locked sample TSC {:#x}; not an aggregate atomic observation",
            deadlines.sampled_at
        )?;
        writeln!(
            out,
            "private held guest: origin={:#x?} initial={:#x?} remaining={:#x?} deadline={:#x?} waiting={}",
            deadlines.guest_origin,
            deadlines.guest_initial,
            deadlines.guest_remaining,
            deadlines.guest_deadline,
            deadlines.waiting
        )?;
        writeln!(
            out,
            "private initial is not the guest-visible programmed initial shadow"
        )?;
        writeln!(
            out,
            "host-held bookkeeping in physical TSC: guest next={:#x?} cached arm={:#x?}",
            deadlines.guest_next, deadlines.armed
        )?;
        for (source, deadline) in deadlines.host {
            writeln!(out, "  host {source:?}: {deadline:#x?}")?;
        }
        if deadlines.guest_initial.is_none() {
            writeln!(
                out,
                "locked keeper absent: None is not evidence of a stopped physical guest timer"
            )?;
        }
    } else {
        writeln!(out, "guest/host deadlines unavailable (timer lock busy)")?;
    }
    Ok(())
}

/// The raw physical-table entry is one read; absence never means not-running.
fn acceleration(out: &mut impl Write, acceleration: Option<vlapic::Acceleration>) -> fmt::Result {
    let Some(acceleration) = acceleration else {
        return writeln!(
            out,
            "AVIC unavailable: no provisioned machine/table (running unknown)"
        );
    };
    writeln!(
        out,
        "AVIC table PA {:#x} max {} IPI-virtual={} demoted={} withheld={}",
        acceleration.physical_table.as_u64(),
        acceleration.max_index,
        acceleration.ipi_virtual,
        acceleration.demoted,
        acceleration.withheld
    )?;
    if let Some(raw) = acceleration.entry {
        let entry = svm::avic::PhysicalApicEntry::from_bits(raw);
        writeln!(
            out,
            "AVIC raw entry {raw:#x}: valid={} running={} host-id={} backing PA {:#x}",
            entry.valid(),
            entry.is_running(),
            entry.host_apic_id(),
            entry.backing_page_address().as_u64()
        )
    } else {
        writeln!(
            out,
            "AVIC entry unavailable: target index absent (valid/running unknown)"
        )
    }
}

/// The physical registers sampled on the child, not readable remotely.
fn physical(out: &mut impl Write, physical: Option<&apic::WatchdogSnapshot>) -> fmt::Result {
    let Some(physical) = physical else {
        return writeln!(out, "victim physical LAPIC unavailable (not sampled)");
    };
    let local = &physical.local;
    writeln!(
        out,
        "physical LAPIC APIC_BASE {:#x?} SVR {:#x} TPR {:#x} PPR {:#x}",
        physical.base, local.spurious, local.task_priority, local.processor_priority
    )?;
    bank(out, "physical IRR", &local.interrupt_request)?;
    bank(out, "physical ISR", &local.in_service)?;
    bank(out, "physical TMR", &local.trigger_mode)?;
    writeln!(
        out,
        "physical timer LVT {:#x} divide {:#x} initial {:#x} current {:#x}",
        local.lvt_timer, local.timer_divide, local.timer_initial_count, local.timer_current_count
    )?;
    writeln!(out, "physical timer TSC deadline {:?}", physical.deadline)
}

/// The last durable candidate for the final port readiness check.
fn pre_port(out: &mut impl Write, read: Option<&PortRead>) -> fmt::Result {
    let Some(read) = read else {
        return writeln!(
            out,
            "pre-Port-IN snapshot unavailable (storage not installed)"
        );
    };
    port_read(out, read)
}

/// A completed copy remains useful even if a newer attempt was interrupted.
fn port_read(out: &mut impl Write, read: &PortRead) -> fmt::Result {
    writeln!(
        out,
        "-- last pre-Port-IN snapshot; attempted sequence {}",
        read.attempted
    )?;
    let sample = match &read.sample {
        Ok(Some(sample)) => sample,
        Ok(None) => return writeln!(out, "no completed pre-port capture"),
        Err(()) => return writeln!(out, "pre-port publication lock busy; not waited for"),
    };
    writeln!(
        out,
        "sequence {} completed-copy=true latest-attempt={} unordered TSC start {:#x} end {:#x}",
        sample.sequence, read.current, sample.start_tsc, sample.end_tsc
    )?;
    writeln!(
        out,
        "host IF=0; hardware/remote-CPU atomic=false; does not prove IN executed"
    )?;
    writeln!(
        out,
        "port {:#x} operand bytes {:?}",
        sample.access.port(),
        sample.access.operand_bytes()
    )?;
    writeln!(
        out,
        "retired selected {:?} VMCB PA {:#x} host VA {:#x}; entry seq {} exit seq {} progress-coherent={}",
        sample.retired.level,
        sample.retired.guest.vmcb.as_u64(),
        sample.retired.selected_address.as_u64(),
        sample.progress.entry_sequence,
        sample.progress.exit_sequence,
        sample.progress.coherent
    )?;
    guest_state(out, "retired selected guest", sample.retired.guest)?;
    writeln!(
        out,
        "software GIF {:?} from injection record TSC {:#x}, not a fresh software-state borrow",
        sample.progress.injection.software_gif, sample.progress.injection_tsc
    )?;
    delivery(out, sample.delivery.as_ref())?;
    physical(out, sample.physical.as_ref())
}

/// Eight 32-bit banks, ordered from vectors 0..31 to vectors 224..255.
fn bank(out: &mut impl Write, name: &str, words: &[u32; apic::VECTOR_WORDS]) -> fmt::Result {
    write!(out, "{name} (low vectors first):")?;
    for word in words {
        write!(out, " {word:08x}")?;
    }
    writeln!(out)
}

/// Scans only mapped chunk RAM, without ever waiting for the address space.
///
/// # Safety
///
/// `rsp` must be this CPU's interrupted private host stack. The interrupted
/// code must never resume or use its outstanding stack references again, and
/// no other processor may access that stack while it is inspected.
unsafe fn scan(rsp: u64, stack: &mut Stack) {
    if !rsp.is_multiple_of(size_of::<u64>() as u64) {
        return;
    }
    let _ = paging::try_with(|space| {
        let base = space.frames().chunk_base().as_u64();
        for offset in (0..SCAN_BYTES).step_by(size_of::<u64>()) {
            let Some(address) = rsp
                .checked_add(offset)
                .and_then(|at| VirtAddr::try_new(at).ok())
            else {
                break;
            };
            let Ok(phys) = space.translate(address) else {
                break;
            };
            if phys.as_u64().wrapping_sub(base) >= paging::chunk::CHUNK_SIZE {
                break;
            }
            let mut bytes = [0; size_of::<u64>()];
            // SAFETY: the non-blocking address-space guard prevents unmapping;
            // the word translates to reserved chunk RAM, never MMIO, and is
            // aligned so it cannot cross a page or the chunk's end. The caller
            // guarantees no other CPU accesses the stack and its interrupted
            // references are never used again. The existing opaque read
            // boundary copies machine bytes, including unused stack slots,
            // without creating a Rust reference to the stack.
            if unsafe { space.direct_map().read(phys, &mut bytes) }.is_err() {
                break;
            }
            let value = u64::from_le_bytes(bytes);
            stack.scanned = true;
            if let Some(word) = stack.words.get_mut(stack.words_read) {
                *word = value;
                stack.words_read += 1;
            }
            if image_address(value) {
                let Some(slot) = stack.returns.get_mut(stack.count) else {
                    break;
                };
                *slot = value;
                stack.count += 1;
                if stack.count == RETURNS {
                    break;
                }
            }
        }
    });
}

/// Whether a stack word could be an address in the relocated image.
fn image_address(address: u64) -> bool {
    IMAGE.get().is_some_and(|image| {
        address
            .checked_sub(image.base.as_u64())
            .is_some_and(|rva| rva < image.bytes)
    })
}

#[cfg(test)]
mod tests {
    //! The diagnostic ring and the exact calibrated timeout boundary.

    use alloc::string::String;

    use clock::Frequency;
    use svm::{Event, ExitCode, InterruptState, control::InterruptControl};
    use vcpu::watchdog::{Guest, Level, Progress, State};
    use x86_64::{PhysAddr, VirtAddr};

    use super::{IMAGE, Image, STALE_NANOS, Sample, Stack, child, sampled, stale};

    #[test]
    fn every_cpu_has_one_parent_and_one_distinct_child() {
        for count in 2..128 {
            let mut parents = alloc::vec![0; count];
            for parent in 0..count {
                let child = child(parent, count).unwrap();
                assert_ne!(child, parent);
                parents[child] += 1;
            }
            assert!(parents.into_iter().all(|parents| parents == 1));
            assert_eq!(child(count - 1, count), Some(0));
        }
        assert_eq!(child(0, 0), None);
        assert_eq!(child(0, 1), None);
        assert_eq!(child(2, 2), None);
    }

    #[test]
    fn only_an_entered_cpu_more_than_five_seconds_old_is_stale() {
        let ticks = Frequency::from_hz(3_600_000_000)
            .unwrap()
            .ticks_ceil(STALE_NANOS);
        assert_eq!(ticks, 18_000_000_000);
        assert!(!stale(0, ticks + 100, ticks));
        assert!(!stale(100, 99, ticks));
        assert!(!stale(100, 100 + ticks, ticks));
        assert!(stale(100, 101 + ticks, ticks));
    }

    /// A synthetic capture that requires no privileged instructions.
    fn sample() -> Sample {
        let base = VirtAddr::new(0xffff_8000_0000_0000);
        IMAGE.call_once(|| Image {
            base,
            bytes: 0x1000,
        });
        let mut seen = Progress::new(|| {}).observe();
        seen.state = State::Exit;
        seen.phase_tsc = 42;
        seen.last_exit = ExitCode::CPUID;
        seen.info1 = 0x1111;
        seen.info2 = 0x2222;
        let guest = Guest {
            tsc: 42,
            vmcb: PhysAddr::new(0x1000),
            rip: 0x1234,
            rflags: 0x202,
            interrupts: InterruptControl::new()
                .with_virtual_gif_enable(true)
                .with_virtual_gif(true),
            shadow: InterruptState::new(),
            event: Event::nmi(),
            interrupted: Event::none(),
        };
        seen.l1 = Some(guest);
        seen.l2 = Some(Guest {
            rip: 0x5678,
            ..guest
        });
        let mut stack = Stack {
            scanned: true,
            count: 1,
            words_read: 1,
            ..Stack::default()
        };
        stack.words[0] = base.as_u64() + 0x222;
        stack.returns[0] = stack.words[0];
        Sample {
            tsc: 43,
            end_tsc: 44,
            observation: seen,
            rip: base.as_u64() + 0x120,
            rsp: 0x2000,
            rflags: 2,
            stack,
            delivery: Some(shared()),
            physical: Some(apic::WatchdogSnapshot {
                base: Some(0xfee0_0800),
                local: apic::LocalState::default(),
                deadline: apic::DeadlineSample::Unsupported,
            }),
        }
    }

    /// Controller fields whose table entry and running provenance agree.
    fn shared() -> vlapic::WatchdogStatus {
        let page = PhysAddr::new(0x3000);
        let entry = svm::avic::PhysicalApicEntry::new()
            .with_valid(true)
            .with_is_running(true)
            .with_backing_page_address(page);
        vlapic::WatchdogStatus {
            is_running: Some(true),
            acceleration: Some(vlapic::Acceleration {
                register_page: page,
                physical_table: PhysAddr::new(0x4000),
                logical_table: PhysAddr::new(0x5000),
                max_index: 15,
                ipi_virtual: true,
                demoted: false,
                withheld: false,
                entry: Some(entry.into_bits()),
            }),
            base: 0xfee0_0800,
            spurious: 0x1ff,
            task_priority: vlapic::Priority::NONE,
            processor_priority: vlapic::Priority::NONE,
            state: vlapic::State::ACCEPTING,
            epoch_start: 2,
            epoch_end: 2,
            news_start: 10,
            news_end: 10,
            summons: 1,
            ledger: vlapic::Ledger::Deferred {
                owed: 1,
                released: 2,
                abandoned: 3,
                strandings: 4,
                phantoms: 5,
            },
            away: true,
            backing_page: page,
            irr: [1; apic::VECTOR_WORDS],
            isr: [2; apic::VECTOR_WORDS],
            tmr: [3; apic::VECTOR_WORDS],
            external: [4; apic::VECTOR_WORDS],
            nmis: 1,
            timer_lvt: 0x200f0,
            timer_divide: 1,
            timer_initial: 0x1234,
            timer: vlapic::WatchdogTimer {
                held: true,
                due: 1,
                stray: true,
                failed: false,
                vector: Some(descriptors::Vector::new(0xfd)),
                deadlines: Some(vlapic::WatchdogDeadlines {
                    sampled_at: 42,
                    guest_origin: Some(0x1234),
                    guest_initial: Some(0x2345),
                    guest_remaining: Some(0x123),
                    guest_deadline: None,
                    waiting: false,
                    host: vlapic::HostSource::ALL.map(|source| (source, Some(0x4444))),
                    guest_next: Some(0x5555),
                    armed: Some(0x4444),
                }),
            },
        }
    }

    #[test]
    fn the_victim_report_distinguishes_live_and_recorded_and_carries_the_diagnostics() {
        let mut sample = sample();
        let mut text = String::new();
        sampled(&mut text, &sample).unwrap();
        for wanted in [
            "LIVE interrupted host RIP 0xffff800000000120 (RVA +0x120)",
            "sampled host RSP",
            "live stack words",
            "RVA +0x222",
            "phase in exit handler, began TSC 0x2a",
            "not live guest registers",
            "last entry TSC",
            "last exit TSC",
            "seq",
            "EXITINFO1 0x1111 EXITINFO2 0x2222",
            "VMCB PA",
            "L1: recorded",
            "L2: recorded",
            "IF=true VGIF=true",
            "shadow=",
            "V_IRQ=",
            "V_NMI=",
            "V_NMI_MASK=",
            "EVENTINJ",
            "EXITINTINFO",
            "IsRunning=Some(true) away=true",
            "queued NMI=",
            "backing IRR",
            "backing ISR",
            "physical LAPIC APIC_BASE",
            "PPR",
            "physical IRR",
            "physical ISR",
            "physical timer LVT",
            "host Vtpm:",
            "guest next=Some(",
            "cached arm=Some(",
            "legacy external",
            "backing TMR",
            "physical TMR",
            "reset epoch 2 -> 2",
            "stray=true",
            "host vector=",
            "STORED timer LVT",
            "not overlaid",
            "NOT AN UNWIND",
            "TSC deadline Unsupported",
        ] {
            assert!(text.contains(wanted), "missing {wanted} in {text}");
        }
        assert!(text.len() < crate::render::REPORT_BYTES);
        sample.observation.guest_nmi = Some((0x5678, Level::L2));
        text.clear();
        sampled(&mut text, &sample).unwrap();
        assert!(text.contains("#VMEXIT(NMI): interrupted guest L2 RIP 0x0000000000005678"));
        assert!(text.contains("resumption, not guest hang site"));
        assert!(!text.contains("LIVE interrupted host RIP"));
    }

    #[test]
    fn a_timeout_never_labels_recorded_state_as_a_live_sample() {
        let mut text = String::new();
        super::report(&mut text, &crate::Cause::Watchdog { child: 3 }).unwrap();
        assert!(text.contains("child NMI capture unavailable"));
        assert!(text.contains("no live victim host RIP/RSP/stack"));
        assert!(!text.contains("LIVE interrupted host RIP"));
    }

    /// A safe-point record assembled without running firmware instructions.
    fn pre_port(sequence: u64) -> super::PrePort {
        let sample = sample();
        super::PrePort {
            sequence,
            start_tsc: 40,
            end_tsc: 42,
            retired: vcpu::watchdog::Retired {
                level: Level::L1,
                selected_address: VirtAddr::new(0xffff_8000_0000_5000),
                guest: sample.observation.l1.unwrap(),
            },
            access: svm::exit::IoAccess::new().with_port(0x415),
            progress: sample.observation,
            delivery: sample.delivery,
            physical: sample.physical,
        }
    }

    #[test]
    fn pre_port_keeps_the_previous_complete_copy_during_a_new_attempt() {
        let slot = super::PortSlot::new();
        assert!(matches!(slot.read().sample, Ok(None)));
        slot.record(pre_port);
        assert!(slot.read().current);
        slot.record(|sequence| {
            let seen = slot.read();
            assert_eq!(seen.sample.unwrap().unwrap().sequence, 1);
            assert_eq!(seen.attempted, 2);
            assert!(!seen.current);
            pre_port(sequence)
        });
        let read = slot.read();
        assert_eq!(read.sample.unwrap().unwrap().sequence, 2);
        assert!(read.current);
        let guard = slot.sample.lock();
        assert!(
            slot.read().sample.is_err(),
            "a reader must never wait for publication"
        );
        drop(guard);
        let mut text = String::new();
        super::port_read(&mut text, &read).unwrap();
        for label in [
            "completed-copy=true",
            "latest-attempt=true",
            "unordered TSC start",
            "host IF=0",
            "hardware/remote-CPU atomic=false",
            "retired selected",
            "software GIF",
            "legacy external",
            "private held guest",
            "not the guest-visible programmed initial shadow",
        ] {
            assert!(text.contains(label), "missing {label}");
        }
    }

    #[test]
    fn all_deadline_availability_states_are_printed_without_inventing_raw_zero() {
        for deadline in [
            apic::DeadlineSample::Unsupported,
            apic::DeadlineSample::ModeUnsampled,
            apic::DeadlineSample::Sampled(0),
            apic::DeadlineSample::Sampled(u64::MAX),
        ] {
            let physical = apic::WatchdogSnapshot {
                base: None,
                local: apic::LocalState::default(),
                deadline,
            };
            let mut text = String::new();
            super::physical(&mut text, Some(&physical)).unwrap();
            assert!(text.contains(&alloc::format!("TSC deadline {deadline:?}")));
        }
    }

    #[test]
    fn a_single_code_summary_is_bounded_and_not_the_full_dump() {
        let reason = "x".repeat(10_000);
        for cause in [
            crate::Cause::Watchdog { child: usize::MAX },
            crate::Cause::Panic(&reason),
        ] {
            let mut text = String::new();
            super::summary(&mut text, &cause).unwrap();
            assert!(text.len() <= 2000);
            assert!(text.contains("Not a root-cause finding"));
            assert!(!text.contains("low vectors first"));
            assert!(!text.contains("xxxxxxxx"));
        }
        let mut sample = pre_port(u64::MAX);
        sample.start_tsc = u64::MAX;
        sample.end_tsc = u64::MAX;
        sample.retired.guest.rip = u64::MAX;
        sample.retired.guest.rflags = u64::MAX;
        let mut text = String::new();
        super::summary_status(&mut text, sample.delivery.as_ref(), sample.physical).unwrap();
        super::summary_port(
            &mut text,
            &super::PortRead {
                sample: Ok(Some(sample)),
                attempted: u64::MAX,
                current: true,
            },
        )
        .unwrap();
        assert!(
            text.len() < 1300,
            "summary payload left no room for identity: {}",
            text.len()
        );
    }

    #[test]
    fn build_identity_is_explicit_and_summary_bytes_do_not_change_between_rotations() {
        let _ = sample();
        let mut identity = String::new();
        super::identity(&mut identity).unwrap();
        match super::BUILD_ID.filter(|id| !id.is_empty()) {
            Some(id) => assert!(identity.contains(&alloc::format!("build ID {id}"))),
            None => assert!(identity.contains("build ID unavailable")),
        }
        assert!(identity.contains("image base 0xffff800000000000 bytes 0x1000"));
        let mut first = String::new();
        super::summary(&mut first, &crate::Cause::Requested).unwrap();
        assert!(first.contains("numbered QR parts (serial optional)"));
        for _ in 0..16 {
            let mut next = String::new();
            super::summary(&mut next, &crate::Cause::Requested).unwrap();
            assert_eq!(next, first);
        }
    }
}
