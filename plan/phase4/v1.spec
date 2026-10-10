<<<OLD
use crate::{
    VlapicError,
    avic::activation::{self, TaskPriority},
    machine::current,
    priority::Priority,
    registers::{Nomination, Vlapic},
};
===
use crate::{
    VlapicError,
    avic::activation::{self, TaskPriority},
    face::table::Register,
    machine::current,
    priority::Priority,
    registers::{Nomination, Vlapic},
};
>>>
<<<OLD
/// Records whether this processor has stopped looking at its controller.
===
/// The task priority this processor's guest is running at, out of whichever
/// authority holds it between its runs: the backing page where `accelerated`
/// says the hardware drives the controller — the guest writes it there without
/// exiting — and the model otherwise, which every exit brings up to date out
/// of the control block.
///
/// What a hypervisor answering for the guest's task priority while the guest
/// is not the one running reads: a control-register access of the guest's own
/// guest, which the guest gave its own task priority to.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn held_task_priority(accelerated: bool) -> Result<Priority, VlapicError> {
    let vlapic = current()?;
    match TaskPriority::owner(accelerated) {
        TaskPriority::Backing => {
            let word = activation::backing_read(Register::TASK_PRIORITY)?;
            #[expect(
                clippy::cast_possible_truncation,
                reason = "only the low byte of the task priority register carries meaning"
            )]
            Ok(Priority::new(word as u8))
        }
        TaskPriority::Block => Ok(vlapic.task_priority()),
    }
}

/// Sets this processor's guest's task priority to the priority class `class`,
/// in whichever authority holds it between its runs, as [`held_task_priority`]
/// reads it.
///
/// The model takes the class either way. Where the backing page is the
/// authority the page is what the hardware judges the guest's interrupts
/// against once it runs again, and the model is what every nomination made
/// before then consults — so both have to say the same.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn set_held_task_priority(accelerated: bool, class: u8) -> Result<(), VlapicError> {
    let vlapic = current()?;
    vlapic.observe_task_priority(class);
    match TaskPriority::owner(accelerated) {
        TaskPriority::Backing => activation::backing_write_task_priority(
            Priority::of_class(class).get().into(),
        ),
        TaskPriority::Block => Ok(()),
    }
}

/// Records whether this processor has stopped looking at its controller.
>>>
