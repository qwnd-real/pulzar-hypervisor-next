//! What a guest's guest is owed, and what the guest is owed while its guest
//! runs.
//!
//! Two sets of books, kept apart. The guest's — what its own interrupt
//! controller holds, the non-maskable interrupts it is owed, an event of its
//! own whose delivery was interrupted — are [`inject::Pending`]'s and the
//! controller's, and nothing here adds to them. The guest's guest's are kept
//! per slot: the one event of its whose delivery an exit interrupted that this
//! hypervisor answered, put back at its next entry. Events cross between the
//! two only the way the architecture carries them: an exit the guest is told
//! of reports the guest's guest's interrupted event, and the guest's block
//! injects events into its guest.
//!
//! # The guest's own interrupts while its guest runs
//!
//! On a machine of the guest's own, an interrupt for the guest arriving while
//! its guest runs ends the guest's `VMRUN` with an interrupt exit where the
//! guest intercepts interrupts — and every block this hypervisor runs a guest's
//! guest with is one whose guest intercepts both interrupts and non-maskable
//! interrupts. So before every entry of the guest's guest the guest's own
//! controller is asked whether it has anything for the guest, and if it has,
//! the guest's guest is not entered: the guest is told of the exit instead,
//! and takes the interrupt through its own entry once its global interrupt
//! flag allows. The interrupt is not consumed by the exit; it stays requested.
//!
//! When a maskable interrupt counts is the [`Gate`], decided at the guest's
//! `VMRUN`. Where the guest virtualizes interrupt masking for its guest, the
//! guest's own interrupt flag masks its interrupts, and the flag stays as it
//! was at the `VMRUN` until the guest runs again: an interrupt counts at once,
//! or not at all. Where it does not, its guest's interrupt flag masks them
//! instead, and the guest's guest's task priority is the guest's own — so an
//! interrupt counts only while the guest's guest could be interrupted, and
//! while it cannot, this hypervisor arms the block's virtual interrupt as a
//! window of its own: an exit the moment it can. The guest's own request for
//! an interrupt in its guest, which that field otherwise holds, waits out of
//! the block meanwhile, as it does while its guest's global interrupt flag is
//! clear.

use descriptors::Vector;
use inject::{Combined, Pending};
use partition::{Addressing, Partition};
use svm::{
    CleanBits, Event, ExitCode,
    control::InterruptControl,
    intercept::{ErapControl, Intercepts1},
};
use vcpu::{AuxiliarySlot, Vcpu};
use x86_64::registers::rflags::RFlags;

use crate::{Nested, NestedError, reflect::ExitInfo};

/// An event of the guest's guest whose delivery an exit interrupted, with the
/// address after the instruction that raised it where its delivery needs one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interrupted {
    /// The event.
    pub event: Event,
    /// The address its delivery pushes, for an event an instruction raised.
    pub next_rip: Option<u64>,
}

/// Which level an entry runs, once the guest's own events have been looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entered {
    /// The guest's guest, as the entry was for.
    Inner,
    /// The guest, which was told of an exit of its guest instead and is entered
    /// in its place.
    Guest,
}

/// When a maskable interrupt of the guest's own counts while its guest runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// Not until the guest runs again: its own interrupt flag, which masks its
    /// interrupts, was clear at its `VMRUN`.
    Closed,
    /// At once, whatever its guest's flags say: its own interrupt flag, which
    /// masks its interrupts, was set at its `VMRUN`.
    Static,
    /// Only while its guest could be interrupted — its interrupt flag set and
    /// no interrupt shadow — because the guest lets its guest's flag mask the
    /// guest's own interrupts.
    Dynamic,
}

impl Gate {
    /// The gate of a block that virtualizes interrupt masking for its guest
    /// where `masking` says so, entered by a guest whose own interrupt flag was
    /// set where `interruptible` says so.
    #[must_use]
    pub const fn of(masking: bool, interruptible: bool) -> Self {
        match (masking, interruptible) {
            (false, _) => Self::Dynamic,
            (true, true) => Self::Static,
            (true, false) => Self::Closed,
        }
    }
}

/// A request for an interrupt in a guest's guest: the fields of its block's
/// virtual interrupt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    /// Whether an interrupt is requested at all.
    pub pending: bool,
    /// The priority it is judged at against the task priority.
    pub priority: u8,
    /// Whether the task priority is ignored for it.
    pub ignore_tpr: bool,
    /// Its vector.
    pub vector: u8,
}

impl Request {
    /// The request `interrupts` holds.
    #[must_use]
    pub const fn of(interrupts: InterruptControl) -> Self {
        Self {
            pending: interrupts.virtual_irq_pending(),
            priority: interrupts.virtual_priority(),
            ignore_tpr: interrupts.ignore_virtual_tpr(),
            vector: interrupts.virtual_vector(),
        }
    }

    /// `interrupts` holding this request in place of its own.
    #[must_use]
    pub const fn put(self, interrupts: InterruptControl) -> InterruptControl {
        interrupts
            .with_virtual_irq_pending(self.pending)
            .with_virtual_priority(self.priority)
            .with_ignore_virtual_tpr(self.ignore_tpr)
            .with_virtual_vector(self.vector)
    }

    /// Whether a guest's guest running at task priority `tpr`, its interrupt
    /// flag set, would take the requested interrupt.
    #[must_use]
    pub const fn admitted(self, tpr: u8) -> bool {
        self.pending && (self.ignore_tpr || self.priority > tpr)
    }
}

/// This hypervisor's window: an interrupt the guest's guest takes the moment
/// it can be interrupted at all, whatever its task priority, and which never
/// reaches it because its exit is intercepted.
const WINDOW: Request = Request {
    pending: true,
    priority: 0,
    ignore_tpr: true,
    vector: 0,
};

/// What an entry of the guest's guest does about the guest's own events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Ends the guest's run with this exit of its guest's instead.
    Exit(ExitCode),
    /// Arms this hypervisor's window: the guest is owed an interrupt its guest
    /// cannot be interrupted for yet.
    Window,
    /// Nothing: the guest is owed nothing its guest's run has to answer for.
    Nothing,
}

impl Nested {
    /// Prepares the entry of the guest's guest in `slot`: tells the guest of
    /// what it is owed itself instead, where it is owed something its guest
    /// would exit for, and puts the guest's guest's interrupted event back
    /// otherwise — with this hypervisor's window armed where the guest is owed
    /// an interrupt its guest cannot be interrupted for yet, and closed where
    /// it is not.
    ///
    /// # Errors
    ///
    /// As [`Nested::reflect`].
    pub fn enter_inner(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        pending: &Pending,
        slot: AuxiliarySlot,
    ) -> Result<Entered, NestedError> {
        match self.decide(vcpu, pending, slot, false) {
            Decision::Exit(code) => {
                let interrupted = self.undelivered(vcpu, slot);
                let exit = ExitInfo::synthesized(code, 0, 0, interrupted);
                self.synthesize(vcpu, partition, slot, exit)?;
                return Ok(Entered::Guest);
            }
            Decision::Window => self.arm_window(vcpu, slot),
            Decision::Nothing => self.close_window(vcpu, slot),
        }
        self.reinject(vcpu, slot);
        Ok(Entered::Inner)
    }

    /// Records that the guest's guest goes on running after an exit this
    /// hypervisor answered, which changes no level: the return-address
    /// predictor, emptied for its first entry, is left alone from here on.
    pub fn stay(&self, vcpu: &mut Vcpu) {
        let control = vcpu.control_mut();
        control.erap_control = control.erap_control.difference(ErapControl::CLEAR_RAP);
    }

    /// Takes back the event whose delivery the exit of the guest's guest in
    /// `slot` interrupted, for an exit this hypervisor answers: it goes back in
    /// at that guest's next entry, ahead of anything else.
    ///
    /// # Errors
    ///
    /// [`NestedError::Emulate`] if the instruction that raised the event could
    /// not be decoded for the address after it.
    pub fn harvest(
        &mut self,
        vcpu: &Vcpu,
        partition: &Partition,
        slot: AuxiliarySlot,
    ) -> Result<(), NestedError> {
        let event = vcpu.control().exit_interrupt_info;
        if !event.valid() {
            return Ok(());
        }
        let next_rip = if inject::raised_by_instruction(event) {
            let addressing = Addressing::from_vcpu(vcpu);
            Some(
                partition.with_running_memory(self.tables(slot), addressing, |guest| {
                    emulate::next_rip(vcpu, guest)
                })?,
            )
        } else {
            None
        };
        self.slots
            .slot_mut(slot)
            .interrupt(Interrupted { event, next_rip });
        Ok(())
    }

    /// Puts the guest's guest's interrupted event back into its block, unless
    /// the block already injects one.
    pub fn reinject(&mut self, vcpu: &mut Vcpu, slot: AuxiliarySlot) {
        if vcpu.control().event_injection.valid() {
            return;
        }
        let Some(interrupted) = self.slots.slot_mut(slot).take_interrupted() else {
            return;
        };
        let control = vcpu.control_mut();
        control.event_injection = interrupted.event;
        if let Some(next_rip) = interrupted.next_rip {
            control.next_rip = next_rip;
        }
    }

    /// Raises the exception `event` in the guest's guest in `slot`, with
    /// `address` the fault address of a page fault.
    ///
    /// Where the guest's block intercepts the exception, the guest is told of
    /// it as an exit, as the processor would have told it — with the fault
    /// address in the exit's information rather than in its guest's fault
    /// address register, which an intercepted fault leaves alone. Otherwise
    /// the exception goes into the guest's guest, combined with any event it
    /// was already being delivered as the processor combines them; a
    /// combination the processor could not deliver at all is a shutdown,
    /// which the guest is told of where it intercepts that, and which shuts
    /// the guest's own processor down where it does not, as it would on a
    /// machine of its own.
    ///
    /// # Errors
    ///
    /// As [`Nested::reflect`].
    pub fn raise_inner(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        pending: &mut Pending,
        slot: AuxiliarySlot,
        event: Event,
        address: Option<u64>,
    ) -> Result<(), NestedError> {
        if let Some(code) = self.intercepted(slot, event.vector()) {
            let interrupted = self.undelivered(vcpu, slot);
            let exit =
                ExitInfo::synthesized(code, error_code(event), address.unwrap_or(0), interrupted);
            return self.synthesize(vcpu, partition, slot, exit);
        }
        let interrupted = self.undelivered(vcpu, slot);
        let combined = if interrupted.valid() {
            inject::combine_exceptions(interrupted, event)
        } else {
            Combined::Event(event)
        };
        match combined {
            Combined::Event(combined) if combined.vector() == Vector::DOUBLE_FAULT => {
                // A double fault the combination produced is an exception of
                // its own, which the guest may be intercepting.
                if let Some(code) = self.intercepted(slot, Vector::DOUBLE_FAULT) {
                    let exit = ExitInfo::synthesized(code, 0, 0, interrupted);
                    return self.synthesize(vcpu, partition, slot, exit);
                }
                vcpu.control_mut().event_injection = combined;
            }
            Combined::Event(combined) => {
                if combined == event
                    && let Some(address) = address
                {
                    vcpu.save_mut().cr2 = address;
                    vcpu.soil(CleanBits::FAULT_ADDRESS);
                }
                vcpu.control_mut().event_injection = combined;
            }
            Combined::Shutdown => {
                if self.slots.slot(slot).route().reflects(ExitCode::SHUTDOWN) {
                    let exit = ExitInfo::synthesized(ExitCode::SHUTDOWN, 0, 0, Event::none());
                    return self.synthesize(vcpu, partition, slot, exit);
                }
                pending.shut_down();
            }
        }
        Ok(())
    }

    /// Tells the guest of `exit`, which its guest in `slot` never took.
    pub(crate) fn synthesize(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        slot: AuxiliarySlot,
        exit: ExitInfo,
    ) -> Result<(), NestedError> {
        self.census.synthesized();
        self.reflect(vcpu, partition, slot, exit)
    }

    /// What an entry of the guest's guest in `slot` does about what the guest
    /// is owed itself: a non-maskable interrupt first, as the processor takes
    /// one first, and then a maskable one as the slot's gate admits it.
    ///
    /// `halted` asks it of a guest's guest that halted rather than of one about
    /// to be entered, whose interrupt shadow holds nothing off: the
    /// architecture recognizes an interrupt at a halt whatever the shadow says.
    pub(crate) fn decide(
        &self,
        vcpu: &Vcpu,
        pending: &Pending,
        slot: AuxiliarySlot,
        halted: bool,
    ) -> Decision {
        if pending.nmi_owed(vcpu) {
            return Decision::Exit(ExitCode::NMI);
        }
        let gate = self.slots.slot(slot).gate();
        if gate == Gate::Closed || !interrupt_owed(vcpu) {
            return Decision::Nothing;
        }
        if gate == Gate::Static || interruptible(vcpu, halted) {
            Decision::Exit(ExitCode::INTR)
        } else {
            Decision::Window
        }
    }

    /// Arms this hypervisor's window in the block of the guest's guest in
    /// `slot`: the block's virtual interrupt, with its exit intercepted, which
    /// the processor raises the moment that guest can be interrupted. The
    /// guest's own request goes out of the block meanwhile, and back when the
    /// window is closed.
    fn arm_window(&mut self, vcpu: &mut Vcpu, slot: AuxiliarySlot) {
        let held = self.slots.slot_mut(slot);
        if held.window() {
            return;
        }
        let control = vcpu.control_mut();
        if held.request().is_none() {
            held.set_request(Some(Request::of(control.interrupt_control)));
        }
        held.set_window(true);
        control.interrupt_control = WINDOW.put(control.interrupt_control);
        control.intercept_1 |= Intercepts1::VINTR;
        vcpu.soil(CleanBits::INTERRUPT | CleanBits::INTERCEPTS);
    }

    /// Closes this hypervisor's window in the block of the guest's guest in
    /// `slot`, if it is armed: because the window opened, or because the guest
    /// is no longer owed what it was armed for.
    ///
    /// The exit is left intercepted exactly where the guest intercepts it, and
    /// the guest's request goes back into the block — unless the guest's
    /// guest's global interrupt flag still holds it out, in which case the
    /// block requests nothing.
    pub fn close_window(&mut self, vcpu: &mut Vcpu, slot: AuxiliarySlot) {
        let held = self.slots.slot_mut(slot);
        if !held.window() {
            return;
        }
        held.set_window(false);
        let control = vcpu.control_mut();
        control
            .intercept_1
            .set(Intercepts1::VINTR, held.route().reflects(ExitCode::VINTR));
        control.interrupt_control = match held.request() {
            Some(request) if held.gif() => {
                held.set_request(None);
                request.put(control.interrupt_control)
            }
            _ => control.interrupt_control.with_virtual_irq_pending(false),
        };
        vcpu.soil(CleanBits::INTERRUPT | CleanBits::INTERCEPTS);
    }

    /// The exit the guest's block asks to be told of for an exception on
    /// `vector` in its guest, if it asks to be told of one.
    fn intercepted(&self, slot: AuxiliarySlot, vector: Vector) -> Option<ExitCode> {
        ExitCode::exception(vector).filter(|&code| self.slots.slot(slot).route().reflects(code))
    }

    /// Takes the event the guest's guest was to be delivered next out of its
    /// hands — the one an exit interrupted, or the one its block injects — so
    /// that whatever happens instead can report it or combine with it.
    pub(crate) fn undelivered(&mut self, vcpu: &mut Vcpu, slot: AuxiliarySlot) -> Event {
        if let Some(interrupted) = self.slots.slot_mut(slot).take_interrupted() {
            return interrupted.event;
        }
        let control = vcpu.control_mut();
        let injected = control.event_injection;
        control.event_injection = Event::none();
        injected
    }
}

/// Whether the guest's controller has a maskable interrupt the guest would
/// take now, against its own task priority: in the model, or — where the
/// hardware drives the guest's controller — in the backing page, which is the
/// authority for what the hardware holds and is consulted rather than
/// harvested while the guest's guest runs.
fn interrupt_owed(vcpu: &Vcpu) -> bool {
    vlapic::nominate().is_ok_and(|nomination| nomination.deliverable.is_some())
        || (vlapic::avic_accelerated(vcpu) && vlapic::avic_deliverable().unwrap_or(false))
}

/// Whether the guest's guest running on `vcpu` could be interrupted: its
/// interrupt flag set, and — unless it `halted` — no interrupt shadow.
fn interruptible(vcpu: &Vcpu, halted: bool) -> bool {
    RFlags::from_bits_retain(vcpu.save().rflags).contains(RFlags::INTERRUPT_FLAG)
        && (halted || !vcpu.control().interrupt_state.interrupt_shadow())
}

/// The error code an exception's exit reports in its first information field,
/// or zero for an exception that has none.
fn error_code(event: Event) -> u64 {
    if event.error_code_valid() {
        u64::from(event.error_code())
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    //! The gate against every combination it is made from, and a request
    //! taken out of a block and put back.

    use svm::control::InterruptControl;

    use super::{Gate, Request, WINDOW};

    #[test]
    fn the_gate_follows_who_masks_the_guests_interrupts() {
        assert_eq!(Gate::of(true, true), Gate::Static);
        assert_eq!(Gate::of(true, false), Gate::Closed);
        assert_eq!(Gate::of(false, true), Gate::Dynamic);
        assert_eq!(Gate::of(false, false), Gate::Dynamic);
    }

    #[test]
    fn a_request_comes_back_as_it_was_taken() {
        let block = InterruptControl::new()
            .with_virtual_tpr(3)
            .with_virtual_irq_pending(true)
            .with_virtual_priority(7)
            .with_virtual_vector(0x41)
            .with_intercept_interrupt_masking(true);
        let request = Request::of(block);
        let windowed = WINDOW.put(block);
        assert!(windowed.virtual_irq_pending() && windowed.ignore_virtual_tpr());
        assert_eq!(
            (
                windowed.virtual_tpr(),
                windowed.intercept_interrupt_masking()
            ),
            (3, true),
            "nothing but the request's own fields is taken"
        );
        assert_eq!(request.put(windowed), block);
    }

    #[test]
    fn a_request_is_admitted_above_the_task_priority_or_ignoring_it() {
        let request = Request {
            pending: true,
            priority: 5,
            ignore_tpr: false,
            vector: 0x50,
        };
        assert!(request.admitted(4));
        assert!(!request.admitted(5));
        assert!(
            Request {
                ignore_tpr: true,
                ..request
            }
            .admitted(15)
        );
        assert!(
            !Request {
                pending: false,
                ..request
            }
            .admitted(0)
        );
        assert!(WINDOW.admitted(15));
    }
}
