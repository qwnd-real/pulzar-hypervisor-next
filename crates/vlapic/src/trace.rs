//! Bounded, allocation-free observations of LAPIC transitions and IPI delivery.
//!
//! A sequence is reserved before a producer tries its slot once. Busy slots are
//! never waited for, including by an interrupt of the producer itself. Every
//! payload word is atomic; a reader accepts a record only between two identical
//! committed stamps. Release payload stores and acquire loads ensure that
//! seeing any replacement word also makes its preceding busy stamp visible.
//!
//! These are observations, not delivery obligations. AVIC may consume IRR and
//! perform an EOI without an exit; an absent bit does not prove failed
//! delivery. Ring loss, incomplete publication and unsampled fields remain
//! explicit.

use core::{
    fmt,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

use cpu::CpuIndex;
use spin::Once;
use vcpu::watchdog::Level;
use x86_64::PhysAddr;

use crate::machine::registry;

/// Number of recent attempts retained per controller, including sequence gaps.
pub const CAPACITY: usize = 64;

/// Maximum number of event-specific sampled words.
pub const DATA_WORDS: usize = 8;

/// A copied roster position, not an APIC identifier or an array-access
/// capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Index(u64);

impl Index {
    /// The recorded roster position.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl From<CpuIndex> for Index {
    fn from(value: CpuIndex) -> Self {
        Self(value.get() as u64)
    }
}

/// One controller's monotonically numbered recording attempt, starting at one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Sequence(u64);

impl Sequence {
    /// The attempt number; zero means that none has been reserved.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Already-copied exit context supplied by the owner of the existing watchdog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Context {
    /// Physical address of the selected VMCB, used only as an identifier.
    pub selected_vmcb: PhysAddr,
    /// Level selected by the last observed real VMRUN.
    pub level: Level,
    /// Existing watchdog's hardware-exit sequence.
    pub exit_sequence: u64,
    /// Whether the provider obtained a coherent observation.
    pub coherent: bool,
}

/// Diagnostic disposition, not a new delivery or recovery policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Outcome {
    /// A new request bit was published.
    Requested,
    /// The atomic bit-set found a request already present.
    Coalesced,
    /// Illegal vector.
    Illegal,
    /// Controller disabled or otherwise refusing acceptance.
    Refused,
    /// Stable publication could not be confirmed; a bit may be present.
    Uncertain,
    /// The target is not run by this hypervisor.
    Unowned,
    /// The attempted operation succeeded.
    Success,
    /// An unchanged, existing retry policy permits another attempt.
    Retryable,
    /// A failure the existing retry policy does not retry.
    Failed,
    /// No wake was required by the existing policy.
    Skipped,
    /// The epoch changed across this publication attempt.
    EpochChanged,
}

impl Outcome {
    /// Encodings used in event result fields.
    pub const ALL: [Self; 11] = [
        Self::Requested,
        Self::Coalesced,
        Self::Illegal,
        Self::Refused,
        Self::Uncertain,
        Self::Unowned,
        Self::Success,
        Self::Retryable,
        Self::Failed,
        Self::Skipped,
        Self::EpochChanged,
    ];

    /// The existing register acceptance disposition as a diagnostic encoding.
    pub(crate) const fn accepted(value: crate::registers::Accepted) -> Self {
        use crate::registers::Accepted;

        match value {
            Accepted::Requested => Self::Requested,
            Accepted::Coalesced => Self::Coalesced,
            Accepted::Illegal => Self::Illegal,
            Accepted::Refused => Self::Refused,
            Accepted::Resetting => Self::Uncertain,
        }
    }
}

/// Wake mechanism or reason the existing path did not attempt a wake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Wake {
    /// No remote wake for a message addressed to the executing sender.
    SameProcessor,
    /// Hardware AVIC doorbell.
    Avic,
    /// Physical host-doorbell IPI.
    Host,
    /// Target was already looking at its controller.
    AlreadyPresent,
    /// Physical self-doorbell used after a local NMI.
    SelfDoorbell,
}

/// Queue operation, distinct from a physical NMI's unknown source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum NmiOperation {
    /// Saturating enqueue.
    Queued,
    /// One queued event consumed.
    Consumed,
    /// Reset/startup discarded queued events.
    Discarded,
}

impl Wake {
    /// Encodings used in wake mechanism fields.
    pub const ALL: [Self; 5] = [
        Self::SameProcessor,
        Self::Avic,
        Self::Host,
        Self::AlreadyPresent,
        Self::SelfDoorbell,
    ];
}

/// Failure class retained for host-doorbell attempts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum WakeError {
    /// No error.
    None,
    /// The virtual-controller doorbell is not installed.
    DoorbellUnavailable,
    /// The host IPI service is not installed.
    IpiUnavailable,
    /// The target is not online.
    Offline,
    /// The host LAPIC is not installed.
    ApicUnavailable,
    /// The local host LAPIC has not been enabled.
    ApicDisabled,
    /// The target identifier is too wide for the host interface.
    IdTooWide,
    /// The identifier denotes a broadcast, not a single processor.
    BroadcastId,
    /// Illegal host vector.
    IllegalVector,
    /// The previous host command has not drained.
    CommandStuck,
    /// Error not classified by this diagnostic schema; not silently success.
    Unclassified,
}

impl WakeError {
    /// Encodings used in `WakeResult.error`.
    pub const ALL: [Self; 11] = [
        Self::None,
        Self::DoorbellUnavailable,
        Self::IpiUnavailable,
        Self::Offline,
        Self::ApicUnavailable,
        Self::ApicDisabled,
        Self::IdTooWide,
        Self::BroadcastId,
        Self::IllegalVector,
        Self::CommandStuck,
        Self::Unclassified,
    ];

    /// Classifies errors reachable through a physical host-doorbell send.
    pub(crate) fn of(error: crate::VlapicError) -> Self {
        use apic::ApicError;
        use ipi::IpiError;

        match error {
            crate::VlapicError::NotInstalled => Self::DoorbellUnavailable,
            crate::VlapicError::Ipi(IpiError::NotInstalled) => Self::IpiUnavailable,
            crate::VlapicError::Ipi(IpiError::NotOnline { .. }) => Self::Offline,
            crate::VlapicError::Ipi(IpiError::Apic(error)) => match error {
                ApicError::NotInstalled => Self::ApicUnavailable,
                ApicError::NotEnabled => Self::ApicDisabled,
                ApicError::IdTooWide { .. } => Self::IdTooWide,
                ApicError::BroadcastId { .. } => Self::BroadcastId,
                ApicError::IllegalVector { .. } => Self::IllegalVector,
                ApicError::CommandStuck => Self::CommandStuck,
                _ => Self::Unclassified,
            },
            _ => Self::Unclassified,
        }
    }
}

/// Physical timer-backend failure class retained independently of logging.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum TimerError {
    /// The requested count or deadline is incompatible with the timer mode.
    WrongMode,
    /// The processor does not implement the TSC-deadline timer.
    NoDeadline,
    /// The timer's rate could not be calibrated.
    Calibration,
    /// The physical interrupt controllers have not been installed.
    NotInstalled,
    /// This processor's physical controller has not been enabled.
    NotEnabled,
    /// The physical controller does not have the requested LVT entry.
    NoSuchLvt,
    /// The physical timer was given a vector the controller cannot deliver.
    IllegalVector,
    /// An error outside these known classes, not an inferred generic cause.
    Unclassified,
}

impl TimerError {
    /// Encodings used in `TimerFailure.error`.
    pub const ALL: [Self; 8] = [
        Self::WrongMode,
        Self::NoDeadline,
        Self::Calibration,
        Self::NotInstalled,
        Self::NotEnabled,
        Self::NoSuchLvt,
        Self::IllegalVector,
        Self::Unclassified,
    ];

    /// Keeps known backend error identities without formatting a log record.
    pub(crate) fn of(error: apic::ApicError) -> Self {
        use apic::ApicError;

        match error {
            ApicError::WrongTimerMode => Self::WrongMode,
            ApicError::NoTscDeadline => Self::NoDeadline,
            ApicError::Calibration => Self::Calibration,
            ApicError::NotInstalled => Self::NotInstalled,
            ApicError::NotEnabled => Self::NotEnabled,
            ApicError::NoSuchLvt { .. } => Self::NoSuchLvt,
            ApicError::IllegalVector { .. } => Self::IllegalVector,
            _ => Self::Unclassified,
        }
    }
}

/// Writes the event schema once at the beginning of a paged report.
///
/// Zero and one in boolean fields mean false and true. Missing fields are
/// unobserved, not zero. Result fields use `Outcome` unless explicitly named
/// `success`, which is a boolean. Row integers and enumeration codes are
/// hexadecimal, without prefixes; the readable summaries use decimal counts.
///
/// # Errors
///
/// Propagates the output writer's formatting error.
pub fn schema(out: &mut impl fmt::Write) -> fmt::Result {
    out.write_str(
        "LAPIC trace schema v2; row integers/codes=hex; summaries=decimal; -=unobserved, not zero\n\
         R slot_drop seq cpu tsc producer epoch vmcb level exit context_ok source target kind d0 d1 d2 d3 d4 d5 d6 d7\n\
         E state requested observed slot_drop; state N=empty C=complete P=partial O=overrun D=dropped\n\
         T sticky <R-or-E>; slot_drop=0 means no drop marker; R has a coherent payload, not an atomic hardware snapshot\n\
         cpu=history owner; producer/source/target=roster indices, not APIC IDs; epoch=owner reset epoch; tsc/selected vmcb are physical\n\
         vmcb/level/exit/context_ok all - means no context; context_ok=0 marks partial context\n\
         All eight data words are retained, including unnamed words. IRR samples are observations; AVIC delivery/EOI can be unobserved.\n",
    )?;
    schema_codes(out)?;
    out.write_str(
        "\nReset.phase=completed; Commit.bank=external; Eoi.accelerated/isr_removed=bool; \
         WakeResult.terminal=bool; Publication.terminal=bool; bool 0=false 1=true; \
         DeadlineWrite.stage: 0=input 1=program 2=rebase; DeadlineWrite.success=bool; \
         DeadlineWrite.guest_lvt=raw guest LVT\n",
    )?;
    writeln!(
        out,
        "Nmi.operation: {:x}=queued {:x}=consumed {:x}=discarded; Startup.operation: 0=INIT 1=SIPI; \
         Startup.taken/forwarded=bool; IpiAcceptance.trigger: 0=edge 1=level",
        NmiOperation::Queued as u8,
        NmiOperation::Consumed as u8,
        NmiOperation::Discarded as u8
    )?;
    out.write_str(
        "TimerConfiguration guest_* are requested virtual state, not hardware readback; \
         TimerSources.requested_at=requested appointment; TimerOwnership.physical_deadline=captured physical deadline, \
         guest_next=computed guest next; restore kind: 0=stopped 1=count 2=deadline; \
         timer operation: 0=config 1=reload 2=mask 3=disarm. Physical source stays unobserved: vector match is not source proof.\n",
    )?;
    for kind in Kind::ALL {
        write!(out, "K {:x} {kind:?}:", kind as u8)?;
        for field in kind.fields() {
            write!(out, " {field}")?;
        }
        out.write_char('\n')?;
    }
    Ok(())
}

/// Enumeration legends for the compact positional rows.
fn schema_codes(out: &mut impl fmt::Write) -> fmt::Result {
    use crate::registers::{base::Mode, icr::Delivery};

    out.write_str("Outcome:")?;
    for outcome in Outcome::ALL {
        write!(out, " {:x}={outcome:?}", outcome as u8)?;
    }
    out.write_str("\nWake:")?;
    for wake in Wake::ALL {
        write!(out, " {:x}={wake:?}", wake as u8)?;
    }
    out.write_str("\nWakeError:")?;
    for error in WakeError::ALL {
        write!(out, " {:x}={error:?}", error as u8)?;
    }
    out.write_str("\nTimerError:")?;
    for error in TimerError::ALL {
        write!(out, " {:x}={error:?}", error as u8)?;
    }
    out.write_str("\nLevel:")?;
    for level in [Level::L1, Level::L2, Level::Service] {
        write!(out, " {:x}={level:?}", level as u8)?;
    }
    out.write_str("\nSticky:")?;
    for sticky in Sticky::ALL {
        write!(out, " {:x}={sticky:?}", sticky as u8)?;
    }
    out.write_str("\nAPIC mode:")?;
    for mode in [Mode::Disabled, Mode::XApic, Mode::X2Apic] {
        write!(out, " {:x}={mode:?}", mode as u8)?;
    }
    out.write_str("\nDecoded delivery:")?;
    for delivery in [
        Delivery::Fixed,
        Delivery::LowestPriority,
        Delivery::SystemManagement,
        Delivery::NonMaskable,
        Delivery::Init,
        Delivery::Startup,
    ] {
        write!(out, " {:x}={delivery:?}", delivery as u8)?;
    }
    out.write_str("\nAVIC completion:")?;
    for completion in [
        avic::Completion::Software,
        avic::Completion::Wake,
        avic::Completion::Discard,
    ] {
        write!(out, " {:x}={completion:?}", completion as u8)?;
    }
    Ok(())
}

/// Installs the context reader during single-processor bring-up.
///
/// The first registration is retained. The callback must only read copied
/// atomic observations, without allocation, locks, waiting or guest-pointer
/// access; it can run in an NMI and may observe a remote producer. Registration
/// itself is not an interrupt-time operation. No callback runs on an unrelated
/// exit: only recording an event consults it.
pub fn register_context(provider: fn(CpuIndex) -> Option<Context>) {
    CONTEXT.call_once(|| provider);
}

/// Records an observation in the named controller, if it has been installed.
///
/// The caller's controller supplies the execution context; `event.source` is
/// the source of the message, which need not be known for a physical arrival.
pub fn record(cpu: CpuIndex, event: Event) {
    if let Some(controller) = registry::lapics()
        .ok()
        .and_then(|page| page.all().get(cpu.get()))
    {
        controller.record(event);
    }
}

/// A bounded view of a controller's history, without allocation or waiting.
///
/// A view fixes its sequence window, not the machine: subsequent reads can
/// explicitly report overwritten or incomplete slots. Take it after the freeze
/// when the report needs an unchanging set of pages.
#[must_use]
pub fn snapshot(cpu: CpuIndex) -> Option<Snapshot<'static>> {
    registry::lapics()
        .ok()?
        .all()
        .get(cpu.get())
        .map(|controller| controller.history().snapshot())
}

/// What an observation describes. Word names are exposed by [`Kind::fields`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    /// Guest timer-register access, including its interface and disposition.
    TimerWrite,
    /// Guest deadline translation and the physical deadline before and after.
    DeadlineWrite,
    /// Physical timer configuration or failure.
    TimerConfiguration,
    /// Host source replacement and resulting due/ownership state.
    TimerSources,
    /// Host timer ownership or appointment change.
    TimerOwnership,
    /// Physical timer programming and its result.
    TimerArm,
    /// Guest timer restoration and its result.
    TimerRestore,
    /// An emulated expiry and the request it attempted.
    TimerExpiry,
    /// Physical vector arrival and sampled source classification.
    PhysicalArrival,
    /// Physical acknowledgement and separately observed virtual request state.
    PhysicalEoi,
    /// The last sample before a guest wait.
    BeforeWait,
    /// A raw ICR reaching the software routing path.
    IpiSend,
    /// A command offered to a particular mapped target.
    IpiTarget,
    /// Target acceptance, with independently sampled request bits.
    IpiAcceptance,
    /// Generic interrupt acceptance; its physical or emulated source is
    /// unknown.
    Acceptance,
    /// One publication attempt against the reset epoch.
    Publication,
    /// The raw AVIC incomplete-IPI report and an optional physical entry.
    AvicIncomplete,
    /// A possible AVIC recipient checked by the wake-only path.
    AvicWake,
    /// A wake mechanism selected, skipped or attempted.
    WakeAttempt,
    /// One wake attempt's result, including terminal exhaustion.
    WakeResult,
    /// An actual host-doorbell handler arrival.
    WakeHandler,
    /// Entry into or completion of an epoch-changing operation.
    Reset,
    /// An accepted `APIC_BASE` transition.
    ApicBase,
    /// An accepted spurious-register/software-enable write.
    Spurious,
    /// Software commitment, not proof of completed guest delivery.
    Commit,
    /// Software or trapped virtual EOI.
    Eoi,
    /// Queued, consumed or discarded virtual NMIs.
    Nmi,
    /// INIT/SIPI publication, refusal or physical forwarding.
    Startup,
    /// The completed backing word of an AVIC register trap.
    AvicTrap,
    /// Known physical backend error and requested guest timer state.
    TimerFailure,
}

impl Kind {
    /// Names of the event-specific words; an absent value is unobserved.
    #[must_use]
    pub const fn fields(self) -> &'static [&'static str] {
        Self::FIELDS[self as usize]
    }

    fn decode(word: u64) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| *kind as u64 == word)
    }

    const ALL: [Self; 30] = [
        Self::TimerWrite,
        Self::DeadlineWrite,
        Self::TimerConfiguration,
        Self::TimerSources,
        Self::TimerOwnership,
        Self::TimerArm,
        Self::TimerRestore,
        Self::TimerExpiry,
        Self::PhysicalArrival,
        Self::PhysicalEoi,
        Self::BeforeWait,
        Self::IpiSend,
        Self::IpiTarget,
        Self::IpiAcceptance,
        Self::Acceptance,
        Self::Publication,
        Self::AvicIncomplete,
        Self::AvicWake,
        Self::WakeAttempt,
        Self::WakeResult,
        Self::WakeHandler,
        Self::Reset,
        Self::ApicBase,
        Self::Spurious,
        Self::Commit,
        Self::Eoi,
        Self::Nmi,
        Self::Startup,
        Self::AvicTrap,
        Self::TimerFailure,
    ];

    /// Field names in the same order as the event discriminants.
    const FIELDS: [&'static [&'static str]; 30] = [
        &[
            "register",
            "input",
            "old_lvt",
            "new_lvt",
            "old_initial",
            "new_initial",
            "old_divide",
            "new_divide",
        ],
        &[
            "guest_input",
            "offset",
            "physical_input",
            "old_physical",
            "new_physical",
            "success",
            "guest_lvt",
            "stage",
        ],
        &[
            "operation",
            "result",
            "guest_lvt",
            "guest_divide",
            "guest_initial",
            "current",
            "deadline",
            "held",
        ],
        &[
            "source",
            "old_at",
            "requested_at",
            "due_before",
            "due_after",
            "guest_next",
            "armed",
            "held",
        ],
        &[
            "source",
            "physical_deadline",
            "guest_next",
            "held",
            "initial",
            "current",
            "lvt",
            "divide",
        ],
        &[
            "selected",
            "count",
            "result",
            "lvt",
            "divide",
            "guest_next",
            "host_next",
            "held",
        ],
        &[
            "kind", "count", "deadline", "result", "lvt", "divide", "initial", "stray",
        ],
        &[
            "vector",
            "result",
            "irr_before",
            "irr_after",
            "origin",
            "initial",
            "deadline",
            "masked",
        ],
        &[
            "vector",
            "isr",
            "tmr",
            "debt",
            "result",
            "irr_before",
            "irr_after",
            "source",
        ],
        &[
            "vector",
            "isr_before",
            "isr_after",
            "ledger",
            "guest_irr",
            "result",
            "source",
            "tmr",
        ],
        &[
            "kind", "rip", "rflags", "gif", "shadow", "initial", "current", "pending",
        ],
        &["icr", "mode", "source_apic"],
        &["icr", "source_apic", "target_apic", "epoch", "owned"],
        &[
            "vector",
            "delivery",
            "trigger",
            "result",
            "irr_before",
            "irr_after",
            "epoch_before",
            "epoch_after",
        ],
        &[
            "vector",
            "delivery",
            "trigger",
            "result",
            "irr_before",
            "irr_after",
            "epoch_before",
            "epoch_after",
        ],
        &[
            "vector",
            "attempt",
            "epoch_before",
            "epoch_after",
            "coalesced",
            "result",
            "terminal",
        ],
        &[
            "icr",
            "raw_cause",
            "index",
            "physical_entry",
            "valid",
            "running",
            "completion",
        ],
        &[
            "vector",
            "named",
            "irr_sample",
            "owned",
            "running",
            "wake",
            "physical_entry",
            "target_apic",
        ],
        &[
            "mechanism",
            "attempt",
            "away",
            "physical_entry",
            "target_apic",
        ],
        &[
            "mechanism",
            "attempt",
            "result",
            "terminal",
            "away",
            "physical_entry",
            "error",
        ],
        &["vector", "payload"],
        &["phase", "epoch", "initial", "lvt", "base", "svr"],
        &["old", "new", "epoch", "initial"],
        &["old", "input", "new", "disabled", "initial"],
        &["vector", "bank", "present"],
        &["vector", "accelerated", "isr_removed"],
        &["operation", "before", "after", "result"],
        &["operation", "page", "taken", "forwarded", "result"],
        &["register", "backing", "reported_vector"],
        &[
            "error",
            "guest_lvt",
            "guest_divide",
            "guest_initial",
            "held",
        ],
    ];
}

/// Last important observations retained independently of the recent ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Sticky {
    /// Last timer LVT write.
    TimerLvt,
    /// Last initial-count write.
    TimerInitial,
    /// Last divider write.
    TimerDivide,
    /// Last deadline write.
    TimerDeadline,
    /// Last guest timer stop or zeroing.
    TimerStop,
    /// Last physical timer program.
    TimerProgram,
    /// Last timer operation failure.
    TimerFailure,
    /// Last timer ownership transition.
    TimerOwnership,
    /// Last guest expiry.
    TimerExpiry,
    /// Last physical timer-vector match; a match does not prove the source.
    PhysicalTimer,
    /// Last sample before sleep.
    BeforeWait,
    /// Last command observed from this sender.
    IpiSent,
    /// Last target acceptance.
    IpiReceived,
    /// Last target refusal or uncertain publication.
    IpiRefused,
    /// Last publication that could not be confirmed across reset.
    PublicationUncertain,
    /// Last AVIC incomplete-IPI exit.
    AvicIncomplete,
    /// Last terminal wake failure.
    WakeFailure,
    /// Last actual doorbell handler arrival.
    WakeHandler,
    /// Last reset boundary.
    Reset,
    /// Last global APIC enable change.
    ApicBase,
    /// Last software-enable change.
    Spurious,
    /// Last software virtual commitment.
    Commit,
    /// Last observed virtual EOI.
    Eoi,
}

impl Sticky {
    /// Stable order of the independently retained categories.
    pub const ALL: [Self; 23] = [
        Self::TimerLvt,
        Self::TimerInitial,
        Self::TimerDivide,
        Self::TimerDeadline,
        Self::TimerStop,
        Self::TimerProgram,
        Self::TimerFailure,
        Self::TimerOwnership,
        Self::TimerExpiry,
        Self::PhysicalTimer,
        Self::BeforeWait,
        Self::IpiSent,
        Self::IpiReceived,
        Self::IpiRefused,
        Self::PublicationUncertain,
        Self::AvicIncomplete,
        Self::WakeFailure,
        Self::WakeHandler,
        Self::Reset,
        Self::ApicBase,
        Self::Spurious,
        Self::Commit,
        Self::Eoi,
    ];
}

/// A fixed-size event; `None` is unobserved, never a sampled zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    /// Operation being observed.
    pub kind: Kind,
    /// Message origin, if known.
    pub source: Option<Index>,
    /// Message destination or local controller, if known.
    pub target: Option<Index>,
    /// Independently sampled words, named by [`Kind::fields`].
    pub data: [Option<u64>; DATA_WORDS],
    /// An additional retention slot, independent of ordinary ring churn.
    ///
    /// Read-back records leave this `None`; [`Snapshot::retained`] supplies the
    /// actual retention category beside the record.
    pub sticky: Option<Sticky>,
}

impl Event {
    /// An observation with no inferred message origin or destination.
    #[must_use]
    pub const fn new(kind: Kind, data: [Option<u64>; DATA_WORDS]) -> Self {
        Self {
            kind,
            source: None,
            target: None,
            data,
            sticky: None,
        }
    }

    /// Attaches the known message origin and destination.
    #[must_use]
    pub fn between(mut self, source: CpuIndex, target: CpuIndex) -> Self {
        self.source = Some(source.into());
        self.target = Some(target.into());
        self
    }

    /// Retains this event beyond the recent sequence window.
    #[must_use]
    pub const fn retain(mut self, sticky: Sticky) -> Self {
        self.sticky = Some(sticky);
        self
    }
}

/// A committed record. Coherence covers the record, not the sampled hardware.
///
/// Formatting emits the positional payload of an `R` row documented by
/// [`schema`]; [`Entry`] supplies the row tag and slot-drop marker.
#[derive(Clone, Copy, Debug)]
pub struct Record {
    /// Per-controller reservation number.
    pub sequence: Sequence,
    /// Physical TSC sampled by the producer.
    pub tsc: u64,
    /// Controller whose preallocated ring owns this sequence.
    pub controller: Index,
    /// Executing processor, separate from the message's source.
    pub producer: Option<Index>,
    /// Reset epoch of the controller whose history owns the record.
    pub epoch: u64,
    /// Existing watchdog context, with its independent coherence indication.
    pub context: Option<Context>,
    /// Event and its individual field-availability markers.
    pub event: Event,
}

/// Why a requested sequence did or did not produce a readable record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Never used; meaningful for a sticky slot.
    Empty,
    /// Payload passed both sequence checks.
    Complete,
    /// In flight, changed while read, or otherwise not known committed.
    Partial,
    /// A later sequence has taken this slot.
    Overrun,
    /// This exact attempt was refused admission.
    Dropped,
}

/// One nonblocking slot read, with loss and incompleteness kept distinct.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    /// Sequence the reader requested.
    pub requested: Sequence,
    /// Sequence observed in the slot.
    pub observed: Sequence,
    /// Most recently published admission-drop marker for this slot.
    pub dropped: Sequence,
    /// Availability of a coherent payload.
    pub state: State,
    /// Present only when [`State::Complete`].
    pub record: Option<Record>,
}

/// A sequence-bounded report view; reading one record needs no large NMI
/// buffer.
///
/// Formatting emits a readable summary and compact positional rows. The caller
/// emits [`schema`] once before formatting any controller's history.
pub struct Snapshot<'a> {
    history: &'a History,
    /// Last reservation visible when the view was obtained.
    pub end: Sequence,
    /// Number of attempts before the bounded window, including any gaps.
    pub before_window: u64,
    /// Total refused ring admissions.
    pub dropped: u64,
    /// Total refused independent-retention admissions.
    pub sticky_dropped: u64,
    /// Sequence space exhausted; recording has permanently stopped.
    pub exhausted: bool,
}

impl Snapshot<'_> {
    /// Reads the fixed recent window in chronological reservation order.
    pub fn entries(&self) -> impl Iterator<Item = Entry> + '_ {
        let first = self.end.0.saturating_sub(CAPACITY as u64).saturating_add(1);
        (first..=self.end.0).map(|sequence| {
            self.history
                .slot(Sequence(sequence))
                .read(Some(Sequence(sequence)))
        })
    }

    /// Reads each important last observation, with independent drop markers.
    pub fn retained(&self) -> impl Iterator<Item = (Sticky, Entry)> + '_ {
        Sticky::ALL
            .into_iter()
            .map(|sticky| (sticky, self.history.sticky[sticky as usize].read(None)))
    }
}

impl fmt::Display for Snapshot<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            out,
            "LAPIC history end={} before-window={} dropped={} sticky-dropped={} exhausted={}",
            self.end.0, self.before_window, self.dropped, self.sticky_dropped, self.exhausted
        )?;
        for (sticky, entry) in self.retained() {
            writeln!(out, "T {:x} {entry}", sticky as u8)?;
        }
        for entry in self.entries() {
            writeln!(out, "{entry}")?;
        }
        Ok(())
    }
}

impl fmt::Display for Entry {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(record) = self.record {
            write!(out, "R {:x} {record}", self.dropped.0)
        } else {
            let state = match self.state {
                State::Empty => 'N',
                State::Complete => 'C',
                State::Partial => 'P',
                State::Overrun => 'O',
                State::Dropped => 'D',
            };
            write!(
                out,
                "E {state} {:x} {:x} {:x}",
                self.requested.0, self.observed.0, self.dropped.0
            )
        }
    }
}

impl fmt::Display for Record {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "{:x} {:x} {:x} ",
            self.sequence.0, self.controller.0, self.tsc
        )?;
        optional_word(out, self.producer.map(Index::get))?;
        write!(out, " {:x}", self.epoch)?;
        if let Some(context) = self.context {
            write!(
                out,
                " {:x} {:x} {:x} {}",
                context.selected_vmcb.as_u64(),
                context.level as u8,
                context.exit_sequence,
                u8::from(context.coherent),
            )?;
        } else {
            out.write_str(" - - - -")?;
        }
        for index in [self.event.source, self.event.target] {
            out.write_str(" ")?;
            optional_word(out, index.map(Index::get))?;
        }
        write!(out, " {:x}", self.event.kind as u8)?;
        for value in self.event.data {
            out.write_str(" ")?;
            optional_word(out, value)?;
        }
        Ok(())
    }
}

/// A sampled word or its explicit availability marker, with no repeated label.
fn optional_word(out: &mut fmt::Formatter<'_>, value: Option<u64>) -> fmt::Result {
    match value {
        Some(value) => write!(out, "{value:x}"),
        None => out.write_str("-"),
    }
}

/// Preallocated storage embedded in each controller, never cleared by reset.
#[derive(Debug)]
pub(crate) struct History {
    next: AtomicU64,
    dropped: AtomicU64,
    sticky_dropped: AtomicU64,
    exhausted: AtomicBool,
    ring: [Slot; CAPACITY],
    sticky: [Slot; Sticky::ALL.len()],
}

impl History {
    /// Empty storage, before the first controller reset.
    pub(crate) const fn new() -> Self {
        Self {
            next: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            sticky_dropped: AtomicU64::new(0),
            exhausted: AtomicBool::new(false),
            ring: [const { Slot::new() }; CAPACITY],
            sticky: [const { Slot::new() }; Sticky::ALL.len()],
        }
    }

    /// Reserves one number and tries each destination exactly once.
    pub(crate) fn record(&self, controller: CpuIndex, epoch: u64, event: Event) {
        let producer = registry::current()
            .ok()
            .map(crate::registers::Vlapic::index);
        let context = producer.and_then(|cpu| CONTEXT.get().and_then(|read| read(cpu)));
        self.store(Record {
            sequence: Sequence(0),
            tsc: processor::timestamp(),
            controller: controller.into(),
            producer: producer.map(Into::into),
            epoch,
            context,
            event,
        });
    }

    fn store(&self, mut record: Record) {
        if self.exhausted.load(Ordering::Relaxed) {
            return;
        }
        let sequence = self.next.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        if sequence == 0 || sequence > MAX_SEQUENCE {
            self.exhausted.store(true, Ordering::Release);
            return;
        }
        record.sequence = Sequence(sequence);
        if !self.slot(record.sequence).store(&record) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        if let Some(sticky) = record.event.sticky
            && !self.sticky[sticky as usize].store(&record)
        {
            self.sticky_dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn snapshot(&self) -> Snapshot<'_> {
        let end = self.next.load(Ordering::Acquire).min(MAX_SEQUENCE);
        Snapshot {
            history: self,
            end: Sequence(end),
            before_window: end.saturating_sub(CAPACITY as u64),
            dropped: self.dropped.load(Ordering::Acquire),
            sticky_dropped: self.sticky_dropped.load(Ordering::Acquire),
            exhausted: self.exhausted.load(Ordering::Acquire),
        }
    }

    fn slot(&self, sequence: Sequence) -> &Slot {
        // The remainder is strictly below the fixed array length.
        let index = usize::try_from(sequence.0 % CAPACITY as u64).unwrap_or(0);
        &self.ring[index]
    }
}

/// Single-admission atomic record, safe to inspect even if its writer froze.
#[derive(Debug)]
struct Slot {
    stamp: AtomicU64,
    dropped: AtomicU64,
    tsc: AtomicU64,
    controller: AtomicU64,
    producer: AtomicU64,
    epoch: AtomicU64,
    vmcb: AtomicU64,
    level: AtomicU64,
    exit: AtomicU64,
    context_flags: AtomicU64,
    kind: AtomicU64,
    source: AtomicU64,
    target: AtomicU64,
    valid: AtomicU64,
    data: [AtomicU64; DATA_WORDS],
}

impl Slot {
    const fn new() -> Self {
        Self {
            stamp: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            tsc: AtomicU64::new(0),
            producer: AtomicU64::new(UNKNOWN),
            controller: AtomicU64::new(0),
            epoch: AtomicU64::new(0),
            vmcb: AtomicU64::new(0),
            level: AtomicU64::new(0),
            exit: AtomicU64::new(0),
            context_flags: AtomicU64::new(0),
            kind: AtomicU64::new(0),
            source: AtomicU64::new(UNKNOWN),
            target: AtomicU64::new(UNKNOWN),
            valid: AtomicU64::new(0),
            data: [const { AtomicU64::new(0) }; DATA_WORDS],
        }
    }

    fn admit(&self, sequence: Sequence) -> bool {
        let before = self.stamp.load(Ordering::Acquire);
        let admitted = before & BUSY == 0
            && before >> 1 < sequence.0
            && self
                .stamp
                .compare_exchange(
                    before,
                    (sequence.0 << 1) | BUSY,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_ok();
        if !admitted {
            // A racing older failure can replace this marker. That loses only
            // specificity (Partial instead of Dropped), never a coherent record.
            self.dropped.store(sequence.0, Ordering::Release);
        }
        admitted
    }

    fn store(&self, record: &Record) -> bool {
        if !self.admit(record.sequence) {
            return false;
        }
        self.commit(record);
        true
    }

    /// Writes only after this producer won admission for this exact sequence.
    fn commit(&self, record: &Record) {
        self.tsc.store(record.tsc, Ordering::Release);
        self.controller
            .store(record.controller.0, Ordering::Release);
        self.producer
            .store(encode_index(record.producer), Ordering::Release);
        self.epoch.store(record.epoch, Ordering::Release);
        self.kind.store(record.event.kind as u64, Ordering::Release);
        self.source
            .store(encode_index(record.event.source), Ordering::Release);
        self.target
            .store(encode_index(record.event.target), Ordering::Release);
        let mut valid = 0;
        for (index, (word, value)) in self.data.iter().zip(record.event.data).enumerate() {
            if let Some(value) = value {
                valid |= 1 << index;
                word.store(value, Ordering::Release);
            }
        }
        self.valid.store(valid, Ordering::Release);
        let flags = if let Some(context) = record.context {
            self.vmcb
                .store(context.selected_vmcb.as_u64(), Ordering::Release);
            self.level.store(context.level as u64, Ordering::Release);
            self.exit.store(context.exit_sequence, Ordering::Release);
            CONTEXT_PRESENT
                | if context.coherent {
                    CONTEXT_COHERENT
                } else {
                    0
                }
        } else {
            0
        };
        self.context_flags.store(flags, Ordering::Release);
        self.stamp.store(record.sequence.0 << 1, Ordering::Release);
    }

    fn read(&self, requested: Option<Sequence>) -> Entry {
        let stamp = self.stamp.load(Ordering::Acquire);
        let observed = Sequence(stamp >> 1);
        let sequence = requested.unwrap_or(observed);
        let dropped = Sequence(self.dropped.load(Ordering::Acquire));
        let state = if observed > sequence {
            State::Overrun
        } else if dropped == sequence && sequence.0 != 0 {
            State::Dropped
        } else if observed < sequence || stamp & BUSY != 0 {
            State::Partial
        } else if stamp == 0 {
            State::Empty
        } else {
            State::Complete
        };
        let mut entry = Entry {
            requested: sequence,
            observed,
            dropped,
            state,
            record: None,
        };
        if state != State::Complete {
            return entry;
        }
        let record = self.payload(sequence);
        if self.stamp.load(Ordering::Acquire) == stamp && record.is_some() {
            entry.record = record;
        } else {
            entry.state = State::Partial;
        }
        entry
    }

    fn payload(&self, sequence: Sequence) -> Option<Record> {
        let kind = Kind::decode(self.kind.load(Ordering::Acquire))?;
        let valid = self.valid.load(Ordering::Acquire);
        let flags = self.context_flags.load(Ordering::Acquire);
        let context = if flags & CONTEXT_PRESENT == 0 {
            None
        } else {
            let level = match self.level.load(Ordering::Acquire) {
                value if value == Level::L1 as u64 => Level::L1,
                value if value == Level::L2 as u64 => Level::L2,
                value if value == Level::Service as u64 => Level::Service,
                _ => return None,
            };
            Some(Context {
                selected_vmcb: PhysAddr::new_truncate(self.vmcb.load(Ordering::Acquire)),
                level,
                exit_sequence: self.exit.load(Ordering::Acquire),
                coherent: flags & CONTEXT_COHERENT != 0,
            })
        };
        Some(Record {
            sequence,
            tsc: self.tsc.load(Ordering::Acquire),
            controller: Index(self.controller.load(Ordering::Acquire)),
            producer: decode_index(self.producer.load(Ordering::Acquire)),
            epoch: self.epoch.load(Ordering::Acquire),
            context,
            event: Event {
                kind,
                source: decode_index(self.source.load(Ordering::Acquire)),
                target: decode_index(self.target.load(Ordering::Acquire)),
                data: core::array::from_fn(|index| {
                    (valid & (1 << index) != 0).then(|| self.data[index].load(Ordering::Acquire))
                }),
                sticky: None,
            },
        })
    }
}

fn encode_index(index: Option<Index>) -> u64 {
    index.map_or(UNKNOWN, Index::get)
}

fn decode_index(word: u64) -> Option<Index> {
    (word != UNKNOWN).then_some(Index(word))
}

const BUSY: u64 = 1;
const MAX_SEQUENCE: u64 = u64::MAX >> 1;
const UNKNOWN: u64 = u64::MAX;
const CONTEXT_PRESENT: u64 = 1;
const CONTEXT_COHERENT: u64 = 2;
static CONTEXT: Once<fn(CpuIndex) -> Option<Context>> = Once::new();

#[cfg(test)]
mod tests {
    //! Deterministic stalled-writer cases and concurrent atomic-payload checks.

    extern crate std;

    use core::{hint::black_box, sync::atomic::Ordering};

    use super::{
        CAPACITY, Context, Event, History, Index, Kind, Level, MAX_SEQUENCE, PhysAddr, Record,
        Sequence, Slot, State, Sticky, TimerError, schema,
    };

    fn sample(value: u64) -> Record {
        Record {
            sequence: Sequence(value),
            tsc: value,
            controller: Index(0),
            producer: Some(Index(1)),
            epoch: value,
            context: Some(Context {
                selected_vmcb: PhysAddr::new(0x1000),
                level: Level::L1,
                exit_sequence: value,
                coherent: true,
            }),
            event: Event::new(Kind::TimerWrite, [Some(value); super::DATA_WORDS]),
        }
    }

    #[test]
    fn timer_error_mapping_preserves_known_backend_causes() {
        use apic::{ApicError, Source};
        use descriptors::Vector;

        for (error, expected) in [
            (ApicError::WrongTimerMode, TimerError::WrongMode),
            (ApicError::NoTscDeadline, TimerError::NoDeadline),
            (ApicError::Calibration, TimerError::Calibration),
            (ApicError::NotInstalled, TimerError::NotInstalled),
            (ApicError::NotEnabled, TimerError::NotEnabled),
            (
                ApicError::NoSuchLvt {
                    which: Source::Timer,
                },
                TimerError::NoSuchLvt,
            ),
            (
                ApicError::IllegalVector {
                    vector: Vector::new(0),
                },
                TimerError::IllegalVector,
            ),
            (ApicError::Clock, TimerError::Unclassified),
            (ApicError::NoApic, TimerError::Unclassified),
        ] {
            assert_eq!(TimerError::of(error), expected);
        }
    }

    #[test]
    fn timer_failure_identity_survives_churn_and_compact_formatting() {
        for error in TimerError::ALL {
            let history = History::new();
            let mut record = sample(1);
            record.event.kind = Kind::TimerFailure;
            record.event.data[0] = Some(error as u64);
            record.event.sticky = Some(Sticky::TimerFailure);
            history.store(record);
            for value in 2..=CAPACITY as u64 + 2 {
                history.store(sample(value));
            }
            let entry = history.sticky[Sticky::TimerFailure as usize].read(None);
            let retained = entry
                .record
                .expect("failure retained independently of the ring");
            assert_eq!(retained.event.kind, Kind::TimerFailure);
            assert_eq!(retained.event.data[0], Some(error as u64));
            let text = std::format!("{entry}");
            let words: std::vec::Vec<_> = text.split_ascii_whitespace().collect();
            assert_eq!(
                u8::from_str_radix(words[13], 16),
                Ok(Kind::TimerFailure as u8)
            );
            assert_eq!(u8::from_str_radix(words[14], 16), Ok(error as u8));
        }
    }

    #[test]
    fn wrap_is_explicit_and_a_stale_view_does_not_read_the_replacement() {
        let history = History::new();
        history.store(sample(1));
        let old = history.snapshot();
        for value in 2..=CAPACITY as u64 + 1 {
            history.store(sample(value));
        }
        let entry = old.entries().next().expect("the first attempt");
        assert_eq!(entry.state, State::Overrun);
        assert!(entry.record.is_none());
        let view = history.snapshot();
        assert_eq!(view.before_window, 1);
        assert_eq!(view.entries().count(), CAPACITY);
        assert!(view.entries().all(|entry| entry.state == State::Complete));
    }

    #[test]
    fn an_nmi_reader_never_calls_an_uncommitted_payload_complete() {
        let slot = Slot::new();
        assert!(slot.admit(Sequence(1)));
        slot.tsc.store(99, Ordering::Release);
        slot.data[0].store(123, Ordering::Release);
        let entry = slot.read(Some(Sequence(1)));
        assert_eq!(entry.state, State::Partial);
        assert!(entry.record.is_none());
        assert!(
            !slot.admit(Sequence(65)),
            "a reentrant producer cannot wait for this one"
        );
        assert_eq!(slot.read(Some(Sequence(65))).state, State::Dropped);
        slot.commit(&sample(1));
        assert_eq!(slot.read(Some(Sequence(1))).state, State::Complete);
    }

    #[test]
    fn reentrancy_commits_a_different_slot_and_keeps_sticky_on_ring_collision() {
        let history = History::new();
        history.next.store(1, Ordering::Relaxed);
        assert!(history.slot(Sequence(1)).admit(Sequence(1)));
        history.store(sample(2));
        assert_eq!(history.slot(Sequence(2)).read(None).state, State::Complete);
        for value in 3..=CAPACITY as u64 {
            history.store(sample(value));
        }
        let mut important = sample(CAPACITY as u64 + 1);
        important.event.sticky = Some(Sticky::TimerStop);
        history.store(important);
        let view = history.snapshot();
        assert_eq!(view.dropped, 1);
        assert_eq!(
            view.entries().last().expect("collision").state,
            State::Dropped
        );
        let retained = history.sticky[Sticky::TimerStop as usize].read(None);
        assert_eq!(retained.state, State::Complete);
        assert_eq!(
            retained.record.expect("independent retention").tsc,
            important.tsc
        );
        history.slot(Sequence(1)).commit(&sample(1));
        assert_eq!(
            history.slot(Sequence(65)).read(Some(Sequence(65))).state,
            State::Dropped
        );
    }

    #[test]
    fn delayed_older_producer_cannot_overwrite_a_later_commit() {
        let slot = Slot::new();
        assert!(slot.store(&sample(65)));
        assert!(!slot.store(&sample(1)));
        let record = slot.read(Some(Sequence(65))).record.expect("newer record");
        assert_eq!(record.tsc, 65);
        assert_eq!(record.event.data, [Some(65); super::DATA_WORDS]);
    }

    #[test]
    fn important_last_event_survives_ring_churn() {
        let history = History::new();
        let mut stopped = sample(1);
        stopped.event = stopped.event.retain(Sticky::TimerStop);
        history.store(stopped);
        for value in 2..=CAPACITY as u64 * 4 {
            history.store(sample(value));
        }
        let entry = history
            .snapshot()
            .retained()
            .find(|(sticky, _)| *sticky == Sticky::TimerStop)
            .expect("stop category")
            .1;
        assert_eq!(entry.record.expect("stop survives").tsc, 1);
    }

    #[test]
    fn busy_retention_does_not_block_ring_or_erase_its_drop_marker() {
        let history = History::new();
        history.next.store(1, Ordering::Relaxed);
        let sticky = &history.sticky[Sticky::TimerStop as usize];
        assert!(sticky.admit(Sequence(1)));
        let mut next = sample(2);
        next.event.sticky = Some(Sticky::TimerStop);
        history.store(next);
        assert_eq!(history.snapshot().sticky_dropped, 1);
        assert_eq!(history.slot(Sequence(2)).read(None).state, State::Complete);
        assert_eq!(sticky.read(None).state, State::Partial);
        assert_eq!(sticky.read(None).dropped, Sequence(2));
    }

    #[test]
    fn unsampled_zero_and_partial_context_remain_distinct() {
        let slot = Slot::new();
        let mut record = sample(1);
        record.event.data[0] = None;
        record.event.data[1] = Some(0);
        record.context.as_mut().expect("context").coherent = false;
        assert!(slot.store(&record));
        let read = slot.read(None).record.expect("atomic record");
        assert_eq!(read.event.data[0], None);
        assert_eq!(read.event.data[1], Some(0));
        assert!(!read.context.expect("context").coherent);
        let text = std::format!("{read}");
        let words: std::vec::Vec<_> = text.split_ascii_whitespace().collect();
        assert_eq!(words.len(), 20, "fixed metadata and all eight data words");
        assert_eq!(
            words[8], "0",
            "context coherence is independent of the record"
        );
        assert_eq!(words[12], "-", "unobserved first data word");
        assert_eq!(words[13], "0", "observed zero second data word");
    }

    #[test]
    fn compact_rows_keep_provenance_context_and_unnamed_payload_words() {
        let slot = Slot::new();
        let mut record = sample(0x123);
        record.controller = Index(0xA);
        record.producer = None;
        record.event.kind = Kind::WakeHandler;
        record.event.source = Some(Index(0xB));
        record.event.target = Some(Index(0xC));
        record.event.data = [None; super::DATA_WORDS];
        record.event.data[0] = Some(0);
        record.event.data[7] = Some(u64::MAX);
        record.context = None;
        assert!(slot.store(&record));
        slot.dropped.store(0x10, Ordering::Release);
        let text = std::format!("{}", slot.read(None));
        let words: std::vec::Vec<_> = text.split_ascii_whitespace().collect();
        assert_eq!(words.len(), 22);
        assert_eq!(&words[..7], &["R", "10", "123", "a", "123", "-", "123"]);
        assert_eq!(&words[7..13], &["-", "-", "-", "-", "b", "c"]);
        assert_eq!(
            u8::from_str_radix(words[13], 16),
            Ok(Kind::WakeHandler as u8)
        );
        assert_eq!(&words[14..21], &["0", "-", "-", "-", "-", "-", "-"]);
        assert_eq!(u64::from_str_radix(words[21], 16), Ok(u64::MAX));
        assert!(
            !text.contains("unobserved"),
            "the schema, not each row, names the marker"
        );
    }

    #[test]
    fn sequence_exhaustion_never_reuses_a_committed_stamp() {
        let history = History::new();
        history.next.store(MAX_SEQUENCE - 1, Ordering::Relaxed);
        history.store(sample(1));
        history.store(sample(2));
        history.store(sample(3));
        assert!(history.snapshot().exhausted);
        assert_eq!(history.next.load(Ordering::Relaxed), MAX_SEQUENCE + 1);
    }

    #[test]
    fn concurrent_remote_producers_never_publish_a_torn_coherent_record() {
        let history = History::new();
        std::thread::scope(|scope| {
            for producer in 0..4 {
                let history = &history;
                scope.spawn(move || {
                    for value in 1..=5_000 {
                        let mut record = sample(producer * 5_000 + value);
                        if value % 11 == 0 {
                            record.event.sticky = Some(Sticky::TimerStop);
                        }
                        history.store(record);
                    }
                });
            }
            for _ in 0..500 {
                for entry in history.snapshot().entries() {
                    if let Some(record) = entry.record {
                        assert_eq!(entry.state, State::Complete);
                        assert_eq!(record.epoch, record.tsc);
                        assert_eq!(record.context.expect("context").exit_sequence, record.tsc);
                        assert!(
                            record
                                .event
                                .data
                                .iter()
                                .all(|value| *value == Some(record.tsc))
                        );
                    }
                }
            }
        });
        assert_eq!(history.snapshot().end, Sequence(20_000));
    }

    #[test]
    fn schema_names_every_kind_and_keeps_uncertainty_explicit() {
        let mut text = std::string::String::new();
        schema(&mut text).expect("string formatting");
        for (index, kind) in Kind::ALL.into_iter().enumerate() {
            assert_eq!(
                kind as usize, index,
                "field table follows event discriminants"
            );
            assert!(text.contains(&std::format!("{kind:?}:")));
        }
        assert_eq!(
            Kind::TimerConfiguration.fields(),
            &[
                "operation",
                "result",
                "guest_lvt",
                "guest_divide",
                "guest_initial",
                "current",
                "deadline",
                "held",
            ],
        );
        assert!(text.contains("Uncertain"));
        assert!(text.contains("CommandStuck"));
        assert!(text.contains("-=unobserved, not zero"));
        assert!(text.contains("0=input 1=program 2=rebase"));
        assert_eq!(Kind::DeadlineWrite.fields()[6], "guest_lvt");
        assert_eq!(Kind::TimerSources.fields()[2], "requested_at");
        assert_eq!(
            Kind::TimerFailure.fields(),
            &[
                "error",
                "guest_lvt",
                "guest_divide",
                "guest_initial",
                "held"
            ],
        );
        for error in TimerError::ALL {
            assert!(text.contains(&std::format!("{:x}={error:?}", error as u8)));
        }
    }

    #[test]
    fn maximum_formatted_history_size() {
        const PROCESSORS: usize = 16;
        const REPORT_CAPACITY: usize = 512 * 1024;
        let mut legend = std::string::String::new();
        schema(&mut legend).expect("schema formatting");
        std::println!("schema={} bytes once per report", legend.len());
        for (label, index) in [
            ("maximum-width indices", u64::MAX - 1),
            ("16-CPU indices", (PROCESSORS - 1) as u64),
        ] {
            let history = History::new();
            history
                .next
                .store(MAX_SEQUENCE - CAPACITY as u64, Ordering::Relaxed);
            let mut record = Record {
                sequence: Sequence(0),
                tsc: u64::MAX,
                controller: Index(index),
                producer: Some(Index(index)),
                epoch: u64::MAX,
                context: Some(Context {
                    selected_vmcb: PhysAddr::new_truncate(u64::MAX),
                    level: Level::Service,
                    exit_sequence: u64::MAX,
                    coherent: true,
                }),
                event: Event {
                    kind: Kind::AvicTrap,
                    source: Some(Index(index)),
                    target: Some(Index(index)),
                    data: [Some(u64::MAX); super::DATA_WORDS],
                    sticky: None,
                },
            };
            for offset in 0..CAPACITY {
                record.event.sticky = Some(Sticky::ALL[offset % Sticky::ALL.len()]);
                history.store(record);
            }
            for slot in history.ring.iter().chain(history.sticky.iter()) {
                slot.dropped
                    .store(MAX_SEQUENCE - CAPACITY as u64 - 1, Ordering::Release);
            }
            history.dropped.store(u64::MAX, Ordering::Relaxed);
            history.sticky_dropped.store(u64::MAX, Ordering::Relaxed);
            let view = history.snapshot();
            assert_eq!(
                view.entries()
                    .filter(|entry| entry.state == State::Complete)
                    .count(),
                CAPACITY
            );
            assert!(
                view.retained()
                    .all(|(_, entry)| entry.state == State::Complete)
            );
            let text = std::format!("{view}");
            let total = text.len() * PROCESSORS + legend.len();
            std::println!(
                "{label}: {} bytes/CPU, {} bytes x {PROCESSORS}, {total} bytes including one schema",
                text.len(),
                text.len() * PROCESSORS,
            );
            assert!(
                total < REPORT_CAPACITY,
                "history alone must leave room for the other report sections"
            );
        }
    }

    #[test]
    #[ignore = "manual release-mode host recorder cost measurement"]
    fn recorder_overhead() {
        const ITERATIONS: u64 = 200_000;
        for sticky in [None, Some(Sticky::TimerStop)] {
            let history = History::new();
            let mut record = sample(1);
            record.event.sticky = sticky;
            let start = std::time::Instant::now();
            for _ in 0..ITERATIONS {
                black_box(record);
            }
            let baseline = start.elapsed().as_nanos();
            let start = std::time::Instant::now();
            for _ in 0..ITERATIONS {
                record.tsc = processor::timestamp();
                history.store(black_box(record));
            }
            let elapsed = start.elapsed().as_nanos();
            std::println!(
                "sticky={sticky:?}: {} ns/event gross, {} ns/event above copy baseline; history={} bytes; context provider excluded",
                elapsed / u128::from(ITERATIONS),
                elapsed.saturating_sub(baseline) / u128::from(ITERATIONS),
                size_of::<History>(),
            );
            assert_eq!(history.snapshot().end, Sequence(ITERATIONS));
        }
    }
}
