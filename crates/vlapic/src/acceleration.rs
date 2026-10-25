//! The model's half of hardware delivery.
//!
//! [`avic`] decides when the hardware drives a controller and builds what it
//! drives through. What any of that means for a register is this crate's: which
//! face a controller is in, what an exit the hardware raised asks of the model,
//! which processors a command names, and which processor's logical identity
//! goes where. Everything here is a function the exit loop calls on the
//! processor it concerns.
//!
//! Because the controller's banks, task priority and command live in its
//! register page, none of this moves state between the model and the hardware:
//! a request the hardware delivered is a request the model sees, and an
//! acknowledgement the model performs is one the hardware sees.

use avic::{Completion, Demotion, Driver, GuestMemory, Identity, Machine, Policy, Register};
use cpu::ApicId;
use descriptors::Vector;
use log::{error, trace, warn};
use paging::AddressSpace;
use svm::avic::{IncompleteIpiExit, IpiFailure, UnacceleratedAccessExit};
use vcpu::Vcpu;
use x86_64::PhysAddr;

use crate::{
    VlapicError,
    delivery::{self, doorbell, error},
    face::{dispatch, table::Access},
    machine::{current, diagnostics::Report, ownership, registry},
    priority,
    registers::{
        Vlapic,
        base::{ApicBase, Mode},
        error::Errors,
        icr::{Command, DestinationMode, Shorthand},
    },
};

/// Builds the tables hardware delivery runs on, over every startable
/// processor's register page, and publishes the logical identities the
/// processors already hold.
///
/// Called once, on the boot processor, after [`crate::install`] and before any
/// guest runs, on a machine whose policy lets the hardware drive.
///
/// # Errors
///
/// [`VlapicError::NotInstalled`] before the controllers exist, or
/// [`VlapicError::Avic`] for whatever provisioning refused.
pub fn provision(
    space: &mut AddressSpace,
    policy: Policy,
) -> Result<vcpu::AvicTables, VlapicError> {
    let lapics = registry::lapics()?;
    let processors = lapics
        .all()
        .iter()
        .filter(|vlapic| vlapic.startable())
        .map(|vlapic| avic::Processor {
            index: vlapic.index(),
            apic_id: vlapic.apic_id(),
            page: vlapic.page_address(),
        });
    let machine = avic::provision(space, policy, apic_page(), processors)?;
    relayout_on(machine);
    Ok(machine.tables())
}

/// The guest physical address the controllers' register page appears at.
#[must_use]
pub const fn apic_page() -> PhysAddr {
    PhysAddr::new(ApicBase::DEFAULT_PAGE)
}

/// Where the calling processor's register page is.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn register_page() -> Result<PhysAddr, VlapicError> {
    Ok(current()?.page_address())
}

/// Brings this processor's primary block into agreement with the machine's
/// delivery and its guest's controller, on the way into the guest.
///
/// Nothing at all on a machine that provisioned no hardware delivery.
///
/// # Errors
///
/// [`VlapicError::Unenterable`] where the guest must not be entered: its
/// controller is in the older face, cannot be armed, and the register page
/// cannot be withheld from the hardware. As [`crate::read_msr`] otherwise.
pub fn reconcile(vcpu: &mut Vcpu, memory: &impl GuestMemory) -> Result<(), VlapicError> {
    let Some(machine) = avic::machine() else {
        return Ok(());
    };
    let vlapic = current()?;
    machine.reconcile(vcpu, vlapic.index(), face(vlapic.mode()), memory)?;
    Ok(())
}

/// Takes hardware delivery off this processor, whose guest is being reset or
/// waits to be started.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn disarm(vcpu: &mut Vcpu) -> Result<(), VlapicError> {
    if let Some(machine) = avic::machine() {
        machine.disarm(vcpu, current()?.index());
    }
    Ok(())
}

/// Stops every peer's hardware delivering into `vlapic`'s register page, for a
/// controller its guest is switching off from the exit being answered.
///
/// Nothing at all on a machine that provisioned no hardware delivery.
pub(crate) fn withdraw(vlapic: &Vlapic) {
    if let Some(machine) = avic::machine() {
        machine.withdraw(vlapic.index());
    }
}

/// Says this processor is entering its guest, so that a peer's hardware rings
/// it rather than exiting. The last thing an entry does.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn present(vcpu: &Vcpu) -> Result<(), VlapicError> {
    if let Some(machine) = avic::machine() {
        machine.present(vcpu, current()?.index());
    }
    Ok(())
}

/// Says this processor is not running its guest for a while: before a halt's
/// last look at its controller, before the look that decides its guest's guest
/// runs, and before the host runs work of its own in the guest's place.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn absent() -> Result<(), VlapicError> {
    if let Some(machine) = avic::machine() {
        machine.absent(current()?.index());
    }
    Ok(())
}

/// Finishes an interrupt between the guest's processors the hardware started
/// and could not.
///
/// Always resumes the guest: every answer completes the interrupt in software,
/// wakes whoever the hardware already delivered to, or records the refusal the
/// architecture makes of the command.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn incomplete_ipi(exit: IncompleteIpiExit) -> Result<(), VlapicError> {
    let sender = current()?;
    let lapics = registry::lapics()?;
    let (completion, demotion) = avic::incomplete(exit.cause());
    #[cfg(not(feature = "no-crash"))]
    record_incomplete(sender, exit, completion);
    if let Some(machine) = avic::machine() {
        if exit.cause() == IpiFailure::InvalidBackingPage {
            report_invalid_page(sender, machine, exit);
        }
        if let Some(reason) = demotion {
            machine.demote(reason);
        }
    }
    let command = Command::from_bits(exit.icr());
    trace!(
        "vlapic: {} finishing {:?} for command {:#018x}: {completion:?}",
        sender.index(),
        exit.cause(),
        exit.icr()
    );
    match completion {
        Completion::Software => {
            delivery::send(sender, lapics.all(), command);
            sender.clear_command_busy();
        }
        Completion::Wake => wake(
            sender,
            lapics.all(),
            Resolved::of(command, sender.mode()),
            command.vector(),
        ),
        Completion::Discard => {
            error::noticed(sender, Errors::SEND_ILLEGAL_VECTOR);
            sender.clear_command_busy();
        }
    }
    Ok(())
}

/// Performs what a register write the hardware completed into the register
/// page asks for beyond the store.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn unaccelerated_trap(exit: UnacceleratedAccessExit) -> Result<(), VlapicError> {
    let vlapic = current()?;
    // The exit's offset is masked to an aligned slot of the page, which every
    // offset names.
    if let Some(register) = Register::at(u64::from(exit.offset())) {
        trapped(vlapic, register, exit.eoi_vector());
    }
    Ok(())
}

/// Stops the machine trusting hardware delivery after it exited for an x2APIC
/// register it is never handed.
///
/// The guest is not stepped past the instruction: at its next entry the
/// processor is unarmed and the access is intercepted, and answered as every
/// intercepted access is.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn unaccelerated_refused(exit: UnacceleratedAccessExit) -> Result<(), VlapicError> {
    let vlapic = current()?;
    if vlapic.diagnostics().say(Report::Unperformable) {
        warn!(
            "vlapic: {} took an exit for x2APIC register {:#x} ({}), which the hardware is never \
             handed",
            vlapic.index(),
            Register::at(u64::from(exit.offset())).map_or(0, Register::msr),
            if exit.is_write() { "write" } else { "read" }
        );
    }
    if let Some(machine) = avic::machine() {
        machine.demote(Demotion::UnperformableAccess);
    }
    Ok(())
}

/// What a trapped access to `register` owes, given the vector the hardware
/// reported for an acknowledgement.
fn trapped(vlapic: &Vlapic, register: Register, reported: Option<u8>) {
    if register == Register::END_OF_INTERRUPT {
        let top = vlapic.servicing();
        let owed = top.is_some_and(|vector| vlapic.ledger().owes(vector));
        if let Some(vector) = acknowledged(top, reported, owed) {
            vlapic.acknowledged(vector, &apic::local().ok());
        }
        return;
    }
    match Access::of(register, vlapic.mode(), vlapic.model()) {
        Access::ReadWrite | Access::WriteOnly => {
            let value = vlapic
                .page()
                .register(register)
                .load(core::sync::atomic::Ordering::Acquire);
            #[cfg(not(feature = "no-crash"))]
            {
                use crate::trace::{Event, Kind};

                vlapic.record(Event::new(
                    Kind::AvicTrap,
                    [
                        Some(u64::from(register.offset())),
                        Some(u64::from(value)),
                        reported.map(u64::from),
                        None,
                        None,
                        None,
                        None,
                        None,
                    ],
                ));
            }
            dispatch::acted(vlapic, dispatch::write(vlapic, register, value));
        }
        // The hardware stored the guest's word over a register the guest may
        // not write, or over a slot that holds none: the page goes back to what
        // the model answers there.
        access => {
            if access == Access::Absent {
                dispatch::illegal_register(vlapic, u64::from(register.offset()));
            }
            vlapic.page().restore(register);
            vlapic.project();
        }
    }
}

/// Which vector a trapped acknowledgement retired.
///
/// The hardware names it, and may or may not have cleared its in-service bit
/// before exiting. Where it names nothing usable, the top of the in-service
/// bank is the vector only where real hardware is owed an acknowledgement for
/// it: a trap is raised only for a vector whose trigger-mode bit is set, and
/// one is set only for an arrival whose acknowledgement is withheld. Acting on
/// any other top would retire an interrupt the guest is still servicing.
fn acknowledged(top: Option<Vector>, reported: Option<u8>, owed: bool) -> Option<Vector> {
    reported
        .map(Vector::new)
        .filter(|vector| priority::legal(*vector))
        .or_else(|| top.filter(|_| owed))
}

/// Says once per machine that the hardware reported a table entry naming a
/// page it could not use, with the entry this hypervisor holds at the index.
fn report_invalid_page(sender: &Vlapic, machine: &Machine, exit: IncompleteIpiExit) {
    if sender.diagnostics().say(Report::InvalidPage) {
        error!(
            "vlapic: {} reported an unusable register page for command {:#018x} at index {:#x}, \
             where the physical table holds {:?}",
            sender.index(),
            exit.icr(),
            exit.index(),
            machine.physical_entry(usize::from(exit.index()))
        );
    }
}

/// Wakes every target of a command the hardware delivered and could not
/// announce.
///
/// The hardware sets the request bit in every valid destination's page before
/// it exits for the ones that are not running (AMD64 Architecture
/// Programmer's Manual, volume 2, section 15.29.6.1, steps 5 and 6), and the
/// exit names only one of them. So a processor the command may have named is
/// owed a wake only while `vector` is still requested in its page: a
/// processor the hardware did not deliver to never had the bit, and one that
/// has already taken the interrupt is one that ran — which is what the wake is
/// for. Without that, every logically addressed or broadcast interrupt that
/// found one processor halted would wake every halted processor on the
/// machine.
fn wake(from: &Vlapic, lapics: &[Vlapic], resolved: Resolved, vector: Vector) {
    let machine = avic::machine();
    for target in lapics {
        let running = machine.is_some_and(|machine| machine.running(target.apic_id()));
        let named = resolved.names(target.apic_id());
        // Keep the original short-circuit read: unnamed controllers need not
        // have their request bank touched just for diagnostics.
        let requested = named && target.requests(vector);
        let wake = requested
            && owed(
                target.index() == from.index(),
                ownership::owns(target),
                running,
            );
        #[cfg(not(feature = "no-crash"))]
        if named {
            use crate::trace::{Event, Kind};

            let entry = machine.and_then(|machine| {
                usize::try_from(target.apic_id().get())
                    .ok()
                    .and_then(|index| machine.physical_entry(index))
            });
            target.record(
                Event::new(
                    Kind::AvicWake,
                    [
                        Some(u64::from(vector.number())),
                        Some(u64::from(named)),
                        Some(u64::from(requested)),
                        Some(u64::from(ownership::owns(target))),
                        Some(u64::from(running)),
                        Some(u64::from(wake)),
                        entry.map(svm::avic::PhysicalApicEntry::into_bits),
                        Some(u64::from(target.apic_id().get())),
                    ],
                )
                .between(from.index(), target.index()),
            );
        }
        if wake {
            target.heard();
            target.summoned();
            doorbell::interrupt(from, target);
            from.diagnostics().kicked();
        }
    }
}

/// Keeps raw hardware cause encodings, without guessing a logical index's
/// target.
#[cfg(not(feature = "no-crash"))]
fn record_incomplete(sender: &Vlapic, exit: IncompleteIpiExit, completion: Completion) {
    use crate::trace::{Event, Kind, Sticky};

    let command = Command::from_bits(exit.icr());
    let physical_index = match exit.cause() {
        IpiFailure::InvalidBackingPage => Some(usize::from(exit.index())),
        IpiFailure::InvalidTarget | IpiFailure::TargetNotRunning
            if command.destination_mode() == DestinationMode::Physical
                && command.shorthand() == Shorthand::None =>
        {
            Some(usize::from(exit.index()))
        }
        _ => None,
    };
    let entry = avic::machine()
        .and_then(|machine| physical_index.and_then(|index| machine.physical_entry(index)));
    let mut event = Event::new(
        Kind::AvicIncomplete,
        [
            Some(exit.icr()),
            Some(u64::from(exit.reported())),
            Some(u64::from(exit.index())),
            entry.map(svm::avic::PhysicalApicEntry::into_bits),
            entry.map(|entry| u64::from(entry.valid())),
            entry.map(|entry| u64::from(entry.is_running())),
            Some(completion as u64),
            None,
        ],
    )
    .retain(Sticky::AvicIncomplete);
    event.source = Some(sender.index().into());
    sender.record(event);
}

/// Which processors the hardware resolved a command to.
///
/// Derived from the command alone: the model's identities and the tables the
/// hardware resolved through can disagree for a moment wherever a guest is
/// moving one, and a wake that misses a target the hardware really did
/// deliver to leaves it halted with a request it never looks at. So every set
/// the exit's single index cannot name is the whole machine, and a redundant
/// wake costs one exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resolved {
    /// The sender alone, which is out of the guest answering this exit.
    Sender,
    /// The processor with this identifier.
    Identifier(u32),
    /// Every processor.
    Every,
}

impl Resolved {
    /// What the hardware resolved `command` to, the destination read in the
    /// width the face the sender wrote it through gives it.
    const fn of(command: Command, sender: Mode) -> Self {
        match command.shorthand() {
            Shorthand::Myself => Self::Sender,
            Shorthand::All | Shorthand::Others => Self::Every,
            Shorthand::None => match command.destination_mode() {
                DestinationMode::Logical => Self::Every,
                DestinationMode::Physical if command.is_broadcast(sender) => Self::Every,
                DestinationMode::Physical => Self::Identifier(command.destination(sender)),
            },
        }
    }

    /// Whether the hardware could have resolved the command to `apic_id`.
    const fn names(self, apic_id: ApicId) -> bool {
        match self {
            Self::Sender => false,
            Self::Identifier(identifier) => apic_id.get() == identifier,
            Self::Every => true,
        }
    }
}

/// Whether a target of a delivered command is owed a wake: not the sender,
/// which is answering this exit and looks on its way back in; a processor this
/// hypervisor runs; and one not inside its guest, where entering it looked.
const fn owed(sender: bool, owned: bool, running: bool) -> bool {
    !sender && owned && !running
}

/// Recomputes the logical table from every running processor's identity, after
/// one of them moved.
pub(crate) fn relayout() {
    if let Some(machine) = avic::machine() {
        relayout_on(machine);
    }
}

/// The same, on a machine already in hand.
fn relayout_on(machine: &Machine) {
    let Ok(lapics) = registry::lapics() else {
        return;
    };
    machine.relayout(|| lapics.all().iter().filter_map(identity));
}

/// One processor's logical identity, if it is running the guest.
fn identity(vlapic: &Vlapic) -> Option<Identity> {
    if !ownership::owns(vlapic) || !vlapic.startup().running() {
        return None;
    }
    match vlapic.mode() {
        Mode::Disabled => None,
        Mode::XApic => Some(Identity::XApic {
            apic_id: vlapic.apic_id(),
            logical: vlapic.logical_destination(Mode::XApic),
            format: vlapic.destination_format(),
        }),
        Mode::X2Apic => Some(Identity::X2Apic),
    }
}

/// Rings a target the software path has just given a request, where the
/// hardware drives it and it is inside its guest — answering whether it did.
pub(crate) fn ring(target: &Vlapic) -> bool {
    avic::machine().is_some_and(|machine| machine.ring(target.apic_id()))
}

/// The face a controller in `mode` is in, as the machine's delivery asks it.
const fn face(mode: Mode) -> avic::Mode {
    match mode {
        Mode::Disabled => avic::Mode::Disabled,
        Mode::XApic => avic::Mode::XApic,
        Mode::X2Apic => avic::Mode::X2Apic,
    }
}

/// Who delivers the calling processor's interrupts on the run `vcpu`'s block
/// describes.
#[must_use]
pub fn driver(vcpu: &Vcpu) -> Driver {
    avic::driver(vcpu)
}

#[cfg(test)]
mod tests {
    //! The decisions here that need no controller: which vector a trapped
    //! acknowledgement retired, which processors a command named, and which of
    //! them is owed a wake.

    use cpu::ApicId;
    use descriptors::Vector;

    use super::{Resolved, acknowledged, owed};
    use crate::registers::{base::Mode, icr::Command};

    const FIXED: u32 = 0x0000_0030;
    const LOGICAL: u32 = FIXED | 1 << 11;
    const MYSELF: u32 = FIXED | 0b01 << 18;
    const ALL: u32 = FIXED | 0b10 << 18;
    const OTHERS: u32 = FIXED | 0b11 << 18;

    #[test]
    fn a_reported_vector_is_the_one_retired_whatever_the_bank_says() {
        let top = Some(Vector::new(0x31));
        for owed in [false, true] {
            assert_eq!(acknowledged(top, Some(0x42), owed), Some(Vector::new(0x42)));
            assert_eq!(
                acknowledged(None, Some(0x42), owed),
                Some(Vector::new(0x42))
            );
        }
    }

    #[test]
    fn a_report_of_nothing_retires_only_a_top_real_hardware_is_owed_for() {
        let top = Some(Vector::new(0x42));
        for reported in [None, Some(0x00), Some(0x0F)] {
            assert_eq!(acknowledged(top, reported, true), top);
            assert_eq!(acknowledged(top, reported, false), None);
            assert_eq!(acknowledged(None, reported, true), None);
        }
    }

    #[test]
    fn a_directed_physical_command_names_one_identifier_in_the_senders_width() {
        let narrow = Command::from_halves(FIXED, 0x0500_0000);
        assert_eq!(Resolved::of(narrow, Mode::XApic), Resolved::Identifier(5));
        let wide = Command::from_bits(0x0000_0105_0000_0030);
        assert_eq!(
            Resolved::of(wide, Mode::X2Apic),
            Resolved::Identifier(0x105)
        );
        assert!(Resolved::Identifier(5).names(ApicId::new(5)));
        assert!(!Resolved::Identifier(5).names(ApicId::new(0x105)));
    }

    #[test]
    fn every_set_the_exits_index_cannot_name_is_the_whole_machine() {
        for (command, sender) in [
            (Command::from_halves(FIXED, 0xFF00_0000), Mode::XApic),
            (Command::from_bits(0xFFFF_FFFF_0000_0030), Mode::X2Apic),
            (Command::from_halves(ALL, 0x0500_0000), Mode::XApic),
            (Command::from_halves(OTHERS, 0x0500_0000), Mode::XApic),
            (Command::from_halves(LOGICAL, 0x0200_0000), Mode::XApic),
            (Command::from_bits(0x0000_0002_0000_0830), Mode::X2Apic),
        ] {
            let resolved = Resolved::of(command, sender);
            assert_eq!(resolved, Resolved::Every, "{:#018x}", command.bits());
            for id in [0, 5, 0x105] {
                assert!(resolved.names(ApicId::new(id)));
            }
        }
    }

    #[test]
    fn a_command_to_the_sender_alone_names_nobody_to_wake() {
        for sender in [Mode::XApic, Mode::X2Apic] {
            let resolved = Resolved::of(Command::from_halves(MYSELF, 0), sender);
            assert_eq!(resolved, Resolved::Sender);
            for id in [0, 5, 0x105] {
                assert!(!resolved.names(ApicId::new(id)));
            }
        }
    }

    #[test]
    fn only_an_owned_target_out_of_its_guest_other_than_the_sender_is_woken() {
        assert!(owed(false, true, false));
        for (sender, owned, running) in [
            (true, true, false),
            (true, false, false),
            (false, false, false),
            (false, true, true),
            (true, true, true),
        ] {
            assert!(
                !owed(sender, owned, running),
                "sender {sender}, owned {owned}, running {running}"
            );
        }
    }
}
