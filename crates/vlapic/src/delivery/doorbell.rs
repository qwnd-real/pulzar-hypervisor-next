//! How a processor that has stopped looking at its controller is made to look
//! again.
//!
//! Accepting an interrupt into another processor's controller is a bit set in
//! an atomic, and it costs nothing. What costs something is that the target may
//! have stopped looking — inside the guest, or halted waiting to be started —
//! and will not look again until something makes it. So a real interrupt is
//! sent to force one.
//!
//! That pairing is where a lost wakeup would live, and the order on both sides
//! is what stops one:
//!
//! - Here: set the request bit, *then* read whether the target is away.
//! - There: store that it is away, *then* re-read what has been left for it.
//!
//! # Why that is enough, in the model rather than on this processor
//!
//! All four of those accesses are sequentially consistent, and that is what the
//! argument needs. The memory model gives sequentially consistent operations —
//! and only those — a single total order `S` that agrees with happens-before
//! and with each object's modification order. Suppose this side's load of the
//! flag reads "not away": then it reads a value not later than the target's
//! store in the flag's modification order, so it precedes nothing that would
//! let it be placed after that store, and the store is after it in `S`. Program
//! order puts the request-bit store before the flag load on this side and the
//! flag store before the request-bit scan on the target's, and `S` respects
//! both. Composing them puts the request-bit store before the target's scan in
//! `S` — and two sequentially consistent accesses to the same word must agree
//! with that word's modification order, so the scan sees the bit. If instead
//! this side reads "away", it sends the doorbell. There is no interleaving in
//! which both miss.
//!
//! A release read-modify-write and an acquire load do not give that, which is
//! what the halves of this used to be. A release RMW's load half is relaxed and
//! neither operation orders a store against a later load, so nothing in the
//! model forbids both sides being early. On x86 nothing can be: `lock or`
//! drains the store buffer and a sequentially consistent store compiles to
//! `xchg`, so both sides are already full barriers and both spellings emit the
//! same instructions. The processor was doing the work the model had not been
//! asked for — and would have gone on doing it right up until somebody relaxed
//! an ordering the comment had licensed.
//!
//! And a doorbell that arrives while the target is between `CLGI` and `VMRUN`
//! is not lost either: the interrupt is held by the cleared global interrupt
//! flag, and the maskable-interrupt intercept turns it into an immediate exit
//! on entry.
//!
//! # A target the hardware drives is rung instead
//!
//! Where the hardware drives the target's controller and the target is inside
//! its guest, the request is in the register page the hardware delivers out of,
//! and the hardware's own doorbell makes it look without an exit — see
//! [`notify`]. Whether the target is inside its guest is the same kind of
//! handshake as the one above, on the running bit of its table entry instead of
//! its away flag, and with the same orderings: the request bit is set first,
//! sequentially consistent, and the bit read after it.

use core::num::NonZeroU64;

use apic::ApicError;
use cpu::CpuIndex;
use ipi::IpiError;
use log::{trace, warn};
use spin::Once;

use crate::{VlapicError, machine::diagnostics::Report, registers::Vlapic};

/// Acquires the interrupt this hypervisor rings a processor with.
///
/// Separate from [`publish`] because the two happen at different points of
/// installation: acquiring a vector can fail and is done before anything is
/// published, and publishing cannot fail and is done once everything that can
/// has succeeded.
///
/// # Errors
///
/// Whatever acquiring an interprocessor interrupt reported.
pub(crate) fn acquire() -> Result<ipi::Ipi, ipi::IpiError> {
    ipi::register(rung, merge)
}

/// Publishes the doorbell, after which a processor inside the guest can be made
/// to leave it.
pub(crate) fn publish(doorbell: ipi::Ipi) {
    DOORBELL.call_once(|| doorbell);
}

/// Makes a target look at the request just set in its register page, by
/// whichever means reaches it.
///
/// A target inside its guest with the hardware driving its controller is rung
/// with the hardware's doorbell, and delivers without leaving the guest. Any
/// other is [`nudge`]d. The sender needs neither for itself.
pub(crate) fn notify(from: &Vlapic, target: &Vlapic) {
    if target.index() == from.index() {
        #[cfg(not(feature = "no-crash"))]
        record_wake(
            from,
            target,
            crate::trace::Wake::SameProcessor,
            0,
            Some((crate::trace::Outcome::Skipped, true, None)),
        );
        return;
    }
    #[cfg(not(feature = "no-crash"))]
    record_wake(from, target, crate::trace::Wake::Avic, 1, None);
    let rung = crate::acceleration::ring(target);
    #[cfg(not(feature = "no-crash"))]
    record_wake(
        from,
        target,
        crate::trace::Wake::Avic,
        1,
        Some((
            if rung {
                crate::trace::Outcome::Success
            } else {
                crate::trace::Outcome::Skipped
            },
            rung,
            None,
        )),
    );
    if rung {
        from.diagnostics().rung();
        return;
    }
    nudge(from, target);
}

/// Makes a target that has stopped looking at its controller look at it again.
///
/// Two states need this and they need it for the same reason: a processor
/// inside the guest, and one halted waiting to be started. Neither will notice
/// a bit that has just been set until something interrupts it.
///
/// The sender never needs one of these for itself: it is already outside the
/// guest — it is executing this — and it consults its own controller before it
/// goes back in.
///
/// A doorbell that could not be sent is retried for the one failure a retry can
/// cure, and given up on at once for the rest: a controller whose command
/// register has not drained yet will drain, while a processor that never
/// attached or an identifier the host's current face cannot name will still be
/// that on the third attempt. Retrying those cost three real attempts and left
/// the target's mailbox owing three answers for work never done.
///
/// Giving up is not losing the interrupt. The request bit is set and stays set
/// — the target acts on it at its next exit — and what has been lost is only
/// the prompt that would have made that exit happen sooner. Nothing is recorded
/// in the sender's error status for it, because nothing the architecture
/// reports happened: the message *was* accepted, by a controller that has it.
/// What failed is this hypervisor's own way of making a processor look, so it
/// is said in the log, where the host's failures belong.
pub(super) fn nudge(from: &Vlapic, target: &Vlapic) {
    if target.index() == from.index() || !target.away() {
        #[cfg(not(feature = "no-crash"))]
        record_wake(
            from,
            target,
            if target.index() == from.index() {
                crate::trace::Wake::SameProcessor
            } else {
                crate::trace::Wake::AlreadyPresent
            },
            0,
            Some((crate::trace::Outcome::Skipped, true, None)),
        );
        return;
    }
    interrupt(from, target);
    // Counted against the sender, in the sender's own controller: how many of
    // these a processor sends is what the census tells apart from the hardware's
    // own wakes and from the doorbells it rings.
    from.diagnostics().nudged();
}

/// Rings this processor's own doorbell, from any context — the handler of a
/// non-maskable interrupt included.
///
/// For a handler that has just left this processor something to look at and
/// may have interrupted a halt's last look, which found nothing, before the
/// halt began. Interrupts are masked across that stretch and a non-maskable
/// interrupt is not, so the look cannot be repeated; a ring left pending is
/// held by the mask and breaks the halt the instant it begins.
///
/// # Errors
///
/// [`VlapicError::NotInstalled`] before the doorbell was published, or
/// whatever sending it reported.
pub(crate) fn rouse() -> Result<(), VlapicError> {
    #[cfg(not(feature = "no-crash"))]
    let controller = crate::machine::current().ok();
    #[cfg(not(feature = "no-crash"))]
    if let Some(controller) = controller {
        record_wake(
            controller,
            controller,
            crate::trace::Wake::SelfDoorbell,
            1,
            None,
        );
    }
    let result = DOORBELL
        .get()
        .ok_or(VlapicError::NotInstalled)
        .and_then(|doorbell| doorbell.send_self(RING).map_err(VlapicError::from));
    #[cfg(not(feature = "no-crash"))]
    if let Some(controller) = controller {
        record_wake(
            controller,
            controller,
            crate::trace::Wake::SelfDoorbell,
            1,
            Some((
                if result.is_ok() {
                    crate::trace::Outcome::Success
                } else {
                    crate::trace::Outcome::Failed
                },
                true,
                result.err(),
            )),
        );
    }
    result
}

/// Sends the doorbell interrupt to `target`, retrying the one failure a retry
/// can cure.
///
/// The shared half of [`nudge`] and of the acceleration's kick paths, which
/// differ only in why they send: a nudge is for a target whose away flag the
/// sender consulted, a kick for one something else has already said is not
/// looking.
pub(crate) fn interrupt(from: &Vlapic, target: &Vlapic) {
    for attempt in 0..DOORBELL_ATTEMPTS {
        #[cfg(not(feature = "no-crash"))]
        record_wake(from, target, crate::trace::Wake::Host, attempt + 1, None);
        let error = match doorbell(target.index()) {
            Ok(()) => {
                #[cfg(not(feature = "no-crash"))]
                record_wake(
                    from,
                    target,
                    crate::trace::Wake::Host,
                    attempt + 1,
                    Some((crate::trace::Outcome::Success, true, None)),
                );
                return;
            }
            Err(error) => error,
        };
        #[cfg(not(feature = "no-crash"))]
        record_wake(
            from,
            target,
            crate::trace::Wake::Host,
            attempt + 1,
            Some((
                if worth_retrying(error) {
                    crate::trace::Outcome::Retryable
                } else {
                    crate::trace::Outcome::Failed
                },
                attempt + 1 == DOORBELL_ATTEMPTS || !worth_retrying(error),
                Some(error),
            )),
        );
        if attempt + 1 == DOORBELL_ATTEMPTS || !worth_retrying(error) {
            // Once per target. The failures a retry cannot cure are facts about
            // the machine, so they are the same fact on every message — and a
            // guest can send messages as fast as it can write a register.
            if target.diagnostics().say(Report::Undelivered) {
                warn!(
                    "vlapic: {} left {} un-interrupted; it will not act until it exits for another \
                     reason: {error}",
                    from.index(),
                    target.index()
                );
            }
            return;
        }
        trace!(
            "vlapic: {} could not interrupt {}, trying again: {error}",
            from.index(),
            target.index()
        );
    }
}

/// Records a wake attempt or its result; the physical table is only sampled.
#[cfg(not(feature = "no-crash"))]
fn record_wake(
    from: &Vlapic,
    target: &Vlapic,
    mechanism: crate::trace::Wake,
    attempt: u32,
    result: Option<(crate::trace::Outcome, bool, Option<VlapicError>)>,
) {
    use crate::trace::{Event, Kind, Outcome, Sticky, WakeError};

    let physical = avic::machine()
        .and_then(|machine| {
            usize::try_from(target.apic_id().get())
                .ok()
                .and_then(|index| machine.physical_entry(index))
        })
        .map(svm::avic::PhysicalApicEntry::into_bits);
    let mut event = if let Some((outcome, terminal, error)) = result {
        Event::new(
            Kind::WakeResult,
            [
                Some(mechanism as u64),
                Some(u64::from(attempt)),
                Some(outcome as u64),
                Some(u64::from(terminal)),
                Some(u64::from(target.away())),
                physical,
                Some(error.map_or(WakeError::None, WakeError::of) as u64),
                None,
            ],
        )
    } else {
        Event::new(
            Kind::WakeAttempt,
            [
                Some(mechanism as u64),
                Some(u64::from(attempt)),
                Some(u64::from(target.away())),
                physical,
                Some(u64::from(target.apic_id().get())),
                None,
                None,
                None,
            ],
        )
    }
    .between(from.index(), target.index());
    if result.is_some_and(|(outcome, terminal, _)| {
        terminal && matches!(outcome, Outcome::Failed | Outcome::Retryable)
    }) {
        event = event.retain(Sticky::WakeFailure);
    }
    target.record(event);
}

/// Whether another attempt at a doorbell could answer differently.
///
/// One failure can: a command that has not left the sending controller yet is a
/// controller that is busy, and it will not be busy for long. Everything else
/// is a fact about the machine — a processor that never attached, a doorbell
/// that was never published, an identifier the face in use cannot name — and is
/// the same fact on every attempt.
const fn worth_retrying(error: VlapicError) -> bool {
    matches!(
        error,
        VlapicError::Ipi(IpiError::Apic(ApicError::CommandStuck))
    )
}

/// How many times a doorbell that keeps failing in a way a retry could cure is
/// tried before the target is left to notice on its own.
const DOORBELL_ATTEMPTS: u32 = 3;

fn doorbell(target: CpuIndex) -> Result<(), VlapicError> {
    let doorbell = DOORBELL.get().ok_or(VlapicError::NotInstalled)?;
    doorbell.send(target, RING)?;
    Ok(())
}

/// How a processor inside the guest is made to leave it.
static DOORBELL: Once<ipi::Ipi> = Once::new();

/// What a doorbell carries, which is nothing.
///
/// The arrival is the whole message: it forces the target out of the guest, and
/// what to do about that is decided by reading the controller, not by reading a
/// payload. A constant is needed only because a send must carry something, and
/// it is the smallest value the type can hold.
const RING: NonZeroU64 = NonZeroU64::MIN;

/// What runs on a processor a doorbell was sent to.
///
/// Ringing it has already forced the guest to leave. The diagnostic records
/// that arrival without attributing a coalesced mailbox to a particular sender.
fn rung(request: ipi::Request) {
    #[cfg(feature = "no-crash")]
    let _ = request;
    #[cfg(not(feature = "no-crash"))]
    if let Ok(target) = crate::machine::current() {
        use crate::trace::{Event, Kind, Sticky};

        target.record(
            Event::new(
                Kind::WakeHandler,
                [
                    Some(u64::from(request.vector().number())),
                    Some(request.payload().map_or(0, NonZeroU64::get)),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                ],
            )
            .retain(Sticky::WakeHandler),
        );
    }
}

/// How two outstanding doorbells become one.
///
/// They carry nothing, so there is nothing to combine, and a processor that
/// left the guest once has left it for both.
fn merge(first: NonZeroU64, _: NonZeroU64) -> NonZeroU64 {
    first
}
