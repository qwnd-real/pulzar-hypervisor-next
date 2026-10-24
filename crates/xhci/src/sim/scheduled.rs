//! The tick scheduler in front of the simulated controller: time reaches the
//! layer the way it does in the hypervisor, through one deadline served at
//! the guest's exits, and not as an ideal clock that looks after every step.
//!
//! The simulator has one processor. [`Clock`] is its timer and its time;
//! [`Served`] is the layer as the scheduler ticks it.

use alloc::{rc::Rc, vec::Vec};
use core::cell::{Cell, RefCell};
use std::sync::Arc;

use super::shadowed::Layered;
use crate::{
    controller::Nanos,
    iova::TestMemory,
    tick::{Duties, Host, Outcome, Scheduler, Standing, Ticked},
};

/// The simulator's only processor: its timer, and the time.
pub(crate) struct Clock {
    /// The layer, whose controller keeps the time.
    layer: Rc<Layered>,
    /// The deadline armed on the timer.
    deadline: Cell<Option<Nanos>>,
    /// Every tick served, and what it was asked to do.
    ticks: RefCell<Vec<(Nanos, Duties)>>,
    /// Whether the simulated timer accepts a deadline.
    accepts: Cell<bool>,
}

impl Clock {
    /// A timer with no deadline, for the controller behind `layer`.
    pub(crate) fn new(layer: Rc<Layered>) -> Rc<Self> {
        Rc::new(Self {
            layer,
            deadline: Cell::new(None),
            ticks: RefCell::new(Vec::new()),
            accepts: Cell::new(true),
        })
    }

    /// The deadline armed, if any.
    pub(crate) fn deadline(&self) -> Option<Nanos> {
        self.deadline.get()
    }

    /// The ticks served since the last time this was asked.
    pub(crate) fn take_ticks(&self) -> Vec<(Nanos, Duties)> {
        core::mem::take(&mut *self.ticks.borrow_mut())
    }

    /// Makes future arming succeed or fail.
    pub(crate) fn accept_deadlines(&self, accepts: bool) {
        self.accepts.set(accepts);
    }
}

impl Host for Rc<Clock> {
    fn cpu(&self) -> usize {
        0
    }

    fn now(&self) -> Nanos {
        self.layer.registers().hc().now()
    }

    fn arm(&self, at: Option<Nanos>) -> bool {
        if at.is_some() && !self.accepts.get() {
            return false;
        }
        self.deadline.set(at);
        true
    }

    fn fell_due(&self) -> bool {
        let due = self.deadline.get().is_some_and(|at| at <= self.now());
        if due {
            self.deadline.set(None);
        }
        due
    }

    fn available(&self, _: usize) -> bool {
        true
    }

    fn nudge(&self, _: usize) -> bool {
        true
    }
}

/// The layer as the scheduler ticks it, its guest's memory being `memory`.
pub(crate) struct Served {
    /// The timer and the layer.
    clock: Rc<Clock>,
    /// Guest memory.
    memory: Arc<TestMemory>,
}

impl Ticked for Served {
    fn standing(&self, now: Nanos) -> Standing {
        self.clock.layer.standing(now)
    }

    fn tick(&self, now: Nanos, duties: Duties) -> Outcome {
        self.clock.ticks.borrow_mut().push((now, duties));
        self.clock.layer.tick(&*self.memory, now, duties)
    }

    fn fail_stop(&self, now: Nanos) {
        self.clock.layer.fail_stop(&*self.memory, now);
    }
}

/// The scheduler of the simulator's one processor, ticking the layer.
pub(crate) struct Scheduled {
    /// The scheduler.
    pub(crate) scheduler: Scheduler<Rc<Clock>, Served>,
    /// Its timer.
    pub(crate) clock: Rc<Clock>,
}

impl Scheduled {
    /// A scheduler ticking `layer`, whose guest's memory is `memory`.
    pub(crate) fn new(layer: Rc<Layered>, memory: Arc<TestMemory>) -> Self {
        let clock = Clock::new(layer);
        let scheduler = Scheduler::new(Rc::clone(&clock), 1);
        scheduler.add(Served {
            clock: Rc::clone(&clock),
            memory,
        });
        Self { scheduler, clock }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{
        SimConfig,
        devices::{self, Handle, ReportMouse},
        driver::{Bare, DriverApi},
        drivers::linux::{Hid, Linux},
        shadowed::Shadowed,
    };

    const MS: Nanos = 1_000_000;

    /// How finely the driver looks at the clock.
    const STEP: Nanos = 100_000;

    /// A started driver with the mouse enumerated and URBs queued.
    fn started<A: DriverApi>(api: A) -> (Linux<A>, Hid) {
        let mut linux = Linux::new(api).expect("a started driver");
        let mut hid = linux.enumerate(1).expect("an enumerated device");
        for _ in 0..4 {
            linux.submit(&mut hid);
        }
        (linux, hid)
    }

    /// How long after the mouse sent a report a driver that polls its Event
    /// Ring saw it, for a report after each of `gaps`.
    fn latencies<A: DriverApi>(
        linux: &mut Linux<A>,
        hid: &mut Hid,
        handle: &Handle,
        gaps: &[Nanos],
    ) -> Vec<Nanos> {
        gaps.iter()
            .map(|gap| {
                linux.api_mut().wait(*gap);
                let sent = linux.api().now();
                handle.send(&ReportMouse::report(1, 1, -1, 0, 0));
                for _ in 0..2000 {
                    linux.api_mut().wait(STEP);
                    if !linux.reports(hid).is_empty() {
                        return linux.api().now() - sent;
                    }
                }
                panic!("a report the driver never saw");
            })
            .collect()
    }

    /// The latencies of a polling driver without the layer, and behind it
    /// with its time kept by the scheduler.
    fn polling(gaps: &[Nanos]) -> (Vec<Nanos>, Vec<Nanos>) {
        let config = SimConfig::default();
        let (device, handle) = devices::scripted(ReportMouse::new());
        let bare = Bare::new(&config);
        bare.attach(1, device).expect("a free port");
        let (mut linux, mut hid) = started(bare);
        let bare = latencies(&mut linux, &mut hid, &handle, gaps);
        let (device, handle) = devices::scripted(ReportMouse::new());
        let host = Shadowed::scheduled(&config);
        host.attach(1, device).expect("a free port");
        let (mut linux, mut hid) = started(host);
        // The driver turns to polling: its vector is masked.
        linux.api().mask_entry(0, true);
        let shadowed = latencies(&mut linux, &mut hid, &handle, gaps);
        (bare, shadowed)
    }

    #[test]
    fn an_idle_controller_arms_no_deadline() {
        let mut host = Shadowed::scheduled(&SimConfig::default());
        let clock = Rc::clone(host.clock().expect("scheduled"));
        host.wait(500 * MS);
        assert_eq!(clock.deadline(), None);
        assert!(clock.take_ticks().is_empty());
    }

    #[test]
    fn a_polling_driver_sees_its_events_within_a_sweep_of_the_controller_writing_them() {
        let (bare, shadowed) = polling(&[30 * MS; 4]);
        for (bare, shadowed) in bare.into_iter().zip(shadowed) {
            assert!(
                shadowed <= bare + 8 * MS + STEP,
                "{shadowed} ns behind the layer, {bare} ns without it"
            );
        }
    }

    #[test]
    fn events_found_by_a_sweep_bring_four_more_a_millisecond_apart() {
        let config = SimConfig::default();
        let (device, handle) = devices::scripted(ReportMouse::new());
        let host = Shadowed::scheduled(&config);
        host.attach(1, device).expect("a free port");
        let clock = Rc::clone(host.clock().expect("scheduled"));
        let (mut linux, mut hid) = started(host);
        linux.api().mask_entry(0, true);
        linux.api_mut().wait(100 * MS);
        let _ = clock.take_ticks();
        let gaps = latencies(&mut linux, &mut hid, &handle, &[0]);
        assert_eq!(gaps.len(), 1);
        linux.api_mut().wait(100 * MS);
        let sweeps: Vec<Nanos> = clock
            .take_ticks()
            .into_iter()
            .filter(|(_, duties)| duties.contains(Duties::SWEEP))
            .map(|(at, _)| at)
            .collect();
        let spacing: Vec<Nanos> = sweeps
            .windows(2)
            .map(|pair| (pair[1] - pair[0]) / MS)
            .collect();
        let quick = spacing.iter().filter(|gap| **gap == 1).count();
        assert_eq!(quick, 4, "{spacing:?}");
        assert!(
            spacing.iter().all(|gap| matches!(*gap, 1 | 8)),
            "{spacing:?}"
        );
        let first = spacing
            .iter()
            .position(|gap| *gap == 1)
            .expect("a quick sweep");
        assert!(
            spacing[first..first + 4].iter().all(|gap| *gap == 1),
            "{spacing:?}"
        );
    }

    #[test]
    fn a_driver_that_gets_its_interrupts_leaves_the_sweep_alone() {
        let (device, handle) = devices::scripted(ReportMouse::new());
        let host = Shadowed::scheduled(&SimConfig::default());
        host.attach(1, device).expect("a free port");
        let clock = Rc::clone(host.clock().expect("scheduled"));
        let (mut linux, mut hid) = started(host);
        let _ = clock.take_ticks();
        for step in 0..5_i16 {
            handle.send(&ReportMouse::report(1, step, step, 0, 0));
            let mut seen = false;
            for _ in 0..200 {
                linux.api_mut().wait(MS);
                seen |= !linux.reports(&mut hid).is_empty();
                if seen {
                    break;
                }
            }
            assert!(seen);
        }
        linux.api_mut().wait(1_000 * MS);
        let ticks = clock.take_ticks();
        assert!(
            ticks
                .iter()
                .all(|(_, duties)| !duties.contains(Duties::SWEEP)),
            "{ticks:?}"
        );
        let watchdog = ticks
            .iter()
            .filter(|(_, duties)| duties.contains(Duties::WATCHDOG))
            .count();
        assert!((10..=11).contains(&watchdog), "{watchdog} looks");
    }
}
