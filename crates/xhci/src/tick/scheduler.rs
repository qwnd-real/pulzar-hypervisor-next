//! Who keeps the time for the controllers: one processor, carrying one
//! deadline.
//!
//! The hypervisor's processors each have one timer, and all the controllers
//! share a single tick on one of them, the *carrier*. While some controller
//! stands in need of the passing of time the carrier has a deadline armed; the
//! guest's exit loop calls [`Scheduler::safe_point`] on every processor
//! whenever an exit is answered and the guest is parked whole, and that is
//! where the tick is served. A processor that carries no tick has a flag byte
//! of zero, so the one cost every exit pays is a load and a branch.
//!
//! # Who carries
//!
//! The processor that handled the last work of the controllers, because that
//! is where the controllers' state is warm in the cache:
//! [`Scheduler::activity`] makes the calling processor the carrier when there
//! is none, when the carrier is not available to run a tick, or when the
//! carrier's deadline is later than what the work now calls for. A carrier
//! whose guest has halted serves the tick from its halt, so it stays the
//! carrier; one that can no longer run a tick hands the duty to another with
//! [`Scheduler::release`].
//!
//! # Invariants
//!
//! - Nothing demanded means no deadline armed on any processor but, at most,
//!   one a former carrier has yet to find stale; it is dropped, unserved, when
//!   it falls due.
//! - The state of the cadence and the controllers' standing are read and
//!   changed under one lock, so a change of what is demanded is never lost to a
//!   tick that is arming just then.
//! - A duty a controller did not clear is not retried at once: the next look is
//!   at least a millisecond away.
//! - A required deadline or carrier nudge that cannot be kept fail-stops the
//!   owned controllers without certifying DMA quiescence.

use alloc::{boxed::Box, vec::Vec};
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};

use spin::Mutex;

use super::{Cadence, Duties, Outcome, Standing};
use crate::{controller::Nanos, takeover::Refusal};

/// What the scheduler needs of the processors and the clock it runs on.
pub trait Host {
    /// The position of the calling processor among the guest's, from 0.
    fn cpu(&self) -> usize;

    /// The time.
    fn now(&self) -> Nanos;

    /// Sets the layer's deadline on the calling processor's timer, or takes
    /// it off. Answers whether the timer would keep it.
    fn arm(&self, at: Option<Nanos>) -> bool;

    /// Whether the layer's deadline on the calling processor has fallen due
    /// since this was last asked, forgetting that it has.
    fn fell_due(&self) -> bool;

    /// Whether `cpu` is running its guest and nothing else's slice of its
    /// time, which is what makes it one that can run a tick promptly.
    fn available(&self, cpu: usize) -> bool;

    /// Makes `cpu` leave its guest at the next opportunity, so that it
    /// reaches its safe point. Answers whether the nudge was queued.
    fn nudge(&self, cpu: usize) -> bool;
}

/// A controller as the scheduler asks about it.
pub trait Ticked {
    /// What the controller stands in need of from the passing of time at
    /// `now`.
    fn standing(&self, now: Nanos) -> Standing;

    /// Does what `duties` say is due at `now`.
    fn tick(&self, now: Nanos, duties: Duties) -> Outcome;

    /// Stops owned hardware at `now` because its required continuation
    /// cannot be scheduled. Retains DMA memory until actual quiescence.
    fn fail_stop(&self, now: Nanos);
}

/// The processor carries the tick: its deadline is armed.
const TICKING: u8 = 1;

/// The processor was handed the tick and has yet to arm it.
const HANDED: u8 = 2;

/// No processor carries the tick.
const NOBODY: usize = usize::MAX;

/// No deadline is armed.
const UNARMED: u64 = u64::MAX;

/// How soon a duty a controller did not clear is looked at again.
const RETRY: Nanos = 1_000_000;

/// Proves that this processor can keep and remove a deadline before any
/// controller is touched. The caller must have installed the clock and its
/// virtual interrupt controller, including the calibrated host timer.
///
/// # Errors
///
/// [`Refusal::Deadline`] if arming or removing the probe was refused.
pub(crate) fn probe(host: &impl Host) -> Result<(), Refusal> {
    let armed = host.arm(Some(host.now().saturating_add(RETRY)));
    let removed = host.arm(None);
    // Forget only this source's probe expiry, if it raced its removal.
    let _ = host.fell_due();
    if armed && removed {
        Ok(())
    } else {
        Err(Refusal::Deadline)
    }
}

/// What the scheduler keeps of one processor, on a line of its own because
/// each processor reads its flags on every exit and others write them.
#[derive(Debug)]
#[repr(align(64))]
struct Seat {
    /// [`TICKING`] and [`HANDED`].
    flags: AtomicU8,
}

/// What is changed and read under the lock.
struct Inner<T> {
    /// The controllers.
    controllers: Vec<T>,
    /// When each duty last ran.
    cadence: Cadence,
}

impl<T: Ticked> Inner<T> {
    /// What the controllers stand in need of together at `now`.
    fn standing(&self, now: Nanos) -> Standing {
        self.controllers
            .iter()
            .fold(Standing::default(), |all, controller| {
                all.with(controller.standing(now))
            })
    }
}

/// The tick of every controller, on the processor that carries it.
pub struct Scheduler<H, T> {
    /// The processors and the clock.
    host: H,
    /// Each processor's flags.
    seats: Box<[Seat]>,
    /// The processor that carries the tick, or [`NOBODY`].
    carrier: AtomicUsize,
    /// The moment the carrier's deadline is armed for, or [`UNARMED`].
    armed: AtomicU64,
    /// Whether a required continuation's refusal was said.
    said: AtomicBool,
    /// The controllers and the cadence.
    inner: Mutex<Inner<T>>,
}

impl<H: Host, T: Ticked> Scheduler<H, T> {
    /// A scheduler for a guest of `cpus` processors, with no controller.
    pub fn new(host: H, cpus: usize) -> Self {
        Self {
            host,
            seats: (0..cpus)
                .map(|_| Seat {
                    flags: AtomicU8::new(0),
                })
                .collect(),
            carrier: AtomicUsize::new(NOBODY),
            armed: AtomicU64::new(UNARMED),
            said: AtomicBool::new(false),
            inner: Mutex::new(Inner {
                controllers: Vec::new(),
                cadence: Cadence::default(),
            }),
        }
    }

    /// The processors and the clock.
    pub const fn host(&self) -> &H {
        &self.host
    }

    /// Puts `controller` among those whose time is kept.
    pub fn add(&self, controller: T) {
        self.inner.lock().controllers.push(controller);
        self.activity();
    }

    /// The controllers' work was handled on the calling processor, which may
    /// have changed what they stand in need of.
    ///
    /// Called with no lock of a controller held, from where the guest's exits
    /// are answered and not from an interrupt handler: the timer is taken over
    /// from the guest's if the tick has to be armed.
    pub fn activity(&self) {
        let here = self.host.cpu();
        let inner = self.inner.lock();
        let now = self.host.now();
        let standing = inner.standing(now);
        let Some(at) = inner.cadence.next(now, standing) else {
            return;
        };
        let carrier = self.carrier.load(Ordering::Acquire);
        if carrier != NOBODY
            && self.host.available(carrier)
            && self.armed.load(Ordering::Acquire) <= at
        {
            return;
        }
        self.carrier.store(here, Ordering::Release);
        self.arm(&inner, here, Some(at));
    }

    /// Serves the tick if the calling processor carries it and it has fallen
    /// due. At the end of answering an exit that resumes the guest.
    #[inline]
    pub fn safe_point(&self) {
        let here = self.host.cpu();
        let Some(seat) = self.seats.get(here) else {
            return;
        };
        if seat.flags.load(Ordering::Relaxed) != 0 {
            self.serve();
        }
    }

    /// Whether the tick the calling processor carries has fallen due since
    /// this was last asked, forgetting that it has. For a halted guest's wait,
    /// which serves the tick with [`Self::tick`] as it falls due.
    pub fn due(&self) -> bool {
        let here = self.host.cpu();
        self.settle_handed(here);
        self.seats
            .get(here)
            .is_some_and(|seat| seat.flags.load(Ordering::Relaxed) & TICKING != 0)
            && self.host.fell_due()
    }

    /// Serves the tick on the calling processor: what is due is done, and the
    /// next moment armed. A processor that is no longer the carrier drops its
    /// deadline instead.
    pub fn tick(&self) {
        let here = self.host.cpu();
        let mut inner = self.inner.lock();
        if self.carrier.load(Ordering::Acquire) != here {
            self.disarm(here);
            return;
        }
        let now = self.host.now();
        let mut standing = inner.standing(now);
        let duties = inner.cadence.due(now, standing);
        if !duties.is_empty() {
            let mut moved = false;
            standing = Standing::default();
            for controller in &inner.controllers {
                let outcome = controller.tick(now, duties);
                moved |= outcome.moved;
                standing = standing.with(outcome.standing);
            }
            inner.cadence.ran(now, duties, moved);
        }
        if let Some(at) = inner.cadence.next(now, standing) {
            self.arm(&inner, here, Some(if at <= now { now + RETRY } else { at }));
        } else {
            let _ =
                self.carrier
                    .compare_exchange(here, NOBODY, Ordering::AcqRel, Ordering::Acquire);
            self.disarm(here);
        }
    }

    /// The calling processor can no longer run a tick, being about to wait to
    /// be started: if it carries the tick it goes to another processor that
    /// can, or to nobody until the next work.
    pub fn release(&self) {
        let here = self.host.cpu();
        let inner = self.inner.lock();
        if self.carrier.load(Ordering::Acquire) != here {
            return;
        }
        self.disarm(here);
        let cpus = self.seats.len();
        let successor = (1..cpus)
            .map(|step| (here + step) % cpus)
            .find(|cpu| self.host.available(*cpu));
        let Some(next) = successor.and_then(|cpu| self.seats.get(cpu).map(|seat| (cpu, seat)))
        else {
            self.carrier.store(NOBODY, Ordering::Release);
            self.armed.store(UNARMED, Ordering::Release);
            return;
        };
        self.carrier.store(next.0, Ordering::Release);
        next.1.flags.fetch_or(HANDED, Ordering::Release);
        if !self.host.nudge(next.0) {
            next.1.flags.fetch_and(!HANDED, Ordering::AcqRel);
            self.fail_stop(&inner, here);
        }
    }

    /// The tick on the calling processor, whose flags are not zero.
    #[cold]
    fn serve(&self) {
        if self.due() {
            self.tick();
        }
    }

    /// Arms the tick that was handed to the calling processor, if one was.
    fn settle_handed(&self, here: usize) {
        let Some(seat) = self.seats.get(here) else {
            return;
        };
        if seat.flags.load(Ordering::Relaxed) & HANDED == 0 {
            return;
        }
        let inner = self.inner.lock();
        seat.flags.fetch_and(!HANDED, Ordering::AcqRel);
        if self.carrier.load(Ordering::Acquire) == here {
            let armed = self.armed.load(Ordering::Acquire);
            self.arm(&inner, here, (armed != UNARMED).then_some(armed));
        }
    }

    /// Arms the calling processor's deadline at `at` as the carrier's.
    fn arm(&self, inner: &Inner<T>, here: usize, at: Option<Nanos>) {
        let Some(at) = at else {
            self.disarm(here);
            return;
        };
        self.armed.store(at, Ordering::Release);
        if let Some(seat) = self.seats.get(here) {
            seat.flags.fetch_or(TICKING, Ordering::Release);
        }
        if !self.host.arm(Some(at)) {
            self.fail_stop(inner, here);
        }
    }

    /// A required wake could not be kept. No owned controller may continue
    /// DMA while its events or hidden commands have no reliable service.
    fn fail_stop(&self, inner: &Inner<T>, here: usize) {
        if !self.said.swap(true, Ordering::Relaxed) {
            log::warn!(
                "xhci: required continuation cannot be scheduled; owned controllers are stopped"
            );
        }
        let now = self.host.now();
        for controller in &inner.controllers {
            controller.fail_stop(now);
        }
        self.carrier.store(NOBODY, Ordering::Release);
        self.disarm(here);
    }

    /// Takes the calling processor's deadline off.
    fn disarm(&self, here: usize) {
        if self.carrier.load(Ordering::Acquire) == NOBODY {
            self.armed.store(UNARMED, Ordering::Release);
        }
        if let Some(seat) = self.seats.get(here) {
            seat.flags.fetch_and(!TICKING, Ordering::Release);
        }
        let _ = self.host.arm(None);
    }
}

#[cfg(test)]
mod tests {
    //! Admission, deferred retries, and carrier handoff on simulated timers.

    use alloc::{rc::Rc, vec};
    use core::cell::{Cell, RefCell};

    use super::*;

    const MS: Nanos = 1_000_000;

    /// Processors with a timer each, and a clock.
    struct Machine {
        here: Cell<usize>,
        now: Cell<Nanos>,
        timers: RefCell<Vec<Option<Nanos>>>,
        available: RefCell<Vec<bool>>,
        nudged: RefCell<Vec<usize>>,
        accepts: Cell<bool>,
        removes: Cell<bool>,
        can_nudge: Cell<bool>,
    }

    impl Machine {
        fn new(cpus: usize) -> Rc<Self> {
            Rc::new(Self {
                here: Cell::new(0),
                now: Cell::new(0),
                timers: RefCell::new(vec![None; cpus]),
                available: RefCell::new(vec![true; cpus]),
                nudged: RefCell::new(Vec::new()),
                accepts: Cell::new(true),
                removes: Cell::new(true),
                can_nudge: Cell::new(true),
            })
        }

        fn armed(&self) -> Vec<Option<Nanos>> {
            self.timers.borrow().clone()
        }
    }

    impl Host for Rc<Machine> {
        fn cpu(&self) -> usize {
            self.here.get()
        }

        fn now(&self) -> Nanos {
            self.now.get()
        }

        fn arm(&self, at: Option<Nanos>) -> bool {
            if (at.is_some() && !self.accepts.get()) || (at.is_none() && !self.removes.get()) {
                return false;
            }
            self.timers.borrow_mut()[self.here.get()] = at;
            true
        }

        fn fell_due(&self) -> bool {
            let mut timers = self.timers.borrow_mut();
            let timer = &mut timers[self.here.get()];
            if timer.is_some_and(|at| at <= self.now.get()) {
                *timer = None;
                return true;
            }
            false
        }

        fn available(&self, cpu: usize) -> bool {
            self.available.borrow()[cpu]
        }

        fn nudge(&self, cpu: usize) -> bool {
            if !self.can_nudge.get() {
                return false;
            }
            self.nudged.borrow_mut().push(cpu);
            true
        }
    }

    /// A controller that stands as it is told and records its ticks.
    #[derive(Default)]
    struct Fake {
        standing: Cell<Standing>,
        moved: Cell<bool>,
        ticks: RefCell<Vec<(Nanos, Duties)>>,
        /// What it stands in need of after being ticked, if that differs.
        after: Cell<Option<Standing>>,
        /// Times required continuation failed.
        stopped: RefCell<Vec<Nanos>>,
    }

    impl Ticked for Rc<Fake> {
        fn standing(&self, _: Nanos) -> Standing {
            self.standing.get()
        }

        fn tick(&self, now: Nanos, duties: Duties) -> Outcome {
            self.ticks.borrow_mut().push((now, duties));
            if let Some(after) = self.after.get() {
                self.standing.set(after);
            }
            Outcome {
                moved: self.moved.get(),
                standing: self.standing.get(),
            }
        }

        fn fail_stop(&self, now: Nanos) {
            self.stopped.borrow_mut().push(now);
            self.standing.set(Standing::default());
        }
    }

    type Tested = Scheduler<Rc<Machine>, Rc<Fake>>;

    fn polling() -> Standing {
        Standing {
            sweep: true,
            ..Standing::default()
        }
    }

    fn scheduler(cpus: usize) -> (Tested, Rc<Machine>, Rc<Fake>) {
        let machine = Machine::new(cpus);
        let fake = Rc::new(Fake::default());
        let scheduler = Scheduler::new(Rc::clone(&machine), cpus);
        scheduler.add(Rc::clone(&fake));
        (scheduler, machine, fake)
    }

    #[test]
    fn admission_requires_a_deadline_that_can_be_armed_and_removed() {
        let machine = Machine::new(1);
        assert_eq!(probe(&machine), Ok(()));
        assert_eq!(machine.armed(), [None]);
        assert!(!machine.fell_due());
        machine.accepts.set(false);
        assert_eq!(probe(&machine), Err(Refusal::Deadline));
        assert_eq!(machine.armed(), [None]);
        machine.accepts.set(true);
        machine.removes.set(false);
        assert_eq!(probe(&machine), Err(Refusal::Deadline));
        machine.removes.set(true);
        assert!(machine.arm(None));
    }

    #[test]
    fn an_unarmable_initial_continuation_fail_stops_instead_of_waiting_for_guest_work() {
        let (scheduler, machine, fake) = scheduler(1);
        fake.standing.set(Standing {
            timers: Some(0),
            ..Standing::default()
        });
        machine.accepts.set(false);
        scheduler.activity();
        assert_eq!(*fake.stopped.borrow(), [0]);
        assert_eq!(machine.armed(), [None]);
        assert_eq!(scheduler.carrier.load(Ordering::Acquire), NOBODY);
        scheduler.safe_point();
        assert!(fake.ticks.borrow().is_empty());
    }

    #[test]
    fn an_unarmable_retry_fail_stops_after_one_bounded_tick() {
        let (scheduler, machine, fake) = scheduler(1);
        fake.standing.set(Standing {
            timers: Some(0),
            ..Standing::default()
        });
        scheduler.activity();
        machine.accepts.set(false);
        scheduler.safe_point();
        assert_eq!(*fake.ticks.borrow(), [(0, Duties::TIMERS)]);
        assert_eq!(*fake.stopped.borrow(), [0]);
        assert_eq!(machine.armed(), [None]);
        scheduler.safe_point();
        assert_eq!(fake.ticks.borrow().len(), 1);
    }

    #[test]
    fn a_successor_that_cannot_arm_the_handed_deadline_fail_stops() {
        let (scheduler, machine, fake) = scheduler(2);
        fake.standing.set(polling());
        scheduler.activity();
        scheduler.safe_point();
        scheduler.release();
        machine.here.set(1);
        machine.accepts.set(false);
        scheduler.safe_point();
        assert_eq!(*fake.stopped.borrow(), [0]);
        assert_eq!(machine.armed(), [None, None]);
        assert_eq!(scheduler.carrier.load(Ordering::Acquire), NOBODY);
    }

    #[test]
    fn a_refused_carrier_nudge_fail_stops_without_waiting_for_an_unrelated_exit() {
        let (scheduler, machine, fake) = scheduler(2);
        fake.standing.set(polling());
        scheduler.activity();
        machine.can_nudge.set(false);
        scheduler.release();
        assert_eq!(*fake.stopped.borrow(), [0]);
        assert!(machine.nudged.borrow().is_empty());
        assert_eq!(machine.armed(), [None, None]);
        machine.here.set(1);
        scheduler.safe_point();
        assert!(fake.ticks.borrow().is_empty());
    }

    /// Runs every processor's safe point, as the exit loops would.
    fn exits(scheduler: &Tested, machine: &Machine) {
        let cpus = machine.timers.borrow().len();
        for cpu in 0..cpus {
            machine.here.set(cpu);
            scheduler.safe_point();
        }
    }

    #[test]
    fn nothing_demanded_arms_nothing_anywhere() {
        let (scheduler, machine, fake) = scheduler(2);
        machine.here.set(1);
        scheduler.activity();
        machine.now.set(500 * MS);
        exits(&scheduler, &machine);
        assert_eq!(machine.armed(), [None, None]);
        assert!(fake.ticks.borrow().is_empty());
    }

    #[test]
    fn the_processor_that_handled_the_work_carries_the_tick() {
        let (scheduler, machine, fake) = scheduler(2);
        fake.standing.set(polling());
        machine.here.set(1);
        machine.now.set(10 * MS);
        scheduler.activity();
        // A sweep never run is due now.
        assert_eq!(machine.armed(), [None, Some(10 * MS)]);
        // The other processor's exits find nothing for it.
        machine.here.set(0);
        scheduler.safe_point();
        assert!(fake.ticks.borrow().is_empty());
        machine.here.set(1);
        scheduler.safe_point();
        assert_eq!(*fake.ticks.borrow(), [(10 * MS, Duties::SWEEP)]);
        // Quiet sweeps come eight milliseconds apart.
        assert_eq!(machine.armed(), [None, Some(18 * MS)]);
    }

    #[test]
    fn a_tick_that_finds_nothing_more_wanted_lets_the_deadline_lapse() {
        let (scheduler, machine, fake) = scheduler(2);
        fake.standing.set(polling());
        fake.after.set(Some(Standing::default()));
        scheduler.activity();
        scheduler.safe_point();
        assert_eq!(fake.ticks.borrow().len(), 1);
        assert_eq!(machine.armed(), [None, None]);
        machine.now.set(100 * MS);
        exits(&scheduler, &machine);
        assert_eq!(fake.ticks.borrow().len(), 1);
        // Work again finds a carrier again.
        fake.standing.set(polling());
        machine.here.set(1);
        scheduler.activity();
        // The sweep last ran at 0, so it is long overdue and fires at once.
        assert_eq!(machine.armed(), [None, Some(8 * MS)]);
    }

    #[test]
    fn a_long_exit_costs_one_tick_not_a_storm() {
        let (scheduler, machine, fake) = scheduler(1);
        fake.standing.set(Standing {
            sweep: true,
            watch: true,
            ..Standing::default()
        });
        scheduler.activity();
        scheduler.safe_point();
        machine.now.set(60_000 * MS);
        scheduler.safe_point();
        scheduler.safe_point();
        let ticks = fake.ticks.borrow();
        assert_eq!(ticks.len(), 2);
        assert_eq!(ticks[1], (60_000 * MS, Duties::SWEEP | Duties::WATCHDOG));
        assert_eq!(machine.armed(), [Some(60_008 * MS)]);
    }

    #[test]
    fn events_found_speed_the_sweep_up_to_a_millisecond() {
        let (scheduler, machine, fake) = scheduler(1);
        fake.standing.set(polling());
        fake.moved.set(true);
        scheduler.activity();
        scheduler.safe_point();
        assert_eq!(machine.armed(), [Some(MS)]);
        for step in 1..=4 {
            machine.now.set(step * MS);
            scheduler.safe_point();
        }
        fake.moved.set(false);
        machine.now.set(5 * MS);
        scheduler.safe_point();
        assert_eq!(machine.armed(), [Some(6 * MS)]);
        for step in 6..=9 {
            machine.now.set(step * MS);
            scheduler.safe_point();
        }
        // Four quiet sweeps, at 5, 6, 7 and 8, end the busy spell.
        assert_eq!(machine.armed(), [Some(16 * MS)]);
    }

    #[test]
    fn emulated_endpoints_with_reports_to_send_are_served_every_millisecond() {
        let (scheduler, machine, fake) = scheduler(1);
        fake.standing.set(Standing {
            emit: Some(0),
            ..Standing::default()
        });
        scheduler.activity();
        assert_eq!(machine.armed(), [Some(0)]);
        scheduler.safe_point();
        assert_eq!(*fake.ticks.borrow(), [(0, Duties::EMIT)]);
        assert_eq!(machine.armed(), [Some(MS)]);
        // A report to repeat later is armed for its moment; none at all lets
        // the deadline lapse.
        fake.standing.set(Standing {
            emit: Some(7 * MS),
            ..Standing::default()
        });
        machine.now.set(MS);
        scheduler.safe_point();
        assert_eq!(fake.ticks.borrow().len(), 1);
        assert_eq!(machine.armed(), [Some(7 * MS)]);
        fake.standing.set(Standing::default());
        machine.now.set(7 * MS);
        scheduler.safe_point();
        assert_eq!(fake.ticks.borrow().len(), 1);
        assert_eq!(machine.armed(), [None]);
    }

    #[test]
    fn a_moment_a_controller_leaves_due_is_not_spun_on() {
        let (scheduler, machine, fake) = scheduler(1);
        fake.standing.set(Standing {
            timers: Some(3 * MS),
            ..Standing::default()
        });
        scheduler.activity();
        assert_eq!(machine.armed(), [Some(3 * MS)]);
        machine.now.set(3 * MS);
        scheduler.safe_point();
        assert_eq!(*fake.ticks.borrow(), [(3 * MS, Duties::TIMERS)]);
        // The controller did not clear its moment: look again a millisecond on.
        assert_eq!(machine.armed(), [Some(4 * MS)]);
    }

    #[test]
    fn work_that_wants_the_time_sooner_moves_the_carrier_to_where_it_happened() {
        let (scheduler, machine, fake) = scheduler(2);
        fake.standing.set(Standing {
            watch: true,
            ..Standing::default()
        });
        machine.here.set(1);
        scheduler.activity();
        scheduler.safe_point();
        assert_eq!(machine.armed(), [None, Some(100 * MS)]);
        // Work elsewhere that is no more urgent leaves the carrier be.
        machine.here.set(0);
        scheduler.activity();
        assert_eq!(machine.armed(), [None, Some(100 * MS)]);
        // Work that is more urgent moves it.
        fake.standing.set(Standing {
            watch: true,
            timers: Some(5 * MS),
            ..Standing::default()
        });
        scheduler.activity();
        assert_eq!(machine.armed(), [Some(5 * MS), Some(100 * MS)]);
        // The former carrier drops its deadline when it falls due, serving
        // nothing.
        machine.now.set(100 * MS);
        machine.here.set(1);
        scheduler.safe_point();
        assert_eq!(machine.armed(), [Some(5 * MS), None]);
        assert_eq!(fake.ticks.borrow().len(), 1);
        machine.here.set(0);
        scheduler.safe_point();
        assert_eq!(fake.ticks.borrow().len(), 2);
    }

    #[test]
    fn a_carrier_that_cannot_run_a_tick_promptly_is_replaced() {
        let (scheduler, machine, fake) = scheduler(2);
        fake.standing.set(polling());
        scheduler.activity();
        assert_eq!(machine.armed(), [Some(0), None]);
        machine.available.borrow_mut()[0] = false;
        machine.here.set(1);
        scheduler.activity();
        assert_eq!(machine.armed(), [Some(0), Some(0)]);
    }

    #[test]
    fn a_processor_that_stops_carrying_hands_the_tick_to_one_that_can() {
        let (scheduler, machine, fake) = scheduler(3);
        fake.standing.set(Standing {
            watch: true,
            ..Standing::default()
        });
        scheduler.activity();
        scheduler.safe_point();
        assert_eq!(machine.armed(), [Some(100 * MS), None, None]);
        machine.available.borrow_mut()[1] = false;
        scheduler.release();
        assert_eq!(machine.armed(), [None, None, None]);
        assert_eq!(*machine.nudged.borrow(), [2]);
        // The successor arms it, for the same moment, when it reaches its
        // safe point.
        machine.here.set(2);
        scheduler.safe_point();
        assert_eq!(machine.armed(), [None, None, Some(100 * MS)]);
        machine.now.set(100 * MS);
        scheduler.safe_point();
        assert_eq!(fake.ticks.borrow().len(), 2);
    }

    #[test]
    fn nobody_to_hand_the_tick_to_leaves_it_to_the_next_work() {
        let (scheduler, machine, fake) = scheduler(2);
        fake.standing.set(polling());
        scheduler.activity();
        machine.available.borrow_mut()[1] = false;
        scheduler.release();
        assert_eq!(machine.armed(), [None, None]);
        assert!(machine.nudged.borrow().is_empty());
        scheduler.activity();
        assert_eq!(machine.armed(), [Some(0), None]);
    }

    #[test]
    fn a_processor_that_never_carried_is_left_alone_by_release() {
        let (scheduler, machine, fake) = scheduler(2);
        fake.standing.set(polling());
        scheduler.activity();
        machine.here.set(1);
        scheduler.release();
        assert_eq!(machine.armed(), [Some(0), None]);
        assert!(machine.nudged.borrow().is_empty());
    }

    #[test]
    fn a_halted_guests_wait_serves_the_tick_as_it_falls_due() {
        let (scheduler, machine, fake) = scheduler(1);
        fake.standing.set(Standing {
            timers: Some(2 * MS),
            ..Standing::default()
        });
        scheduler.activity();
        assert!(!scheduler.due());
        machine.now.set(2 * MS);
        assert!(scheduler.due());
        // Asking took it.
        assert!(!scheduler.due());
        scheduler.tick();
        assert_eq!(*fake.ticks.borrow(), [(2 * MS, Duties::TIMERS)]);
    }
}
