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

