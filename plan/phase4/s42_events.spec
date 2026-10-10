<<<OLD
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
===
//! # The guest's own interrupts while its guest runs
//!
//! On a machine of the guest's own, an interrupt for the guest arriving while
//! its guest runs ends the guest's `VMRUN` with an interrupt exit where the
//! guest intercepts interrupts, and is delivered into its guest where it does
//! not. So before every entry of the guest's guest the guest's own controller
//! is asked whether it has anything for the guest. Where the guest intercepts
//! it, the guest's guest is not entered: the guest is told of the exit
//! instead, and takes the interrupt through its own entry once its global
//! interrupt flag allows — the interrupt is not consumed by the exit, it stays
//! requested. Where it does not, the interrupt is injected into the guest's
//! guest, and goes into service in the guest's controller as any delivery
//! puts it there.
//!
//! An injection waits for what holds any injection off: an event of the
//! guest's guest's own going in first, an interrupt shadow, which an injected
//! event would ignore, and the guest's guest's global interrupt flag. While it
//! waits, this hypervisor's window is armed, which opens once the guest's
//! guest can be interrupted. Where the guest masks its own interrupts and its
//! guest's interrupt flag is clear, nothing opens until it is set, and the
//! interrupt goes in at the first exit after that, or the window.
//!
>>>
<<<OLD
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
===
use bitflags::bitflags;
use descriptors::Vector;
use inject::{Combined, Pending};
use log::warn;
use partition::{Addressing, Partition};
use svm::{
    CleanBits, Event, ExitCode,
    control::InterruptControl,
    intercept::{ErapControl, Intercepts1},
};
use vcpu::{AuxiliarySlot, Vcpu};
use vlapic::VlapicError;
use x86_64::registers::rflags::RFlags;
>>>
<<<OLD
/// A request for an interrupt in a guest's guest: the fields of its block's
===
bitflags! {
    /// Which of the guest's own events its block asks to be told of as an
    /// exit of its guest, rather than having them delivered into that guest.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Intercepted: u8 {
        /// Maskable interrupts.
        const INTR = 1 << 0;
    }
}

impl Intercepted {
    /// What a block intercepting `intercepts` asks to be told of.
    #[must_use]
    pub fn of(intercepts: Intercepts1) -> Self {
        let mut intercepted = Self::empty();
        intercepted.set(Self::INTR, intercepts.contains(Intercepts1::INTR));
        intercepted
    }
}

/// A request for an interrupt in a guest's guest: the fields of its block's
>>>
<<<OLD
/// What an entry of the guest's guest does about the guest's own events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Ends the guest's run with this exit of its guest's instead.
    Exit(ExitCode),
    /// Arms this hypervisor's window: the guest is owed an interrupt its guest
    /// cannot be interrupted for yet.
    Window,
===
/// What an entry of the guest's guest does about the guest's own events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Ends the guest's run with this exit of its guest's instead.
    Exit(ExitCode),
    /// Injects an event of the guest's into its guest.
    Inject(Kind),
    /// Arms this hypervisor's window: the guest is owed an interrupt its guest
    /// cannot be interrupted for yet, or cannot be given one yet.
    Window,
>>>
<<<OLD
    /// Nothing: the guest is owed nothing its guest's run has to answer for.
    Nothing,
}
===
    /// Nothing: the guest is owed nothing its guest's run has to answer for.
    Nothing,
}

/// Which event of the guest's goes into its guest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Its highest deliverable maskable interrupt.
    Interrupt,
}
>>>
<<<OLD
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
===
    /// Prepares the entry of the guest's guest in `slot`: puts its
    /// interrupted event back, and then tells the guest of what it is owed
    /// itself instead, where it is owed something its guest would exit for —
    /// or injects it into its guest, where the guest leaves it to that guest —
    /// with this hypervisor's window armed where the guest is owed an
    /// interrupt its guest cannot take yet, and closed where it is not.
    ///
    /// # Errors
    ///
    /// As [`Nested::reflect`], and [`NestedError::Vlapic`] if the guest's
    /// controller could not be reached for the interrupt it injects.
    pub fn enter_inner(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        pending: &Pending,
        slot: AuxiliarySlot,
    ) -> Result<Entered, NestedError> {
        self.reinject(vcpu, slot);
        let decision = self.decide(vcpu, pending, slot, false);
        match decision {
            Decision::Exit(code) => {
                let interrupted = self.undelivered(vcpu, slot);
                let exit = ExitInfo::synthesized(code, 0, 0, interrupted);
                self.synthesize(vcpu, partition, slot, exit)?;
                return Ok(Entered::Guest);
            }
            Decision::Inject(Kind::Interrupt) => {
                self.close_window(vcpu, slot);
                inject_interrupt(vcpu)?;
            }
            Decision::Window => self.arm_window(vcpu, slot),
            Decision::Nothing => self.close_window(vcpu, slot),
        }
        self.audit(vcpu, decision);
        Ok(Entered::Inner)
    }

    /// Counts an entry of the guest's guest that was decided to arm this
    /// hypervisor's window and goes in without it: an interrupt the guest is
    /// owed and nothing arranged to deliver it, which would be lost until
    /// something unrelated made the guest's guest exit. It cannot happen,
    /// which is why the count is worth keeping.
    fn audit(&mut self, vcpu: &Vcpu, decision: Decision) {
        let control = vcpu.control();
        let armed = control.interrupt_control.virtual_irq_pending()
            && control.intercept_1.contains(Intercepts1::VINTR);
        if decision == Decision::Window && !armed && self.census.unarmed() {
            warn!(
                "nested: the guest's guest was entered with an interrupt of the guest's owed and \
                 no window armed to say so; counting any others"
            );
        }
    }
>>>
<<<OLD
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
===
    /// What an entry of the guest's guest in `slot` does about what the guest
    /// is owed itself: a non-maskable interrupt first, as the processor takes
    /// one first, and then a maskable one as the slot's gate admits it — an
    /// exit where the guest intercepts it, an injection where it does not.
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
        let held = self.slots.slot(slot);
        let gate = held.gate();
        if gate == Gate::Closed || !interrupt_owed(vcpu) {
            return Decision::Nothing;
        }
        let open = gate == Gate::Static || interruptible(vcpu, halted);
        if held.intercepted().contains(Intercepted::INTR) {
            return if open {
                Decision::Exit(ExitCode::INTR)
            } else {
                Decision::Window
            };
        }
        if open && self.injectable(vcpu, slot, halted) {
            Decision::Inject(Kind::Interrupt)
        } else {
            Decision::Window
        }
    }

    /// Whether this hypervisor may inject an event into the guest's guest in
    /// `slot` now: none of that guest's own goes in first, it has its global
    /// interrupt flag set, and — unless it `halted` — it is not in an interrupt
    /// shadow, which an injected event would ignore.
    fn injectable(&self, vcpu: &Vcpu, slot: AuxiliarySlot, halted: bool) -> bool {
        let held = self.slots.slot(slot);
        let control = vcpu.control();
        !control.event_injection.valid()
            && !held.has_interrupted()
            && held.gif()
            && (halted || !control.interrupt_state.interrupt_shadow())
    }
>>>
<<<OLD
/// Whether the guest's guest running on `vcpu` could be interrupted: its
===
/// Injects the guest's highest deliverable interrupt into its guest, putting
/// it in service in the guest's controller as a delivery into the guest would:
/// out of the backing page where the hardware drives the guest's controller,
/// with what the model holds handed over to it first, and out of the model
/// otherwise — or where an arrival nothing hands over is left in it.
///
/// Nothing goes in where the controller no longer has one to give.
fn inject_interrupt(vcpu: &mut Vcpu) -> Result<(), VlapicError> {
    let taken = if vlapic::avic_accelerated(vcpu) {
        vlapic::avic_hand_over()?;
        vlapic::avic_take()?
    } else {
        None
    };
    let vector = match taken {
        Some(vector) => vector,
        None => {
            let Some(vector) = vlapic::nominate()?.deliverable else {
                return Ok(());
            };
            vlapic::committed(vector)?;
            vector
        }
    };
    vcpu.control_mut().event_injection = Event::interrupt(vector);
    Ok(())
}

/// Whether the guest's guest running on `vcpu` could be interrupted: its
>>>
<<<OLD
    use super::{Gate, Request, WINDOW};
===
    use svm::intercept::Intercepts1;

    use super::{Gate, Intercepted, Request, WINDOW};
>>>
<<<OLD
    #[test]
    fn a_request_comes_back_as_it_was_taken() {
===
    #[test]
    fn what_is_intercepted_is_what_the_block_intercepts() {
        assert_eq!(
            Intercepted::of(Intercepts1::INTR | Intercepts1::HLT),
            Intercepted::INTR
        );
        assert_eq!(Intercepted::of(Intercepts1::HLT), Intercepted::empty());
    }

    #[test]
    fn a_request_comes_back_as_it_was_taken() {
>>>
