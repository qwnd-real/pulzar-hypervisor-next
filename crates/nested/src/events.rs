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
//! A maskable interrupt counts only where the guest could be interrupted at
//! all: with interrupt masking virtualized for its guest, a guest whose own
//! interrupt flag was clear at its `VMRUN` takes none until it runs again.

use descriptors::Vector;
use inject::{Combined, Pending};
use partition::{Addressing, Partition};
use svm::{CleanBits, Event, ExitCode, intercept::ErapControl};
use vcpu::{AuxiliarySlot, Vcpu};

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

impl Nested {
    /// Prepares the entry of the guest's guest in `slot`: tells the guest of
    /// what it is owed itself instead, where it is owed something, and puts
    /// the guest's guest's interrupted event back otherwise.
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
        if self.exit_for_guest(vcpu, partition, pending, slot)? {
            return Ok(Entered::Guest);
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

    /// Tells the guest of what it is owed itself before its guest in `slot`
    /// is entered, if it is owed anything — as the exit its guest would have
    /// taken, which ends the guest's `VMRUN` instead of the entry. Answers
    /// whether it did.
    ///
    /// A non-maskable interrupt first, as the processor takes one first.
    ///
    /// # Errors
    ///
    /// As [`Nested::reflect`].
    pub fn exit_for_guest(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        pending: &Pending,
        slot: AuxiliarySlot,
    ) -> Result<bool, NestedError> {
        let Some(code) = self.owed_to_guest(vcpu, pending) else {
            return Ok(false);
        };
        let interrupted = self.undelivered(vcpu, slot);
        let exit = ExitInfo::synthesized(code, 0, 0, interrupted);
        self.synthesize(vcpu, partition, slot, exit)?;
        Ok(true)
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

    /// The exit the guest's guest would take now for something the guest is
    /// owed itself, or `None` if the guest is owed nothing it could take.
    #[must_use]
    pub fn owed_to_guest(&self, vcpu: &Vcpu, pending: &Pending) -> Option<ExitCode> {
        if pending.nmi_owed(vcpu) {
            return Some(ExitCode::NMI);
        }
        let deliverable = || {
            vlapic::nominate().is_ok_and(|nomination| nomination.deliverable.is_some())
                || (vlapic::avic_accelerated(vcpu) && vlapic::avic_deliverable().unwrap_or(false))
        };
        (self.host.interruptible && deliverable()).then_some(ExitCode::INTR)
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

/// The error code an exception's exit reports in its first information field,
/// or zero for an exception that has none.
fn error_code(event: Event) -> u64 {
    if event.error_code_valid() {
        u64::from(event.error_code())
    } else {
        0
    }
}
