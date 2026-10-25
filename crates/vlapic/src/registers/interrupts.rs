//! What the controller has been given, what it has handed over, and what it is
//! still holding.
//!
//! The three banks and the operations that move a vector between them. Which
//! processor may perform which is the division of labour [`crate::registers`]
//! states: any processor may accept an interrupt into a controller, and only
//! the processor the controller belongs to may take one out again.
//!
//! The banks are the register page's, so the hardware is one more party to
//! that division while it drives the controller: it takes requests into
//! service and retires them on the owning processor's behalf, and sets request
//! bits on behalf of every other.

use core::sync::atomic::Ordering;

use avic::Driver;
use descriptors::Vector;
use log::{Level, log_enabled, trace};

use crate::{
    lifecycle::ledger::Controller,
    priority::{self, Priority},
    registers::{Vlapic, bitmap::Vectors, icr::Trigger},
};

impl Vlapic {
    /// One slot of the interrupt-request register, as the guest reads it, or
    /// `None` for a slot the register does not have.
    pub(crate) fn request_slot(&self, slot: usize) -> Option<u32> {
        self.request().slot(slot)
    }

    /// One slot of the in-service register.
    pub(crate) fn in_service_slot(&self, slot: usize) -> Option<u32> {
        self.in_service().slot(slot)
    }

    /// One slot of the trigger-mode register.
    pub(crate) fn trigger_mode_slot(&self, slot: usize) -> Option<u32> {
        self.trigger_mode().slot(slot)
    }

    /// One slot of the requests that came in through the pin that bypasses
    /// this controller.
    ///
    /// Not a register the guest has: see [`Vlapic::accept_external`].
    pub(crate) fn external_slot(&self, slot: usize) -> Option<u32> {
        self.external.slot(slot)
    }

    /// Accepts an interrupt into this controller, from anywhere.
    ///
    /// This is what delivery means, and it is the one operation any processor
    /// may perform on any controller. The trigger mode is recorded before the
    /// request, so that a processor which observes the request bit cannot then
    /// read a trigger mode from before it was set — the difference between the
    /// two decides whether an acknowledgement is owed to real hardware, and
    /// getting it wrong is a line that never fires again.
    ///
    /// Both are published against the reset count, and republished if a reset
    /// moved it. An interrupt that raced a reset is one whose moment is
    /// indistinguishable from just after it, and just after it is when the
    /// guest the reset produced is entitled to see it — so the retry
    /// converges on the new state rather than leaving a half-written event
    /// in the old one.
    ///
    /// Answers what became of it. A vector already requested and not yet
    /// accepted collapses into the one bit, exactly as hardware does, and is
    /// not a second interrupt.
    ///
    /// Nothing is recorded in the error status here, and that is what keeps
    /// this out of the error interrupt's way. An illegal vector is an error
    /// the *receiving* controller reports, and reporting it means possibly
    /// raising that controller's error interrupt — which needs a processor
    /// to raise it on and a doorbell to make that processor look, neither
    /// of which is in reach from inside an acceptance. So this refuses the
    /// vector and says so, and [`crate::delivery::error`] is where the
    /// report is made from a caller that holds both controllers.
    ///
    /// An edge-triggered arrival on a vector real hardware is still owed an
    /// acknowledgement for leaves the trigger-mode bit set. Both fold into the
    /// one request bit, so the interrupt the guest takes stands for the level
    /// one as well, and that one's acknowledgement is what the bit is for: the
    /// hardware delivering out of the page exits for an acknowledgement only
    /// where the bit is set, and the exit is the only thing that pays the debt.
    ///
    /// The debt is asked about again after the bit is cleared, and the bit put
    /// back if one has appeared, because the two are separate words and the
    /// debt is recorded by the owning processor while any other may be
    /// accepting an edge here. Asked only before, an arrival of the level
    /// interrupt landing between the question and the clear — its debt
    /// recorded, its bit set — would have the bit cleared under it for good.
    /// The clear reads the level arrival's set, which was released after its
    /// debt was recorded, so the second question sees the debt; what is left
    /// is the instant between the clear and the set, which only a guest
    /// sharing one vector between an interprocessor interrupt and a
    /// level-triggered device could meet.
    #[must_use]
    pub(crate) fn accept(&self, vector: Vector, trigger: Trigger) -> Accepted {
        #[cfg(not(feature = "no-crash"))]
        let before = self.requests(vector);
        let accepted = self.publish(vector, || {
            match trigger {
                Trigger::Level => {
                    self.trigger_mode().set(vector);
                }
                Trigger::Edge if self.ledger.owes(vector) => {}
                Trigger::Edge => {
                    self.trigger_mode().clear(vector);
                    if self.ledger.owes(vector) {
                        self.trigger_mode().set(vector);
                    }
                }
            }
            self.request().set(vector)
        });
        #[cfg(not(feature = "no-crash"))]
        self.record_acceptance(
            vector,
            Some(trigger),
            accepted,
            before,
            self.requests(vector),
        );
        accepted
    }

    /// Accepts an interrupt that came in through the pin that bypasses this
    /// controller.
    ///
    /// Requested apart from the request bank, because the guest acknowledges a
    /// legacy controller for it and nothing else: the model injects it and
    /// holds nothing in service for it, where the hardware delivering out of
    /// the request bank would hold it in service for good. Refused on the same
    /// terms as any other interrupt.
    #[must_use]
    pub(crate) fn accept_external(&self, vector: Vector) -> Accepted {
        #[cfg(not(feature = "no-crash"))]
        let before = self.external.get(vector);
        let accepted = self.publish(vector, || self.external.set(vector));
        #[cfg(not(feature = "no-crash"))]
        self.record_acceptance(vector, None, accepted, before, self.external.get(vector));
        accepted
    }

    /// Records acceptance without treating a later bank sample as publication
    /// proof.
    #[cfg(not(feature = "no-crash"))]
    fn record_acceptance(
        &self,
        vector: Vector,
        trigger: Option<Trigger>,
        accepted: Accepted,
        before: bool,
        after: bool,
    ) {
        use crate::trace::{Event, Kind, Outcome};

        self.record(Event::new(
            Kind::Acceptance,
            [
                Some(u64::from(vector.number())),
                None,
                trigger.map(|trigger| u64::from(trigger == Trigger::Level)),
                Some(Outcome::accepted(accepted) as u64),
                Some(u64::from(before)),
                Some(u64::from(after)),
                None,
                Some(self.epoch()),
            ],
        ));
    }

    /// Publishes an interrupt into this controller with `set`, which answers
    /// whether its request bit was already set, against the reset count.
    fn publish(&self, vector: Vector, set: impl Fn() -> bool) -> Accepted {
        // The controller never sets a request bit in the illegal range.
        if !priority::legal(vector) {
            return Accepted::Illegal;
        }
        // A controller that is switched off or software-disabled does not accept
        // interrupts. The special messages that reach a disabled controller
        // anyway — INIT, start-up, a non-maskable interrupt — do not come
        // through here.
        if !self.accepting() {
            return Accepted::Refused;
        }
        publish_epochs(
            || self.settled_epoch(),
            set,
            || self.epoch.load(Ordering::SeqCst),
            || self.heard(),
            #[cfg(not(feature = "no-crash"))]
            |attempt, before, after, coalesced| {
                use crate::trace::{Event, Kind, Outcome, Sticky};

                let outcome = match coalesced {
                    None => Outcome::Uncertain,
                    Some(_) if before != after => Outcome::EpochChanged,
                    Some(true) => Outcome::Coalesced,
                    Some(false) => Outcome::Requested,
                };
                let terminal = before.is_none() || before == after || attempt == PUBLISHES;
                let mut event = Event::new(
                    Kind::Publication,
                    [
                        Some(u64::from(vector.number())),
                        Some(u64::from(attempt)),
                        before,
                        after,
                        coalesced.map(u64::from),
                        Some(outcome as u64),
                        Some(u64::from(terminal)),
                        None,
                    ],
                );
                if terminal && matches!(outcome, Outcome::Uncertain | Outcome::EpochChanged) {
                    event = event.retain(Sticky::PublicationUncertain);
                }
                self.record(event);
            },
        )
    }

    /// Counts something that may have given this controller an interrupt its
    /// guest would take where it had none — see [`Vlapic::news`].
    pub(crate) fn heard(&self) {
        self.news.fetch_add(1, Ordering::SeqCst);
    }

    /// How many times something has happened that may have given this
    /// controller an interrupt its guest would take where it had none.
    ///
    /// Sequentially consistent, as the load half of the handshake the count
    /// takes part in.
    pub(crate) fn news(&self) -> u32 {
        self.news.load(Ordering::SeqCst)
    }

    /// What this controller has for its guest, left where it is, given who
    /// delivers it.
    ///
    /// Where the hardware delivers, it takes the request bank into service on
    /// its own, so what is nominated is only what it cannot deliver: a request
    /// that came in through the pin that bypasses the controller.
    ///
    /// Such a request is nominated ahead of the request bank and against
    /// neither priority. The pin hands the processor the legacy controller's
    /// vector directly, so the task priority does not mask it and nothing in
    /// service outranks it — the arbitration those two take part in is the
    /// request bank's, which the pin never reaches.
    ///
    /// Deliberately does not consume anything. Whether the guest can actually
    /// be given an interrupt is not this controller's to know — the
    /// processor may have an event already being delivered, or a
    /// non-maskable interrupt that outranks this, or a closed interrupt
    /// window — and a controller that moved a vector out of the request
    /// register for an injection that then did not happen would have lost
    /// it. So this only nominates, and [`Vlapic::committed`] is what
    /// accounts for one that went in.
    ///
    /// Both answers come out of one [`Look`] at the register file, and that is
    /// not only a saving. They are two comparisons against the same requested
    /// vector, the same in-service bank and the same task priority, so reading
    /// the file twice would let a vector be admitted by one and refused by the
    /// other on state that moved in between — and the caller puts the two in
    /// the control block together.
    pub(crate) fn nominate(&self, driver: Driver) -> Nomination {
        let look = self.look(driver);
        let nomination = look.nomination();
        self.report(&look, nomination);
        nomination
    }

    /// Everything a nomination is decided from, read once.
    ///
    /// One scan of each bitmap and one load of each register. Every scan spans
    /// eight independent words and no single atomic operation covers them, so
    /// this is a snapshot rather than a linearisation point — see
    /// [`crate::registers::bitmap::Bitmap::highest`] for what that does and
    /// does not promise.
    fn look(&self, driver: Driver) -> Look {
        Look {
            accepting: self.accepting(),
            external: self.external.highest(),
            requested: match driver {
                Driver::Hardware => None,
                Driver::Software => self.request().highest(),
            },
            in_service: self.in_service().highest(),
            task: self.task_priority(),
        }
    }

    /// Says why this controller is nominating what it is, the first time it
    /// reaches any given answer.
    ///
    /// A controller that has stopped delivering says so once and then goes
    /// quiet: what makes an interrupt undeliverable is state that has to change
    /// before it becomes deliverable again, and the change is what gets
    /// reported. The three ways a nomination comes to nothing are
    /// indistinguishable to the caller, and they are three different faults — a
    /// controller its guest switched off, a controller with nothing to give,
    /// and a controller holding something back behind a priority that never
    /// falls.
    ///
    /// Nothing here runs unless the level it logs at is enabled, and the
    /// comparison that suppresses a repeat is inside that guard rather than
    /// outside it. It is a read-modify-write on a line every processor
    /// delivering into this controller loads, and this is called on every entry
    /// — so at a level that discards the line it would be a cache line stolen
    /// from every interrupt sender on the machine to produce nothing.
    fn report(&self, look: &Look, nomination: Nomination) {
        if !log_enabled!(Level::Trace) {
            return;
        }
        // Everything the report below names, packed into one word so that
        // "has this changed" is a single comparison rather than a lock. Each of
        // the three vectors gets nine bits, because "nothing" has to be as
        // distinguishable as any vector is and there are two hundred and
        // fifty-six of those.
        let processor = look.processor_priority();
        let requested = look.external.or(look.requested);
        let bits = u64::from(look.accepting)
            | u64::from(number(requested)) << 1
            | u64::from(number(look.in_service)) << 10
            | u64::from(number(nomination.deliverable)) << 19
            | u64::from(look.task.get()) << 32
            | u64::from(processor.get()) << 40;
        if self.reported.swap(bits, Ordering::Relaxed) == bits {
            return;
        }
        let (task, in_service) = (look.task.get(), look.in_service);
        match (look.accepting, requested, nomination.deliverable) {
            (false, _, _) => trace!(
                "vlapic: {} is not accepting interrupts: mode {:?}, software {}",
                self.index(),
                self.mode(),
                if self.software_enabled() {
                    "enabled"
                } else {
                    "disabled"
                }
            ),
            (true, None, _) => trace!(
                "vlapic: {} has nothing requested; in service {in_service:?}, task priority \
                 {task:#x}",
                self.index()
            ),
            (true, Some(vector), None) => trace!(
                "vlapic: {} is holding {vector} back: processor priority {:#x} from task \
                 {task:#x} and in service {in_service:?}",
                self.index(),
                processor.get()
            ),
            (true, Some(_), Some(vector)) => trace!(
                "vlapic: {} nominates {vector}, processor priority {:#x}, in service \
                 {in_service:?}",
                self.index(),
                processor.get()
            ),
        }
    }

    /// Records that the guest really has been given `vector`, moving it from
    /// requested to in service.
    ///
    /// Called only after the injection has been established to have happened,
    /// and only by the processor this controller belongs to — which is the only
    /// one that ever clears a request bit. Answers whether the vector really
    /// was still requested, which is a consistency check rather than a
    /// race.
    ///
    /// A request that came in through the pin that bypasses the controller is
    /// taken first and held in service by nothing: the guest acknowledges a
    /// legacy controller for it.
    pub(crate) fn committed(&self, vector: Vector) -> bool {
        if self.external.clear(vector) {
            #[cfg(not(feature = "no-crash"))]
            self.record_commit(vector, true, true);
            return true;
        }
        if !self.request().clear(vector) {
            #[cfg(not(feature = "no-crash"))]
            self.record_commit(vector, false, false);
            return false;
        }
        self.in_service().set(vector);
        self.refresh_priority();
        #[cfg(not(feature = "no-crash"))]
        self.record_commit(vector, false, true);
        true
    }

    /// Records software commitment separately from asynchronous AVIC
    /// consumption.
    #[cfg(not(feature = "no-crash"))]
    fn record_commit(&self, vector: Vector, external: bool, present: bool) {
        use crate::trace::{Event, Kind, Sticky};

        self.record(
            Event::new(
                Kind::Commit,
                [
                    Some(u64::from(vector.number())),
                    Some(u64::from(external)),
                    Some(u64::from(present)),
                    None,
                    None,
                    None,
                    None,
                    None,
                ],
            )
            .retain(Sticky::Commit),
        );
    }

    /// Whether anything is requested at all, whatever its priority.
    pub(crate) fn requested(&self) -> Option<Vector> {
        self.request().highest().max(self.external.highest())
    }

    /// The highest vector in the request bank itself, leaving out what came in
    /// through the pin that bypasses the controller — which is what the
    /// architecture's interrupt-request register holds.
    pub(crate) fn highest_request(&self) -> Option<Vector> {
        self.request().highest()
    }

    /// Whether `vector`'s bit is set in the request bank.
    pub(crate) fn requests(&self, vector: Vector) -> bool {
        self.request().get(vector)
    }

    /// Whether `vector`'s bit is set in the in-service bank.
    pub(crate) fn services(&self, vector: Vector) -> bool {
        self.in_service().get(vector)
    }

    /// Acknowledges the interrupt the guest is servicing, and says which it
    /// was.
    ///
    /// Retires the highest in-service bit, which is the one the guest must have
    /// been handling: interrupts nest by priority, so the most recently taken
    /// is always the highest.
    ///
    /// Releasing the debt is part of the same operation rather than something a
    /// caller does afterwards, because the two must not come apart: a guest's
    /// acknowledgement is exactly the event that makes an acknowledgement to
    /// real hardware permissible, and nothing else ever will be.
    ///
    /// The trigger-mode bit is deliberately left where it is. Hardware writes
    /// that register when it accepts an interrupt and reads it when one is
    /// acknowledged; it does not clear it, and a guest reading the bank back
    /// after an acknowledgement has to find what hardware would have left. That
    /// is a readback and nothing more today — the level or edge decision this
    /// crate acts on comes from the *real* controller's own record, which is
    /// the one authority on how an interrupt actually arrived. Anything
    /// that made this register the oracle instead would make the order the
    /// bank is published in load-bearing, which is the reason
    /// [`crate::registers::bitmap`] gives for its orderings.
    ///
    /// `controller` is the real controller of the processor whose guest is
    /// acknowledging, which is this processor: a guest's acknowledgement comes
    /// out of the guest, and the guest runs nowhere else.
    #[must_use]
    pub(crate) fn end_of_interrupt(&self, controller: &impl Controller) -> Option<Vector> {
        let vector = self.in_service().take_highest()?;
        self.refresh_priority();
        self.ledger.release(vector, controller);
        #[cfg(not(feature = "no-crash"))]
        self.record_eoi(vector, false, true);
        Some(vector)
    }

    /// Retires `vector` from the in-service bank where it is still there, and
    /// releases what real hardware is owed for it.
    ///
    /// For an acknowledgement the hardware reported rather than performed in
    /// full: it names the vector, and may or may not have cleared its bit
    /// before it exited.
    pub(crate) fn acknowledged(&self, vector: Vector, controller: &impl Controller) {
        let removed = self.in_service().clear(vector);
        if removed {
            self.refresh_priority();
        }
        self.ledger.release(vector, controller);
        #[cfg(not(feature = "no-crash"))]
        self.record_eoi(vector, true, removed);
    }

    /// Records only EOIs software actually observed.
    #[cfg(not(feature = "no-crash"))]
    fn record_eoi(&self, vector: Vector, accelerated: bool, removed: bool) {
        use crate::trace::{Event, Kind, Sticky};

        self.record(
            Event::new(
                Kind::Eoi,
                [
                    Some(u64::from(vector.number())),
                    Some(u64::from(accelerated)),
                    Some(u64::from(removed)),
                    None,
                    None,
                    None,
                    None,
                    None,
                ],
            )
            .retain(Sticky::Eoi),
        );
    }

    /// The highest vector in service, if any.
    pub(crate) fn servicing(&self) -> Option<Vector> {
        self.in_service().highest()
    }

    /// How many interrupts are requested and not yet taken.
    pub(crate) fn requested_count(&self) -> u32 {
        self.request().count() + self.external.count()
    }

    /// How many the guest has taken and not yet acknowledged.
    pub(crate) fn in_service_count(&self) -> u32 {
        self.in_service().count()
    }
}

/// What a controller has for its guest, decided from one look at its register
/// file.
///
/// Two answers to two different questions, and the difference between them is
/// the one comparison this hypervisor must not be the one to make.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Nomination {
    /// The highest-priority interrupt the guest should take now, or `None` when
    /// nothing is requested, when what is requested does not outrank what the
    /// guest is already servicing, or when the guest's own task priority holds
    /// it back. The request stays pending either way, which is what makes a
    /// priority a filter rather than a discard.
    pub deliverable: Option<Vector>,
    /// The highest-priority interrupt nothing *but* the guest's own task
    /// priority may be holding back, which is what an interrupt window is armed
    /// for.
    ///
    /// A superset of [`Nomination::deliverable`], and deliberately so. A guest
    /// changes its task priority through its control register without exiting —
    /// the processor keeps the value in the control block — so a vector this
    /// crate ruled out on a priority it read at the last exit would stay ruled
    /// out however far the guest lowered that priority afterwards, and nothing
    /// would ever ask again. Arming the window for this hands the comparison to
    /// the hardware that owns the register, and the guest lowering its priority
    /// is what produces the exit.
    ///
    /// What is already in service is applied here rather than left to hardware
    /// too, and that is what keeps the arrangement from spinning: the control
    /// block carries only the task priority, so a vector armed while an
    /// interrupt of its own class or higher is still in service would have the
    /// processor report a window the guest cannot take anything through, and
    /// every exit would arm it again.
    pub blocked: Option<Vector>,
    /// Whether both of those came in through the pin that bypasses the
    /// controller, which no priority holds back: a window armed for one has to
    /// open whatever the guest's task priority is.
    pub external: bool,
}

/// Everything one [`Nomination`] is decided from, read once.
struct Look {
    accepting: bool,
    /// The highest request that came in through the pin that bypasses the
    /// controller.
    external: Option<Vector>,
    /// The highest request in the bank, where the model is the one delivering
    /// out of it.
    requested: Option<Vector>,
    in_service: Option<Vector>,
    task: Priority,
}

impl Look {
    /// What this look nominates.
    fn nomination(&self) -> Nomination {
        if !self.accepting {
            return Nomination::default();
        }
        if let Some(vector) = self.external {
            return Nomination {
                deliverable: Some(vector),
                blocked: Some(vector),
                external: true,
            };
        }
        let Some(vector) = self.requested else {
            return Nomination::default();
        };
        Nomination {
            deliverable: priority::deliverable(vector, self.processor_priority()).then_some(vector),
            blocked: priority::deliverable(vector, self.servicing()).then_some(vector),
            external: false,
        }
    }

    /// The priority the guest is running at, both halves of it.
    fn processor_priority(&self) -> Priority {
        priority::processor_priority(self.task, self.in_service)
    }

    /// The half of that priority the interrupts this controller has already
    /// accepted impose, with the guest's task priority left out of it.
    fn servicing(&self) -> Priority {
        priority::processor_priority(Priority::NONE, self.in_service)
    }
}

/// What became of an interrupt offered to a controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Accepted {
    /// Newly requested.
    Requested,
    /// Already requested and not yet accepted, so it folded into the one bit.
    Coalesced,
    /// Named a vector no controller may deliver, and was refused.
    ///
    /// The architectural report for one belongs to this controller and is made
    /// by the caller, because raising the error interrupt it arms needs a
    /// processor to raise it on. [`crate::delivery::error`] is where that is
    /// done.
    Illegal,
    /// Offered to a controller that is not accepting interrupts.
    Refused,
    /// Reset overlap prevented confirmation of a stable publication.
    ///
    /// Kept apart from [`Accepted::Refused`] because that one is the refusal
    /// the architecture defines — a controller its guest switched off,
    /// saying no to something it is entitled to say no to — and this one is
    /// uncertain publication: a request bit may already be present. A
    /// caller that treated them alike would issue the real acknowledgement
    /// a level-triggered interrupt is withholding, on the grounds that the
    /// guest will never acknowledge it, while the line that raised it is
    /// still asserted.
    Resetting,
}

/// How many times an interrupt is published into a register file that is being
/// reset underneath it before it is given up on.
///
/// Two, and the second cannot be raced by the reset that raced the first: a
/// reset is a bounded run of stores by the processor the controller belongs to,
/// with interrupts held off, so by the time the second publish begins the reset
/// the first one lost to has finished. Only a *new* reset can move the count
/// again, and a caller retrying past that would be waiting on a guest that
/// resets its own processor in a loop — which is bounded work that never ends,
/// on a path entered from an interrupt handler.
const PUBLISHES: u32 = 2;

/// Publishes against a bounded sequence of reset epochs.
///
/// A stable retry must invalidate a cached empty nomination even if its bit
/// was already set: the previous attempt can have set it after the reset's
/// empty scan, without ever advancing the notification counter.
fn publish_epochs(
    settled: impl Fn() -> Option<u64>,
    set: impl Fn() -> bool,
    epoch: impl Fn() -> u64,
    heard: impl Fn(),
    #[cfg(not(feature = "no-crash"))] mut observe: impl FnMut(
        u32,
        Option<u64>,
        Option<u64>,
        Option<bool>,
    ),
) -> Accepted {
    for attempt in 0..PUBLISHES {
        let Some(before) = settled() else {
            #[cfg(not(feature = "no-crash"))]
            observe(attempt + 1, None, None, None);
            return Accepted::Resetting;
        };
        let coalesced = set();
        let after = epoch();
        if after == before {
            if !coalesced || attempt != 0 {
                heard();
            }
            #[cfg(not(feature = "no-crash"))]
            observe(attempt + 1, Some(before), Some(after), Some(coalesced));
            return if coalesced {
                Accepted::Coalesced
            } else {
                Accepted::Requested
            };
        }
        #[cfg(not(feature = "no-crash"))]
        observe(attempt + 1, Some(before), Some(after), Some(coalesced));
    }
    Accepted::Resetting
}

/// What [`Vlapic::reported`] holds before any selection has been reported.
///
/// Not a state any real packing produces, so the first selection always reports
/// however trivial it is.
pub(super) const NOTHING_REPORTED: u64 = u64::MAX;

/// A vector's number, widened to leave room for a value no vector has.
///
/// Used to pack an optional vector into the reported selection state, where
/// "nothing" has to be as distinguishable as any vector is — so it is the
/// ninth bit rather than a value inside the eight a vector occupies, which
/// would be one vector that could not be told from nothing at all.
const fn number(vector: Option<Vector>) -> u16 {
    match vector {
        Some(vector) => vector.number() as u16,
        None => NO_VECTOR,
    }
}

/// What [`number`] answers when there is no vector, which is the one value
/// outside a vector's range that nine bits hold.
const NO_VECTOR: u16 = 1 << 8;

#[cfg(test)]
mod tests {
    //! What one look at a register file nominates: the two answers for the
    //! request bank, and the request the legacy pin brought in, which no
    //! priority holds back.

    use core::cell::Cell;

    use descriptors::Vector;

    use super::{Accepted, Look, Nomination, PUBLISHES, publish_epochs};
    use crate::priority::Priority;

    #[test]
    fn a_stable_retry_invalidates_news_when_it_coalesces_with_its_own_write() {
        let epoch = Cell::new(0);
        let pending = Cell::new(false);
        let news = Cell::new(7);
        let cached_empty_news = Cell::new(0);
        let writes = Cell::new(0);
        let result = publish_epochs(
            || Some(epoch.get()),
            || {
                if writes.get() == 0 {
                    // The owner resets and caches an empty nomination after the
                    // sender observed E but before its first bit publication.
                    epoch.set(2);
                    pending.set(false);
                    cached_empty_news.set(news.get());
                }
                writes.set(writes.get() + 1);
                pending.replace(true)
            },
            || epoch.get(),
            || news.set(news.get() + 1),
            #[cfg(not(feature = "no-crash"))]
            |_, _, _, _| {},
        );
        assert_eq!(result, Accepted::Coalesced);
        assert_eq!(writes.get(), 2);
        assert!(pending.get());
        assert_ne!(news.get(), cached_empty_news.get());
        assert_eq!(news.get(), 8);
    }

    #[test]
    fn first_attempt_coalescing_does_not_advance_news() {
        let heard = Cell::new(0);
        let result = publish_epochs(
            || Some(0),
            || true,
            || 0,
            || heard.set(heard.get() + 1),
            #[cfg(not(feature = "no-crash"))]
            |_, _, _, _| {},
        );
        assert_eq!(result, Accepted::Coalesced);
        assert_eq!(heard.get(), 0);
    }

    #[test]
    fn exhaustion_leaves_the_published_bit_and_reports_uncertainty() {
        let epoch = Cell::new(0);
        let pending = Cell::new(false);
        let writes = Cell::new(0);
        let heard = Cell::new(0);
        let result = publish_epochs(
            || Some(epoch.get()),
            || {
                writes.set(writes.get() + 1);
                epoch.set(epoch.get() + 2);
                pending.replace(true)
            },
            || epoch.get(),
            || heard.set(heard.get() + 1),
            #[cfg(not(feature = "no-crash"))]
            |_, _, _, _| {},
        );
        assert_eq!(result, Accepted::Resetting);
        assert_eq!(writes.get(), PUBLISHES);
        assert!(
            pending.get(),
            "exhaustion must not withdraw another producer's bit"
        );
        assert_eq!(heard.get(), 0);
    }

    #[test]
    fn an_unsettled_epoch_does_not_publish_or_advance_news() {
        let writes = Cell::new(0);
        let heard = Cell::new(0);
        let result = publish_epochs(
            || None,
            || {
                writes.set(writes.get() + 1);
                false
            },
            || 1,
            || heard.set(heard.get() + 1),
            #[cfg(not(feature = "no-crash"))]
            |_, _, _, _| {},
        );
        assert_eq!(result, Accepted::Resetting);
        assert_eq!(writes.get(), 0);
        assert_eq!(heard.get(), 0);
    }

    /// A look at an accepting controller with nothing in it.
    fn empty() -> Look {
        Look {
            accepting: true,
            external: None,
            requested: None,
            in_service: None,
            task: Priority::NONE,
        }
    }

    fn external(vector: u8) -> Nomination {
        let vector = Some(Vector::new(vector));
        Nomination {
            deliverable: vector,
            blocked: vector,
            external: true,
        }
    }

    #[test]
    fn a_request_the_pin_brought_in_is_held_back_by_no_priority() {
        for (task, in_service) in [
            (Priority::new(0x40), None),
            (Priority::NONE, Some(Vector::new(0x40))),
            (Priority::new(0xF0), Some(Vector::new(0xFE))),
        ] {
            let look = Look {
                external: Some(Vector::new(0x30)),
                in_service,
                task,
                ..empty()
            };
            assert_eq!(look.nomination(), external(0x30), "{task} {in_service:?}");
        }
    }

    #[test]
    fn a_request_the_pin_brought_in_goes_before_the_bank() {
        let look = Look {
            external: Some(Vector::new(0x30)),
            requested: Some(Vector::new(0x80)),
            ..empty()
        };
        assert_eq!(look.nomination(), external(0x30));
    }

    #[test]
    fn the_bank_is_held_back_by_both_priorities_as_before() {
        let look = Look {
            requested: Some(Vector::new(0x30)),
            task: Priority::new(0x40),
            ..empty()
        };
        assert_eq!(
            look.nomination(),
            Nomination {
                deliverable: None,
                blocked: Some(Vector::new(0x30)),
                external: false,
            }
        );
        let look = Look {
            requested: Some(Vector::new(0x30)),
            in_service: Some(Vector::new(0x35)),
            ..empty()
        };
        assert_eq!(look.nomination(), Nomination::default());
    }

    #[test]
    fn a_controller_that_is_not_accepting_nominates_nothing() {
        let look = Look {
            accepting: false,
            external: Some(Vector::new(0x30)),
            requested: Some(Vector::new(0x80)),
            ..empty()
        };
        assert_eq!(look.nomination(), Nomination::default());
    }
}
