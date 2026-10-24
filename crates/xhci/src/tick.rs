//! What time has to do for the controllers, and when.
//!
//! The layer keeps no clock of its own: it is told the time, and asked what
//! it will want done and when. This module is that arithmetic, as pure
//! functions of the time, what the controllers stand in need of and when each
//! duty last ran, so that a tick costs nothing while nothing is wanted.
//!
//! # Duties
//!
//! - *Sweep* moves the events of the shadow rings to the guest's rings for
//!   interrupters whose events no interrupt of the guest's will fetch — a
//!   driver that polls, or one whose interrupt is masked — so that they make
//!   progress and hidden events do not pile up. Every millisecond while events
//!   were found in the last few sweeps, every eight otherwise.
//! - *Timers* is whatever a controller says falls due at a moment: a moderation
//!   interval ending, a message held back by a mask looked at again, a copy
//!   that waited for the controller written, a command of the layer's own that
//!   took too long.
//! - *Watchdog* is the slow look at what nothing tells the layer of: the
//!   function's configuration space, and a controller that halted by itself.
//! - *Emit* serves the endpoints the layer emulates: the reports they owe the
//!   guest, at most every millisecond, from the moment a controller says one
//!   has something to send.
//!
//! # Invariants
//!
//! - Nothing demanded means nothing due and no moment to wake at.
//! - A duty that fell due while the clock was not looked at runs once, not once
//!   for every period missed: the next is a period after it ran.

mod scheduler;

use bitflags::bitflags;

pub(crate) use self::scheduler::probe;
pub use self::scheduler::{Host, Scheduler, Ticked};
use crate::controller::Nanos;

/// How often events are swept while the last few sweeps found some.
const BUSY_SWEEP: Nanos = 1_000_000;

/// How often events are swept while the last few sweeps found none.
const QUIET_SWEEP: Nanos = 8_000_000;

/// How often the endpoints the layer emulates are served while any has work.
const EMIT_PERIOD: Nanos = 1_000_000;

/// How often the watchdog looks.
const WATCHDOG_PERIOD: Nanos = 100_000_000;

/// How many sweeps after one that found events are still taken to be busy.
const BUSY_SWEEPS: u8 = 4;

bitflags! {
    /// What a controller is asked to do when time passes.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Duties: u8 {
        /// Move the events of every shadow ring to its guest ring.
        const SWEEP = 1;
        /// Do what the controller's own moments call for.
        const TIMERS = 2;
        /// Look at what nothing tells the layer of.
        const WATCHDOG = 4;
        /// Serve the endpoints the layer emulates: send the guest the reports
        /// they owe it.
        const EMIT = 8;
    }
}

/// What a controller stands in need of, as of one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Standing {
    /// Some interrupter's events wait for a sweep, no interrupt of the
    /// guest's being there to fetch them.
    pub sweep: bool,
    /// The controller is in a phase that has to be looked at: its
    /// configuration space, and whether it halted.
    pub watch: bool,
    /// The first moment the controller has something to do at by itself.
    pub timers: Option<Nanos>,
    /// The first moment an endpoint the layer emulates has a report to send:
    /// movement or a button to report, or a report to repeat.
    pub emit: Option<Nanos>,
}

impl Standing {
    /// What two controllers stand in need of together.
    #[must_use]
    pub fn with(self, other: Self) -> Self {
        Self {
            sweep: self.sweep || other.sweep,
            watch: self.watch || other.watch,
            timers: self.timers.into_iter().chain(other.timers).min(),
            emit: self.emit.into_iter().chain(other.emit).min(),
        }
    }
}

/// What a controller did when it was ticked, and what it stands in need of
/// now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Whether events moved between the rings meanwhile.
    pub moved: bool,
    /// What it stands in need of now.
    pub standing: Standing,
}

/// When each duty last ran, and how busy the sweeps have been.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cadence {
    /// When events were last swept.
    swept: Option<Nanos>,
    /// When the watchdog last looked.
    watched: Option<Nanos>,
    /// When the emulated endpoints were last served.
    emitted: Option<Nanos>,
    /// How many more sweeps are taken to be busy.
    busy: u8,
}

impl Cadence {
    /// The duties due at `now`, given what the controllers stand in need of.
    #[must_use]
    pub fn due(&self, now: Nanos, standing: Standing) -> Duties {
        let mut duties = Duties::empty();
        duties.set(Duties::SWEEP, standing.sweep && self.sweep_at(now) <= now);
        duties.set(
            Duties::TIMERS,
            standing.timers.is_some_and(|moment| moment <= now),
        );
        duties.set(
            Duties::WATCHDOG,
            standing.watch && later(self.watched, WATCHDOG_PERIOD, now) <= now,
        );
        duties.set(
            Duties::EMIT,
            standing.emit.is_some_and(|moment| moment <= now)
                && later(self.emitted, EMIT_PERIOD, now) <= now,
        );
        duties
    }

    /// The first moment after `now` that anything is due, or `None` while
    /// nothing is demanded. A moment at or before `now` is due already.
    #[must_use]
    pub fn next(&self, now: Nanos, standing: Standing) -> Option<Nanos> {
        [
            standing.sweep.then(|| self.sweep_at(now)),
            standing.timers,
            standing
                .watch
                .then(|| later(self.watched, WATCHDOG_PERIOD, now)),
            standing
                .emit
                .map(|moment| moment.max(later(self.emitted, EMIT_PERIOD, now))),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// `duties` ran at `now`, and `moved` says whether events moved.
    pub fn ran(&mut self, now: Nanos, duties: Duties, moved: bool) {
        if duties.contains(Duties::SWEEP) {
            self.swept = Some(now);
            self.busy = if moved {
                BUSY_SWEEPS
            } else {
                self.busy.saturating_sub(1)
            };
        }
        if duties.contains(Duties::WATCHDOG) {
            self.watched = Some(now);
        }
        if duties.contains(Duties::EMIT) {
            self.emitted = Some(now);
        }
    }

    /// When events are next swept, if they are to be.
    fn sweep_at(&self, now: Nanos) -> Nanos {
        let period = if self.busy > 0 {
            BUSY_SWEEP
        } else {
            QUIET_SWEEP
        };
        later(self.swept, period, now)
    }
}

/// A `period` after `last`, or `now` if it never was.
fn later(last: Option<Nanos>, period: Nanos, now: Nanos) -> Nanos {
    last.map_or(now, |last| last.saturating_add(period))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Nanos = 1_000_000;

    fn polling() -> Standing {
        Standing {
            sweep: true,
            ..Standing::default()
        }
    }

    #[test]
    fn nothing_demanded_is_nothing_due_and_no_moment() {
        let cadence = Cadence::default();
        for now in [0, 1, 50 * MS, u64::MAX] {
            assert_eq!(cadence.due(now, Standing::default()), Duties::empty());
            assert_eq!(cadence.next(now, Standing::default()), None);
        }
    }

    #[test]
    fn a_duty_never_run_is_due_at_once() {
        let cadence = Cadence::default();
        let standing = Standing {
            sweep: true,
            watch: true,
            timers: None,
            emit: Some(7),
        };
        assert_eq!(
            cadence.due(7, standing),
            Duties::SWEEP | Duties::WATCHDOG | Duties::EMIT
        );
        assert_eq!(cadence.next(7, standing), Some(7));
    }

    #[test]
    fn a_quiet_sweep_waits_eight_milliseconds() {
        let mut cadence = Cadence::default();
        cadence.ran(10 * MS, Duties::SWEEP, false);
        assert_eq!(cadence.due(17 * MS, polling()), Duties::empty());
        assert_eq!(cadence.next(17 * MS, polling()), Some(18 * MS));
        assert_eq!(cadence.due(18 * MS, polling()), Duties::SWEEP);
    }

    #[test]
    fn a_busy_sweep_waits_one_and_four_quiet_ones_end_it() {
        let mut cadence = Cadence::default();
        let mut now = 0;
        cadence.ran(now, Duties::SWEEP, true);
        for _ in 0..BUSY_SWEEPS {
            assert_eq!(cadence.next(now, polling()), Some(now + MS));
            now += MS;
            assert_eq!(cadence.due(now, polling()), Duties::SWEEP);
            cadence.ran(now, Duties::SWEEP, false);
        }
        assert_eq!(cadence.next(now, polling()), Some(now + 8 * MS));
    }

    #[test]
    fn events_found_again_make_it_busy_again() {
        let mut cadence = Cadence::default();
        for _ in 0..8 {
            cadence.ran(0, Duties::SWEEP, false);
        }
        cadence.ran(0, Duties::SWEEP, true);
        assert_eq!(cadence.next(0, polling()), Some(MS));
    }

    #[test]
    fn a_long_exit_costs_one_run_not_a_storm() {
        let mut cadence = Cadence::default();
        cadence.ran(0, Duties::all(), false);
        let standing = Standing {
            sweep: true,
            watch: true,
            timers: None,
            emit: Some(0),
        };
        let now = 10_000 * MS;
        let duties = cadence.due(now, standing);
        assert_eq!(duties, Duties::SWEEP | Duties::WATCHDOG | Duties::EMIT);
        cadence.ran(now, duties, false);
        assert_eq!(cadence.due(now, standing), Duties::empty());
        assert_eq!(cadence.next(now, standing), Some(now + MS));
    }

    #[test]
    fn the_watchdog_looks_every_hundred_milliseconds() {
        let mut cadence = Cadence::default();
        let standing = Standing {
            watch: true,
            ..Standing::default()
        };
        cadence.ran(0, Duties::WATCHDOG, false);
        assert_eq!(cadence.due(99 * MS, standing), Duties::empty());
        assert_eq!(cadence.next(0, standing), Some(100 * MS));
        assert_eq!(cadence.due(100 * MS, standing), Duties::WATCHDOG);
    }

    #[test]
    fn timers_are_due_at_their_moment_whoever_else_is_not() {
        let cadence = Cadence::default();
        let standing = Standing {
            timers: Some(5 * MS),
            ..Standing::default()
        };
        assert_eq!(cadence.due(4 * MS, standing), Duties::empty());
        assert_eq!(cadence.next(4 * MS, standing), Some(5 * MS));
        assert_eq!(cadence.due(5 * MS, standing), Duties::TIMERS);
    }

    #[test]
    fn emulated_endpoints_are_served_at_most_every_millisecond_from_their_moment() {
        let mut cadence = Cadence::default();
        let busy = Standing {
            emit: Some(0),
            ..Standing::default()
        };
        cadence.ran(3 * MS, Duties::EMIT, false);
        assert_eq!(cadence.due(3 * MS, busy), Duties::empty());
        assert_eq!(cadence.next(3 * MS, busy), Some(4 * MS));
        assert_eq!(cadence.due(4 * MS, busy), Duties::EMIT);
        // A report to repeat later is served at its moment, not before.
        let later = Standing {
            emit: Some(9 * MS),
            ..Standing::default()
        };
        assert_eq!(cadence.due(4 * MS, later), Duties::empty());
        assert_eq!(cadence.next(4 * MS, later), Some(9 * MS));
        assert_eq!(cadence.due(9 * MS, later), Duties::EMIT);
        assert_eq!(cadence.next(4 * MS, Standing::default()), None);
    }

    #[test]
    fn the_next_moment_is_the_earliest_demanded() {
        let mut cadence = Cadence::default();
        cadence.ran(0, Duties::all(), false);
        let standing = Standing {
            sweep: true,
            watch: true,
            timers: Some(50 * MS),
            emit: None,
        };
        assert_eq!(cadence.next(0, standing), Some(8 * MS));
        let emitting = Standing {
            emit: Some(0),
            ..standing
        };
        assert_eq!(cadence.next(0, emitting), Some(MS));
        let standing = Standing {
            sweep: false,
            ..standing
        };
        assert_eq!(cadence.next(0, standing), Some(50 * MS));
    }

    #[test]
    fn standings_combine_by_union_and_earliest() {
        let first = Standing {
            sweep: true,
            watch: false,
            timers: Some(9),
            emit: None,
        };
        let second = Standing {
            sweep: false,
            watch: true,
            timers: Some(4),
            emit: Some(6),
        };
        assert_eq!(
            first.with(second),
            Standing {
                sweep: true,
                watch: true,
                timers: Some(4),
                emit: Some(6),
            }
        );
        assert_eq!(Standing::default().with(first), first);
    }

    mod props {
        use proptest::prelude::*;

        use super::*;

        proptest! {
            /// Whatever the history, a duty is due exactly when its moment
            /// has come, the next moment is never past what is due, and once
            /// a due duty ran nothing is due at that moment again.
            #[test]
            fn due_and_next_agree(
                runs in proptest::collection::vec((0..1000_u64, 0..16_u8, any::<bool>()), 0..12),
                sweep in any::<bool>(),
                watch in any::<bool>(),
                timers in proptest::option::of(0..2000_u64),
                emit in proptest::option::of(0..2000_u64),
                ahead in 0..2000_u64,
            ) {
                let mut cadence = Cadence::default();
                let mut clock = 0;
                for (step, bits, moved) in runs {
                    clock += step * MS;
                    cadence.ran(clock, Duties::from_bits_truncate(bits), moved);
                }
                let standing = Standing {
                    sweep,
                    watch,
                    timers: timers.map(|at| at * MS),
                    emit: emit.map(|at| at * MS),
                };
                let now = clock + ahead * MS;
                let duties = cadence.due(now, standing);
                let next = cadence.next(now, standing);
                prop_assert_eq!(
                    next.is_some(),
                    sweep || watch || timers.is_some() || emit.is_some()
                );
                if !duties.is_empty() {
                    prop_assert!(next.is_some_and(|next| next <= now));
                }
                if let Some(next) = next && next <= now {
                    prop_assert!(!duties.is_empty());
                }
                cadence.ran(now, duties, false);
                let after = cadence.due(now, standing);
                prop_assert_eq!(after.difference(Duties::TIMERS), Duties::empty());
            }
        }
    }
}
