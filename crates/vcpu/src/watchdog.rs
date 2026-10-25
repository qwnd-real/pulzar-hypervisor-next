//! A processor's watchdog observations, shared without borrowing its vCPU.
//!
//! The exit's RIP and level are published before STGI, so an NMI that ended
//! a guest can be reported as a guest interruption rather than as the host's
//! world switch. Only the owning processor writes these observations. Readers
//! use atomics because another processor may have stopped making progress.

use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering, fence};

use svm::{ControlArea, Event, ExitCode, InterruptState, SaveArea, control::InterruptControl};
use x86_64::{PhysAddr, VirtAddr};

use crate::Vcpu;

/// The small execution context attached to diagnostic transition records.
#[derive(Clone, Copy, Debug)]
pub struct Execution {
    /// Physical address selected by the last recorded hardware entry or exit,
    /// or zero before either has been recorded.
    pub selected_vmcb: PhysAddr,
    /// Guest level of that selected block.
    pub level: Level,
    /// Last completed hardware exit sequence.
    pub exit_sequence: u64,
    /// Whether all fields came from one completed publication or
    /// initialization.
    pub coherent: bool,
}

/// Selected guest state copied by its owner after instruction retirement.
#[derive(Clone, Copy, Debug)]
pub struct Retired {
    /// The guest whose instruction requested the wait.
    pub level: Level,
    /// Address of its selected control area in the host.
    pub selected_address: VirtAddr,
    /// Its VMCB fields, borrowed safely rather than inspected from an NMI.
    pub guest: Guest,
}

/// Copies the selected guest while the owning exit handler safely borrows it.
#[must_use]
pub fn retired(vcpu: &Vcpu) -> Retired {
    let (run, _) = vcpu.watched();
    Retired {
        level: run.level,
        selected_address: VirtAddr::from_ptr(run.control),
        guest: guest(&run, processor::timestamp()),
    }
}

/// What the processor was doing at the last observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    /// No guest has been entered yet.
    Inactive,
    /// In the guest, or in the final instructions before VMRUN.
    Guest,
    /// Answering an exit.
    Exit,
    /// Preparing the next entry, before the final VMRUN observation.
    Preparing,
    /// Sleeping for the guest's HLT.
    Halt,
    /// Sleeping for its MONITOR/MWAIT request.
    Monitor,
    /// Sleeping for its MONITORX/MWAITX request.
    MonitorX,
    /// Sleeping through an ACPI idle-state port read.
    Port,
    /// Waiting for the guest to start or restart this processor.
    Held,
}

impl State {
    /// The state an atomic byte records.
    fn from_byte(byte: u8) -> Self {
        match byte {
            byte if byte == Self::Guest as u8 => Self::Guest,
            byte if byte == Self::Exit as u8 => Self::Exit,
            byte if byte == Self::Preparing as u8 => Self::Preparing,
            byte if byte == Self::Halt as u8 => Self::Halt,
            byte if byte == Self::Monitor as u8 => Self::Monitor,
            byte if byte == Self::MonitorX as u8 => Self::MonitorX,
            byte if byte == Self::Port as u8 => Self::Port,
            byte if byte == Self::Held as u8 => Self::Held,
            _ => Self::Inactive,
        }
    }
}

impl core::fmt::Display for State {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        out.write_str(match self {
            Self::Inactive => "not entered",
            Self::Guest => "in guest",
            Self::Exit => "in exit handler",
            Self::Preparing => "preparing entry",
            Self::Halt => "sleeping How::Halt",
            Self::Monitor => "sleeping How::Monitor (MWAIT)",
            Self::MonitorX => "sleeping How::Monitor (MWAITX)",
            Self::Port => "sleeping How::Port",
            Self::Held => "waiting for SIPI",
        })
    }
}

/// Which guest the last VMRUN entered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Level {
    /// The primary guest.
    L1,
    /// A guest run by the primary guest.
    L2,
    /// A guest of the hypervisor's own, such as its TPM.
    Service,
}

impl Level {
    /// Number of independently recorded guest levels.
    const COUNT: usize = 3;

    /// The level an atomic byte records.
    fn from_byte(byte: u8) -> Self {
        match byte {
            byte if byte == Self::L2 as u8 => Self::L2,
            byte if byte == Self::Service as u8 => Self::Service,
            _ => Self::L1,
        }
    }
}

/// An allocation-free, best-effort view of one processor.
#[derive(Clone, Copy, Debug)]
pub struct Observation {
    /// The physical timestamp immediately before its last VMRUN, or zero.
    pub last_vmrun_tsc: u64,
    /// What the processor was doing.
    pub state: State,
    /// Physical TSC at entry into the current phase.
    pub phase_tsc: u64,
    /// Which guest the last VMRUN selected.
    pub level: Level,
    /// Last hardware exit's physical TSC.
    pub last_vmexit_tsc: u64,
    /// Number of real VMRUN attempts, counting from one.
    pub entry_sequence: u64,
    /// Number of hardware returns from VMRUN, counting from one.
    pub exit_sequence: u64,
    /// Its last hardware exit, not a synthesized nested exit.
    pub last_exit: ExitCode,
    /// Hardware EXITINFO1, not a synthesized nested exit.
    pub info1: u64,
    /// Hardware EXITINFO2.
    pub info2: u64,
    /// Physical address of the block the last VMRUN selected.
    pub selected_vmcb: PhysAddr,
    /// Its host virtual address, for identifying the allocation.
    pub selected_address: u64,
    /// Last recorded primary guest state.
    pub l1: Option<Guest>,
    /// Last recorded nested guest state, retained while L1 runs.
    pub l2: Option<Guest>,
    /// Last recorded service guest state, where one has run.
    pub service: Option<Guest>,
    /// Last recorded software event-delivery state.
    pub injection: Injection,
    /// When the software event-delivery state was recorded.
    pub injection_tsc: u64,
    /// False if recording was interrupted or changed during the read.
    pub coherent: bool,
    /// The guest's RIP when an NMI ended its run.
    pub guest_nmi: Option<(u64, Level)>,
}

/// A recorded VMCB, not a live borrow of an interrupted vCPU.
#[derive(Clone, Copy, Debug)]
pub struct Guest {
    /// Physical TSC at the observation.
    pub tsc: u64,
    /// The physical VMCB address.
    pub vmcb: PhysAddr,
    /// Recorded guest instruction pointer.
    pub rip: u64,
    /// Recorded guest flags, including IF.
    pub rflags: u64,
    /// Virtual GIF, IRQ and NMI controls, including their enable bits.
    pub interrupts: InterruptControl,
    /// The guest's interrupt shadow.
    pub shadow: InterruptState,
    /// The pending entry injection.
    pub event: Event,
    /// The event whose delivery the exit interrupted.
    pub interrupted: Event,
}

/// Software state outside the VMCB, recorded at exit-loop safe points.
#[derive(Clone, Copy, Debug)]
pub struct Injection {
    /// Queued software NMIs, including ones blocked from delivery.
    pub nmis: u8,
    /// Whether software is tracking an NMI handler in progress.
    pub nmi_blocked: bool,
    /// Event retained for redelivery, invalid when none is retained.
    pub interrupted: Event,
    /// Guest GIF tracked in software, or none when no software flag is used.
    pub software_gif: Option<bool>,
}

/// The selected block while its owning CPU can safely borrow it.
pub(crate) struct Run<'a> {
    /// Which guest owns the selected block.
    pub(crate) level: Level,
    /// The address supplied to VMRUN.
    pub(crate) physical: PhysAddr,
    /// The selected block's controls, safely borrowed by its owner.
    pub(crate) control: &'a ControlArea,
    /// The matching state-save area.
    pub(crate) save: &'a SaveArea,
}

/// The watchdog's per-vCPU state, kept in that processor's crash station.
///
/// This shared record outlives the vCPU and is the only thing an NMI handler
/// reads: it never aliases the interrupted exit handler's mutable vCPU.
#[derive(Debug)]
pub struct Progress {
    last_vmrun_tsc: AtomicU64,
    last_vmexit_tsc: AtomicU64,
    entries: AtomicU64,
    exits: AtomicU64,
    state: AtomicU8,
    phase_tsc: AtomicU64,
    last_exit: AtomicU64,
    info1: AtomicU64,
    info2: AtomicU64,
    selected_vmcb: AtomicU64,
    selected_address: AtomicU64,
    guests: [RecordedGuest; Level::COUNT],
    injection_tsc: AtomicU64,
    nmis: AtomicU8,
    nmi_blocked: AtomicBool,
    interrupted: AtomicU64,
    software_gif: AtomicU8,
    revision: AtomicU64,
    guest_rip: AtomicU64,
    level: AtomicU8,
    nmi_exit: AtomicBool,
    check: fn(),
}

impl Progress {
    /// A processor that has not entered a guest; `check` watches its child.
    pub const fn new(check: fn()) -> Self {
        Self {
            last_vmrun_tsc: AtomicU64::new(0),
            last_vmexit_tsc: AtomicU64::new(0),
            entries: AtomicU64::new(0),
            exits: AtomicU64::new(0),
            state: AtomicU8::new(State::Inactive as u8),
            phase_tsc: AtomicU64::new(0),
            last_exit: AtomicU64::new(ExitCode::INVALID.bits()),
            info1: AtomicU64::new(0),
            info2: AtomicU64::new(0),
            selected_vmcb: AtomicU64::new(0),
            selected_address: AtomicU64::new(0),
            guests: [const { RecordedGuest::new() }; Level::COUNT],
            injection_tsc: AtomicU64::new(0),
            nmis: AtomicU8::new(0),
            nmi_blocked: AtomicBool::new(false),
            interrupted: AtomicU64::new(0),
            software_gif: AtomicU8::new(NO_SOFTWARE_GIF),
            revision: AtomicU64::new(0),
            guest_rip: AtomicU64::new(0),
            level: AtomicU8::new(Level::L1 as u8),
            nmi_exit: AtomicBool::new(false),
            check,
        }
    }

    /// Publishes the state without pretending that a VMRUN occurred.
    pub fn set_state(&self, state: State) {
        if self.state() != state {
            let revision = self.updating();
            self.phase(state, processor::timestamp());
            self.revision
                .store(revision.wrapping_add(1), Ordering::Release);
        }
    }

    /// The recorded state, for a service guest to restore when it returns.
    #[must_use]
    pub fn state(&self) -> State {
        State::from_byte(self.state.load(Ordering::Relaxed))
    }

    /// Records the final preparation of a real VMRUN, with GIF clear.
    pub(crate) fn entering(&self, run: &Run<'_>, primary: Option<&Run<'_>>) {
        let revision = self.updating();
        self.record(run, primary, processor::timestamp());
        self.entries.store(
            self.entries.load(Ordering::Relaxed).wrapping_add(1),
            Ordering::Relaxed,
        );
        let now = processor::timestamp();
        self.phase(State::Guest, now);
        self.last_vmrun_tsc.store(now, Ordering::Relaxed);
        self.revision
            .store(revision.wrapping_add(1), Ordering::Release);
    }

    /// Records the hardware exit before STGI can deliver its pending NMI.
    pub(crate) fn exited(&self, run: &Run<'_>, primary: Option<&Run<'_>>) {
        let now = processor::timestamp();
        let revision = self.updating();
        self.record(run, primary, now);
        let code = run.control.exit_code;
        self.last_exit.store(code.bits(), Ordering::Relaxed);
        self.info1.store(run.control.exit_info_1, Ordering::Relaxed);
        self.info2.store(run.control.exit_info_2, Ordering::Relaxed);
        self.last_vmexit_tsc.store(now, Ordering::Relaxed);
        self.exits.store(
            self.exits.load(Ordering::Relaxed).wrapping_add(1),
            Ordering::Relaxed,
        );
        self.guest_rip.store(run.save.rip, Ordering::Relaxed);
        self.phase(State::Exit, now);
        self.nmi_exit
            .store(code == ExitCode::NMI, Ordering::Release);
        self.revision
            .store(revision.wrapping_add(1), Ordering::Release);
    }

    /// Records software delivery state without touching the entry heartbeat.
    pub fn injection(&self, injection: Injection) {
        let revision = self.updating();
        self.nmis.store(injection.nmis, Ordering::Relaxed);
        self.nmi_blocked
            .store(injection.nmi_blocked, Ordering::Relaxed);
        self.interrupted
            .store(injection.interrupted.into_bits(), Ordering::Relaxed);
        self.software_gif.store(
            injection.software_gif.map_or(NO_SOFTWARE_GIF, u8::from),
            Ordering::Relaxed,
        );
        self.injection_tsc
            .store(processor::timestamp(), Ordering::Relaxed);
        self.revision
            .store(revision.wrapping_add(1), Ordering::Release);
    }

    /// The parent's hot-path heartbeat read, without gathering a full report.
    #[must_use]
    pub fn last_vmrun_tsc(&self) -> u64 {
        self.last_vmrun_tsc.load(Ordering::Relaxed)
    }

    /// Reads only the execution tag needed by a transition trace.
    ///
    /// One revision-guarded attempt; an interrupted writer is reported rather
    /// than waited for. This neither writes nor reads the larger guest banks.
    #[must_use]
    pub fn execution(&self) -> Execution {
        let revision = self.revision.load(Ordering::Acquire);
        let mut execution = Execution {
            selected_vmcb: PhysAddr::new_truncate(self.selected_vmcb.load(Ordering::Relaxed)),
            level: Level::from_byte(self.level.load(Ordering::Relaxed)),
            exit_sequence: self.exits.load(Ordering::Relaxed),
            coherent: false,
        };
        fence(Ordering::Acquire);
        execution.coherent =
            revision.is_multiple_of(2) && revision == self.revision.load(Ordering::Relaxed);
        execution
    }

    /// Ends the pending-NMI window after STGI and checks the child.
    pub(crate) fn resumed(&self) {
        self.nmi_exit.store(false, Ordering::Release);
        (self.check)();
    }

    /// Reads independent atomic observations, without waiting for the owner.
    #[must_use]
    pub fn observe(&self) -> Observation {
        let revision = self.revision.load(Ordering::Acquire);
        let nmi = self.nmi_exit.load(Ordering::Acquire);
        let mut observation = Observation {
            last_vmrun_tsc: self.last_vmrun_tsc.load(Ordering::Relaxed),
            state: self.state(),
            phase_tsc: self.phase_tsc.load(Ordering::Relaxed),
            level: Level::from_byte(self.level.load(Ordering::Relaxed)),
            last_vmexit_tsc: self.last_vmexit_tsc.load(Ordering::Relaxed),
            entry_sequence: self.entries.load(Ordering::Relaxed),
            exit_sequence: self.exits.load(Ordering::Relaxed),
            last_exit: ExitCode::from_bits(self.last_exit.load(Ordering::Relaxed)),
            info1: self.info1.load(Ordering::Relaxed),
            info2: self.info2.load(Ordering::Relaxed),
            selected_vmcb: PhysAddr::new_truncate(self.selected_vmcb.load(Ordering::Relaxed)),
            selected_address: self.selected_address.load(Ordering::Relaxed),
            l1: self.guests[Level::L1 as usize].read(),
            l2: self.guests[Level::L2 as usize].read(),
            service: self.guests[Level::Service as usize].read(),
            injection: Injection {
                nmis: self.nmis.load(Ordering::Relaxed),
                nmi_blocked: self.nmi_blocked.load(Ordering::Relaxed),
                interrupted: Event::from_bits(self.interrupted.load(Ordering::Relaxed)),
                software_gif: match self.software_gif.load(Ordering::Relaxed) {
                    NO_SOFTWARE_GIF => None,
                    gif => Some(gif != 0),
                },
            },
            injection_tsc: self.injection_tsc.load(Ordering::Relaxed),
            coherent: false,
            guest_nmi: nmi.then(|| {
                (
                    self.guest_rip.load(Ordering::Relaxed),
                    Level::from_byte(self.level.load(Ordering::Relaxed)),
                )
            }),
        };
        // One attempt only: an NMI may have interrupted the writer, so a
        // seqlock-style retry would wait for code that cannot run.
        fence(Ordering::Acquire);
        observation.coherent =
            revision.is_multiple_of(2) && revision == self.revision.load(Ordering::Relaxed);
        observation
    }

    /// Marks the single CPU writer active before any payload stores.
    fn updating(&self) -> u64 {
        self.revision.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
    }

    /// Publishes a phase inside an already-open observation update.
    fn phase(&self, state: State, now: u64) {
        self.phase_tsc.store(now, Ordering::Relaxed);
        self.state.store(state as u8, Ordering::Relaxed);
    }

    /// Records the selected block and, where distinct, the primary block.
    fn record(&self, run: &Run<'_>, primary: Option<&Run<'_>>, now: u64) {
        self.level.store(run.level as u8, Ordering::Relaxed);
        self.selected_vmcb
            .store(run.physical.as_u64(), Ordering::Relaxed);
        self.selected_address.store(
            core::ptr::from_ref(run.control).addr() as u64,
            Ordering::Relaxed,
        );
        if let Some(primary) = primary {
            self.guests[Level::L1 as usize].store(primary, now);
        }
        self.guests[run.level as usize].store(run, now);
    }
}

/// The common shape of a safely borrowed selected block.
fn guest(run: &Run<'_>, tsc: u64) -> Guest {
    Guest {
        tsc,
        vmcb: run.physical,
        rip: run.save.rip,
        rflags: run.save.rflags,
        interrupts: run.control.interrupt_control,
        shadow: run.control.interrupt_state,
        event: run.control.event_injection,
        interrupted: run.control.exit_interrupt_info,
    }
}

/// The absence of a software GIF, distinct from either boolean value.
const NO_SOFTWARE_GIF: u8 = 2;

/// Atomic storage for a block that only its owning processor may borrow.
#[derive(Debug)]
struct RecordedGuest {
    tsc: AtomicU64,
    vmcb: AtomicU64,
    rip: AtomicU64,
    rflags: AtomicU64,
    interrupts: AtomicU64,
    shadow: AtomicU64,
    event: AtomicU64,
    interrupted: AtomicU64,
}

impl RecordedGuest {
    /// An unobserved block.
    const fn new() -> Self {
        Self {
            tsc: AtomicU64::new(0),
            vmcb: AtomicU64::new(0),
            rip: AtomicU64::new(0),
            rflags: AtomicU64::new(0),
            interrupts: AtomicU64::new(0),
            shadow: AtomicU64::new(0),
            event: AtomicU64::new(0),
            interrupted: AtomicU64::new(0),
        }
    }

    /// Copies the live owner's block at a safe entry or exit point.
    fn store(&self, run: &Run<'_>, now: u64) {
        self.tsc.store(now, Ordering::Relaxed);
        self.vmcb.store(run.physical.as_u64(), Ordering::Relaxed);
        self.rip.store(run.save.rip, Ordering::Relaxed);
        self.rflags.store(run.save.rflags, Ordering::Relaxed);
        self.interrupts
            .store(run.control.interrupt_control.into_bits(), Ordering::Relaxed);
        self.shadow
            .store(run.control.interrupt_state.into_bits(), Ordering::Relaxed);
        self.event
            .store(run.control.event_injection.into_bits(), Ordering::Relaxed);
        self.interrupted.store(
            run.control.exit_interrupt_info.into_bits(),
            Ordering::Relaxed,
        );
    }

    /// Reads atomic copies; the enclosing revision describes their coherence.
    fn read(&self) -> Option<Guest> {
        let tsc = self.tsc.load(Ordering::Relaxed);
        (tsc != 0).then(|| Guest {
            tsc,
            vmcb: PhysAddr::new_truncate(self.vmcb.load(Ordering::Relaxed)),
            rip: self.rip.load(Ordering::Relaxed),
            rflags: self.rflags.load(Ordering::Relaxed),
            interrupts: InterruptControl::from_bits(self.interrupts.load(Ordering::Relaxed)),
            shadow: InterruptState::from_bits(self.shadow.load(Ordering::Relaxed)),
            event: Event::from_bits(self.event.load(Ordering::Relaxed)),
            interrupted: Event::from_bits(self.interrupted.load(Ordering::Relaxed)),
        })
    }
}

#[cfg(test)]
mod tests {
    //! The NMI window and the distinction between sleep and guest progress.

    use svm::{ControlArea, ExitCode, SaveArea};
    use x86_64::PhysAddr;

    use super::{Level, Progress, Run, State};

    #[test]
    fn every_state_round_trips() {
        for state in [
            State::Inactive,
            State::Guest,
            State::Exit,
            State::Preparing,
            State::Halt,
            State::Monitor,
            State::MonitorX,
            State::Port,
            State::Held,
        ] {
            assert_eq!(State::from_byte(state as u8), state);
        }
    }

    #[test]
    fn sleep_does_not_refresh_guest_progress() {
        let progress = Progress::new(|| {});
        let control = ControlArea::zeroed();
        let save = SaveArea::zeroed();
        progress.entering(
            &Run {
                level: Level::L1,
                physical: PhysAddr::zero(),
                control: &control,
                save: &save,
            },
            None,
        );
        let before = progress.observe().last_vmrun_tsc;
        progress.set_state(State::Halt);
        assert_eq!(progress.observe().last_vmrun_tsc, before);
        assert_eq!(progress.observe().state, State::Halt);
    }

    #[test]
    fn an_nmi_exit_is_visible_only_until_host_delivery() {
        let progress = Progress::new(|| {});
        let mut control = ControlArea::zeroed();
        let mut save = SaveArea::zeroed();
        save.rip = 0x1234;
        for level in [Level::L1, Level::L2, Level::Service] {
            progress.entering(
                &Run {
                    level,
                    physical: PhysAddr::zero(),
                    control: &control,
                    save: &save,
                },
                None,
            );
            control.exit_code = ExitCode::NMI;
            progress.exited(
                &Run {
                    level,
                    physical: PhysAddr::zero(),
                    control: &control,
                    save: &save,
                },
                None,
            );
            assert_eq!(progress.observe().guest_nmi, Some((0x1234, level)));
            progress.resumed();
            assert_eq!(progress.observe().guest_nmi, None);
            assert_eq!(progress.observe().last_exit, ExitCode::NMI);
            assert_eq!(progress.state(), State::Exit);
        }
        control.exit_code = ExitCode::CPUID;
        progress.exited(
            &Run {
                level: Level::L1,
                physical: PhysAddr::zero(),
                control: &control,
                save: &save,
            },
            None,
        );
        assert_eq!(progress.observe().guest_nmi, None);
    }

    #[test]
    fn selected_nested_block_and_both_guest_states_survive_recording() {
        let progress = Progress::new(|| {});
        let control = ControlArea::zeroed();
        let mut save = SaveArea::zeroed();
        save.rip = 0x1234;
        let mut inner_control = ControlArea::zeroed();
        let mut inner_save = SaveArea::zeroed();
        inner_save.rip = 0x5678;
        let primary = Run {
            level: Level::L1,
            physical: PhysAddr::new(0x1000),
            control: &control,
            save: &save,
        };
        progress.entering(
            &Run {
                level: Level::L2,
                physical: PhysAddr::new(0x2000),
                control: &inner_control,
                save: &inner_save,
            },
            Some(&primary),
        );
        inner_control.exit_code = ExitCode::CPUID;
        inner_control.exit_info_1 = 0x1111;
        inner_control.exit_info_2 = 0x2222;
        progress.exited(
            &Run {
                level: Level::L2,
                physical: PhysAddr::new(0x2000),
                control: &inner_control,
                save: &inner_save,
            },
            Some(&primary),
        );
        let seen = progress.observe();
        assert!(seen.coherent);
        assert_eq!((seen.entry_sequence, seen.exit_sequence), (1, 1));
        assert!(seen.last_vmexit_tsc >= seen.last_vmrun_tsc);
        assert_eq!(seen.selected_vmcb, PhysAddr::new(0x2000));
        assert_eq!(seen.last_exit, ExitCode::CPUID);
        assert_eq!((seen.info1, seen.info2), (0x1111, 0x2222));
        assert_eq!(seen.l1.unwrap().rip, 0x1234);
        assert_eq!(seen.l2.unwrap().rip, 0x5678);
        assert_eq!(seen.level, Level::L2);
        assert_eq!(seen.phase_tsc, seen.last_vmexit_tsc);
        let execution = progress.execution();
        assert!(execution.coherent);
        assert_eq!(execution.selected_vmcb, seen.selected_vmcb);
        assert_eq!(execution.level, seen.level);
        assert_eq!(execution.exit_sequence, seen.exit_sequence);
    }

    #[test]
    fn an_interrupted_writer_is_reported_without_waiting_for_it() {
        let progress = Progress::new(|| {});
        let revision = progress.updating();
        progress.phase(State::Preparing, 123);
        let seen = progress.observe();
        assert!(!seen.coherent);
        assert!(!progress.execution().coherent);
        assert_eq!(seen.state, State::Preparing);
        assert_eq!(seen.phase_tsc, 123);
        progress
            .revision
            .store(revision + 1, core::sync::atomic::Ordering::Release);
        assert!(progress.observe().coherent);
        progress.set_state(State::Preparing);
        assert_eq!(
            progress.observe().phase_tsc,
            123,
            "same phase does not restart its clock"
        );
    }

    #[test]
    fn a_retired_copy_reads_the_new_rip_flags_and_shadow_not_the_exit_record() {
        let progress = Progress::new(|| {});
        let mut control = ControlArea::zeroed();
        control.interrupt_state.set_interrupt_shadow(true);
        let mut save = SaveArea::zeroed();
        save.rip = 0x1000;
        progress.exited(
            &Run {
                level: Level::L1,
                physical: PhysAddr::new(0x2000),
                control: &control,
                save: &save,
            },
            None,
        );
        control.interrupt_state.set_interrupt_shadow(false);
        save.rip = 0x1002;
        save.rflags = 0x202;
        let retired = super::guest(
            &Run {
                level: Level::L1,
                physical: PhysAddr::new(0x2000),
                control: &control,
                save: &save,
            },
            42,
        );
        assert_eq!(retired.rip, 0x1002);
        assert_eq!(retired.rflags, 0x202);
        assert!(!retired.shadow.interrupt_shadow());
        let recorded = progress.observe().l1.unwrap();
        assert_eq!(recorded.rip, 0x1000);
        assert!(recorded.shadow.interrupt_shadow());
    }
}
