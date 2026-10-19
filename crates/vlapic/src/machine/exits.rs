//! What each processor's own exit loop asks of its controller.
//!
//! Every one of these is about the processor calling it, and every one of them
//! is a question the exit path has to ask afresh each time: what the guest is
//! owed, what it was actually given, what priority it is running at, and
//! whether it is watching its controller at all. Nothing here decides anything
//! — the decisions are the controller's, in [`crate::registers`] — so what is
//! left is finding this processor's controller and reporting what it says.

use descriptors::Vector;
use log::trace;

use crate::{
    VlapicError,
    avic::activation::{self, TaskPriority},
    face::table::Register,
    machine::current,
    priority::Priority,
    registers::{Nomination, Vlapic},
};

/// What this processor's controller has for its guest, left where it is.
///
/// Both answers at once, out of one look at the register file, because the
/// caller needs both and they are two comparisons against the same state: the
/// highest interrupt the guest should take now, and the highest one only the
/// guest's own task priority may be holding back. Asking twice would let a
/// vector be admitted by one question and refused by the other on state that
/// moved in between, and would scan both bitmaps twice on a path every exit
/// takes.
///
/// Nothing is consumed. Whether the guest can actually be given the first of
/// them is not the controller's to know — the processor may already have an
/// event part-way through delivery, or a non-maskable interrupt that goes
/// first, or an interrupt window that is shut — so the caller decides, and
/// reports back through [`committed`]. A controller that moved a vector out of
/// the request register for an injection that then did not happen would have
/// thrown the interrupt away, and for a level-triggered one would have stranded
/// the real acknowledgement owed for it as well.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn nominate() -> Result<Nomination, VlapicError> {
    current().map(Vlapic::nominate)
}

/// How many times something has happened that may have given this processor's
/// controller an interrupt its guest would take where it had none: a request
/// accepted from anywhere, a request the hardware put in its backing page, or
/// one of its registers written on its guest's behalf.
///
/// What lets this processor skip a [`nominate`] it already made: one that found
/// nothing deliverable while this read some value finds nothing again while
/// this still reads it — so long as the guest has not run in between, because
/// a running guest moves its own task priority and retires its own interrupts
/// without this hearing of it, and a running guest under the acceleration is
/// handed requests by the hardware directly.
///
/// The load half of the same handshake [`nominate`]'s scan takes part in: read
/// after [`set_away`] has said this processor stopped looking, a request this
/// misses is one whose sender sees it away and interrupts it.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn news() -> Result<u32, VlapicError> {
    current().map(Vlapic::news)
}

/// Records that the guest really has been given `vector`, moving it from
/// requested to in service.
///
/// The other half of [`nominate`], and the only thing that consumes a request.
/// Called once an injection is known to have happened.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn committed(vector: Vector) -> Result<(), VlapicError> {
    current().map(|vlapic| {
        if !vlapic.committed(vector) {
            // A consistency check rather than a race this can lose. Only the
            // processor a controller belongs to clears a request bit, and the
            // only thing that clears one wholesale is a reset that processor
            // performs at an exit boundary — never between a nomination and the
            // commitment, both of which happen on the way into the guest with
            // interrupts and the global interrupt flag both off. So the request
            // being gone would mean that invariant has been broken, and the
            // interrupt is not put in service because there is no guest left
            // that was owed it.
            trace!(
                "vlapic: {} was given {vector}, which its controller no longer had requested",
                vlapic.index()
            );
        }
    })
}

/// Whether this processor's guest is owed a non-maskable interrupt, taking it
/// if so.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn take_nmi() -> Result<bool, VlapicError> {
    current().map(Vlapic::take_nmi)
}

/// How many messages have arrived for this processor that ask for it back:
/// fixed interrupts other processors of the guest sent it, non-maskable
/// interrupts, INITs and start-up messages it took. Wraps.
///
/// What the host compares before and after running something of its own in
/// the guest's place, to hand the processor back early for exactly these:
/// another processor of the guest is often waiting on the answer to one, where
/// a device's or the timer's interrupt is simply taken when the guest next
/// runs. Read after the count of a message is visible to it, which the sender
/// makes it before the doorbell that interrupts this processor.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn summons() -> Result<u32, VlapicError> {
    current().map(Vlapic::summons)
}

/// Records that this processor's guest is owed a non-maskable interrupt.
///
/// Called from the host's own handler for one that arrived while the host was
/// running — in the window between a world switch restoring host state and the
/// next entry — which the host takes and the guest is still owed.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn raise_nmi() -> Result<(), VlapicError> {
    current().map(Vlapic::raise_nmi)
}

/// Raises the performance counters' interrupt in this processor's guest, for
/// an overflow this hypervisor counted on its behalf rather than one the
/// counters made themselves.
///
/// # Errors
///
/// As [`crate::read_msr`], or [`VlapicError::Apic`] if the real controller
/// could not be programmed or sent to.
pub fn performance_overflowed() -> Result<(), VlapicError> {
    Ok(crate::hardware::sources::overflowed(current()?)?)
}

/// Imports the complete task-priority byte where hardware owned it.
///
/// `accelerated` is the actual state of the primary control block for the run
/// that just ended. Otherwise the model already owns the byte: every CR8 write
/// was intercepted, and the control block's four-bit copy cannot replace it.
///
/// A failure is deliberately not reported. This runs on every exit before
/// anything has been decided: a processor with no controller has nothing that
/// could want the value, and a page that cannot be reached would say so several
/// thousand times a second — the access that meets the same failure in the
/// face's own path is what demotes the controller, once, and says so there.
pub fn observe_task_priority(accelerated: bool) {
    let Ok(vlapic) = current() else {
        return;
    };
    if TaskPriority::owner(accelerated) == TaskPriority::Backing {
        let _ = activation::sync_task_priority(vlapic);
    }
}

/// The task priority this processor's guest is running at, out of whichever
/// authority holds it between its runs: the backing page where `accelerated`
/// says the hardware drives the controller — the guest writes it there without
/// exiting — and the model otherwise, which every intercepted write updates.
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
        TaskPriority::Model => Ok(vlapic.task_priority()),
    }
}

/// Sets this processor's guest's task priority to the priority class `class`,
/// in whichever authority holds it between its runs, as [`held_task_priority`]
/// reads it.
///
/// An explicit CR8 write clears the subclass even when the class is unchanged.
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
    vlapic.heard();
    let priority = Priority::of_class(class);
    vlapic.set_task_priority(u32::from(priority.get()));
    // Keep an inactive backing byte current too: another access in the same
    // exit may carry it back while a desired transition is still pending.
    // Only the active authority makes a failed backing write fatal here.
    let mirrored = activation::backing_write_task_priority(u32::from(priority.get()));
    match TaskPriority::owner(accelerated) {
        TaskPriority::Backing => mirrored,
        TaskPriority::Model => Ok(()),
    }
}

/// Records whether this processor has stopped looking at its controller.
///
/// The second half of the protocol that stops an interrupt being lost to a
/// processor that was entering the guest as it arrived. A caller must store
/// `true` and then consult [`nominate`] once more before it actually enters,
/// abandoning the entry if something appeared in between — and store `false` on
/// the way out, because a processor answering an exit will consult its
/// controller again on its own and needs nothing to remind it.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn set_away(away: bool) -> Result<(), VlapicError> {
    current().map(|vlapic| vlapic.set_away(away))
}
