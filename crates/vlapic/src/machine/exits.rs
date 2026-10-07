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

/// Records the task priority the guest was running at, out of the authority
/// that owned the register while it ran.
///
/// `accelerated` says the hardware was driving this processor's controller, in
/// which case the register is the backing page's: the guest writes it there
/// with no exit at all, and the whole byte it wrote is in the page. Otherwise
/// the processor keeps the guest's writes to its task-priority control register
/// in the control block and writes them back on every exit, so this is called
/// on every exit and not only after such a write — and `class` is the four bits
/// that block carries, which is the whole of what that control register holds.
///
/// One authority per exit and never both, which is what [`TaskPriority`] is:
/// the model is consulted before the next entry, so a value written from one
/// authority and overwritten from the other is right only until whichever of
/// the two runs last.
///
/// A failure is deliberately not reported. This runs on every exit before
/// anything has been decided: a processor with no controller has nothing that
/// could want the value, and a page that cannot be reached would say so several
/// thousand times a second — the access that meets the same failure in the
/// face's own path is what demotes the controller, once, and says so there.
pub fn observe_task_priority(accelerated: bool, class: u8) {
    let Ok(vlapic) = current() else {
        return;
    };
    match TaskPriority::owner(accelerated) {
        TaskPriority::Backing => {
            let _ = activation::sync_task_priority(vlapic);
        }
        TaskPriority::Block => vlapic.observe_task_priority(class),
    }
}

/// The task priority this processor's guest has set.
///
/// The value the exit loop pushes into the control block's virtual task
/// priority, so that a guest which wrote the emulated register through the
/// page or a model-specific register finds its `CR8` answering the same
/// number — the two are one register on real hardware and must stay one. Only
/// the class of it goes in the control block, and [`Priority::class`] is where
/// that narrowing is written.
///
/// Not pushed there at all while the hardware drives the controller: the
/// guest's writes reach the backing page with no exit, the block's copy is not
/// what the processor judges anything against then, and the model is given the
/// page's byte at each exit rather than the other way about — see
/// [`observe_task_priority`].
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn task_priority() -> Result<Priority, VlapicError> {
    current().map(Vlapic::task_priority)
}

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
    vlapic.heard();
    vlapic.observe_task_priority(class);
    match TaskPriority::owner(accelerated) {
        TaskPriority::Backing => {
            activation::backing_write_task_priority(Priority::of_class(class).get().into())
        }
        TaskPriority::Block => Ok(()),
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
