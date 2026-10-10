<<<OLD
//! - the extension's instructions the guest left to its guest are carried out
//!   against the guest's guest, never against the machine;
===
//! - the extension's instructions the guest left to its guest are carried out
//!   against the guest's guest, never against the machine;
//! - `CR8`, where the guest does not virtualize interrupt masking for its
//!   guest, is the guest's own task priority, as a machine of its own would
//!   make it;
//! - the virtual-interrupt exit this hypervisor armed as a window of its own
//!   is answered by closing the window: the next entry finds out what the
//!   guest's guest can now be given;
>>>
<<<OLD
use inject::Pending;
use partition::Partition;
use svm::{
    ExitCode,
    permissions::{MsrAccess, msrpm_position},
};
use vcpu::{AuxiliarySlot, Vcpu};
use x86_64::registers::{model_specific::EferFlags, rflags::RFlags};

use crate::{Nested, NestedError, permissions::intercepts, route::Routed, svm_insn::read};
===
use descriptors::Vector;
use inject::Pending;
use partition::Partition;
use svm::{
    CleanBits, Event, ExitCode,
    permissions::{MsrAccess, msrpm_position},
};
use vcpu::{AuxiliarySlot, Vcpu};
use x86_64::registers::{model_specific::EferFlags, rflags::RFlags};

use crate::{
    Nested, NestedError,
    events::{Decision, Request},
    permissions::intercepts,
    route::Routed,
    svm_insn::read,
};
>>>
<<<OLD
    /// A nested page fault, answered as the guest's own are: the guest's
    /// guest runs on the guest's memory.
    PageFault,
    /// A shutdown, which shuts the guest's processor down.
    Shutdown,
}
===
    /// A nested page fault, answered as the guest's own are: the guest's
    /// guest runs on the guest's memory.
    PageFault,
    /// A shutdown, which shuts the guest's processor down.
    Shutdown,
    /// A move to or from `CR8`, the guest's own task priority: to it where
    /// `write` says so.
    TaskPriority {
        /// Whether the move writes the register.
        write: bool,
    },
    /// This hypervisor's window opened: the guest's guest can be interrupted.
    Window,
}
>>>
<<<OLD
        let reflects = |code| self.slots.slot(slot).route().reflects(code);
        let answer = match routed {
===
        let held = self.slots.slot(slot);
        let reflects = |code| held.route().reflects(code);
        let answer = match routed {
>>>
<<<OLD
            Routed::Decide(ExitCode::VMMCALL) if hypercall::claims(vcpu.save().rax) => {
                Answer::Hypercall
            }
            Routed::Decide(code) if reflects(code) => return Ok(Owed::Guest),
===
            Routed::Decide(ExitCode::VMMCALL) if hypercall::claims(vcpu.save().rax) => {
                Answer::Hypercall
            }
            // Before the guest's own intercept, which may be armed beside the
            // window: the window opening says nothing about whether the guest's
            // own request would be taken, and if it would, the processor exits
            // for it again once the request is back in the block.
            Routed::Decide(ExitCode::VINTR) if held.window() => Answer::Window,
            Routed::Decide(code) if reflects(code) => return Ok(Owed::Guest),
            Routed::Decide(CR8_READ) => Answer::TaskPriority { write: false },
            Routed::Decide(CR8_WRITE) => Answer::TaskPriority { write: true },
>>>
<<<OLD
    /// Whether a guest's guest that halted has a reason to run again, or the
    /// guest one to be told of: something the guest is owed itself, which
    /// would end its guest's run; an event of the guest's guest's own to be
    /// delivered; or the interrupt the guest requested for its guest, where
    /// its guest would take it now.
    #[must_use]
    pub fn inner_wakeable(&self, vcpu: &Vcpu, pending: &Pending, slot: AuxiliarySlot) -> bool {
        let held = self.slots.slot(slot);
        let control = vcpu.control();
        let interrupts = control.interrupt_control;
        let requested = interrupts.virtual_irq_pending()
            && held.gif()
            && RFlags::from_bits_retain(vcpu.save().rflags).contains(RFlags::INTERRUPT_FLAG)
            && (interrupts.ignore_virtual_tpr()
                || interrupts.virtual_priority() > interrupts.virtual_tpr());
        self.owed_to_guest(vcpu, pending).is_some()
            || control.event_injection.valid()
            || held.has_interrupted()
            || requested
    }
===
    /// Whether a guest's guest that halted has a reason to run again, or the
    /// guest one to be told of: something the guest is owed itself, which
    /// would end its guest's run; an event of the guest's guest's own to be
    /// delivered; or the interrupt the guest requested for its guest, where
    /// its guest would take it now.
    #[must_use]
    pub fn inner_wakeable(&self, vcpu: &Vcpu, pending: &Pending, slot: AuxiliarySlot) -> bool {
        let held = self.slots.slot(slot);
        let control = vcpu.control();
        let interrupts = control.interrupt_control;
        let request = held
            .request()
            .unwrap_or_else(|| Request::of(interrupts));
        let requested = held.gif()
            && RFlags::from_bits_retain(vcpu.save().rflags).contains(RFlags::INTERRUPT_FLAG)
            && request.admitted(interrupts.virtual_tpr());
        matches!(
            self.decide(vcpu, pending, slot, true),
            Decision::Exit(_)
        ) || control.event_injection.valid()
            || held.has_interrupted()
            || requested
    }
>>>
<<<OLD
/// The low half of a register, which is the whole of a register index.
===
/// Performs a move of the guest's guest to or from `CR8` through the
/// general-purpose register numbered `register` — a write where `write` says
/// so — where the guest does not virtualize interrupt masking for its guest,
/// and so made the guest's own task priority that register.
///
/// A read answers the class of the guest's task priority. A write sets it, and
/// sets the block's virtual task priority beside it, as the processor does for
/// such a guest: that copy is what the interrupt the guest requests for its
/// guest is judged against, and what the guest is told of at the exit.
///
/// # Errors
///
/// The general protection fault a write raises instead, for a value with any
/// bit above the class set, as `Ok(Some(..))`; [`NestedError::Vlapic`] if the
/// guest's controller could not be reached.
pub fn task_priority(
    vcpu: &mut Vcpu,
    write: bool,
    register: u8,
) -> Result<Option<Event>, NestedError> {
    let accelerated = vlapic::avic_accelerated(vcpu);
    if !write {
        let class = vlapic::held_task_priority(accelerated)?.class();
        vcpu.set_gpr(register, u64::from(class));
        return Ok(None);
    }
    let Some(class) = u8::try_from(vcpu.gpr(register))
        .ok()
        .filter(|&class| class <= CLASS)
    else {
        return Ok(Some(Event::exception_with_code(
            Vector::GENERAL_PROTECTION,
            0,
        )));
    };
    vlapic::set_held_task_priority(accelerated, class)?;
    let control = vcpu.control_mut();
    control.interrupt_control = control.interrupt_control.with_virtual_tpr(class);
    vcpu.soil(CleanBits::INTERRUPT);
    Ok(None)
}

/// The low half of a register, which is the whole of a register index.
>>>
<<<OLD
/// The extended feature register's enable bit for the extension.
const SVME: u64 = EferFlags::SECURE_VIRTUAL_MACHINE_ENABLE.bits();
===
/// The extended feature register's enable bit for the extension.
const SVME: u64 = EferFlags::SECURE_VIRTUAL_MACHINE_ENABLE.bits();

/// The exit of a read of the task-priority control register.
const CR8_READ: ExitCode = ExitCode::read_control_register(TASK_PRIORITY);

/// The exit of a write of it.
const CR8_WRITE: ExitCode = ExitCode::write_control_register(TASK_PRIORITY);

/// The task-priority control register's number.
const TASK_PRIORITY: u8 = 8;

/// The largest priority class, which is all the register holds.
const CLASS: u8 = 0xF;
>>>
