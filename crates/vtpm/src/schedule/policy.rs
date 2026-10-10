//! What the scheduler decides, as functions of values: how long its stretches
//! last, whether a slice goes on, what the duty tick does, and which
//! processor is asked to take the work next.
//!
//! Nothing here reads a clock or a processor. The runtime around it gathers
//! the facts and acts on the answers, so every answer can be checked against
//! every input it can be given.

/// How long work may wait, untouched, before a processor of the guest is made
/// to give time to it.
pub(super) const STARVE_MICROS: u64 = 1_000;

/// How long a forced slice may last at most, and how long a processor that
/// gave one runs its guest before it can be asked for another. Equal, so no
/// processor gives the TPM more than half of its time.
pub(super) const FORCED_MICROS: u64 = 2_000;

/// How long a guest's `MWAIT` is spent running the TPM before it completes:
/// the latest a write to the line it monitors is noticed.
pub(super) const WAIT_MICROS: u64 = 100;

/// How often the processor carrying the duty tick looks for work that has
/// waited too long, while there is work at all.
pub(super) const POLL_MICROS: u64 = 1_000;

/// Microseconds in a second.
const MICROS_PER_SECOND: u128 = 1_000_000;

/// The stretches above in ticks of a time-stamp counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Times {
    /// [`STARVE_MICROS`].
    pub(super) starve: u64,
    /// [`FORCED_MICROS`].
    pub(super) forced: u64,
    /// [`WAIT_MICROS`].
    pub(super) wait: u64,
    /// [`POLL_MICROS`].
    pub(super) poll: u64,
}

impl Times {
    /// The stretches for a counter running at `hz`.
    pub(super) const fn at(hz: u64) -> Self {
        Self {
            starve: ticks(STARVE_MICROS, hz),
            forced: ticks(FORCED_MICROS, hz),
            wait: ticks(WAIT_MICROS, hz),
            poll: ticks(POLL_MICROS, hz),
        }
    }
}

/// `micros` in ticks of a counter running at `hz`, rounded up, so that no
/// stretch is ever shorter than it says — and at least one tick, so that none
/// is over before it begins. Saturates where the product does not fit.
const fn ticks(micros: u64, hz: u64) -> u64 {
    let product = (micros as u128 * hz as u128).div_ceil(MICROS_PER_SECOND);
    if product == 0 {
        1
    } else if product > u64::MAX as u128 {
        u64::MAX
    } else {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the branch above caught every value too wide for the target"
        )]
        let ticks = product as u64;
        ticks
    }
}

/// What a slice is spent on, which decides what ends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// A halt of the guest's: the processor is the TPM's until the guest has
    /// something to be woken for, however long that is.
    Halt,
    /// An `MWAIT` of the guest's: the processor is the TPM's for a quantum,
    /// or until anything arrives for the guest.
    Wait,
    /// Time taken from a guest that did not offer it, because the work
    /// waited too long: bounded, and ended by anything another processor of
    /// the guest is waiting on.
    Forced,
}

/// What may have happened for the guest since its slice began.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Signals {
    /// A message that asks for the processor back arrived: an interrupt
    /// another processor of the guest sent, a non-maskable interrupt, an INIT
    /// or a start-up message.
    pub(super) summoned: bool,
    /// Anything at all arrived in the guest's controller.
    pub(super) arrived: bool,
    /// The guest has something to be woken from a halt for.
    pub(super) wakeable: bool,
}

/// Whether a slice of `kind` goes on, its time `expired` or not, given what
/// has happened for the guest since it began.
pub(super) const fn go_on(kind: Kind, expired: bool, signals: Signals) -> bool {
    match kind {
        // The guest asked to sleep: only what would wake it ends the slice.
        Kind::Halt => !signals.wakeable,
        // A wait ends on any arrival, which may be the write it is watching
        // for in another form, and its quantum bounds the rest.
        Kind::Wait => !expired && !signals.arrived && !signals.summoned,
        // A device's or the timer's interrupt is taken when the guest runs
        // again; what another processor waits on is not left waiting.
        Kind::Forced => !expired && !signals.summoned,
    }
}

/// The work, as the duty tick sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Work {
    /// None.
    Idle,
    /// Some, untouched since the moment given.
    Pending {
        /// When it was last left waiting: posted, or the last slice that
        /// served it ended.
        since: u64,
    },
    /// Some, and a processor is running the TPM for it.
    Running,
}

/// What the duty tick does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tick {
    /// There is no work: the tick is not armed again.
    Lapse,
    /// There is work: the tick is armed again, and where the work has waited
    /// too long a processor is found for it now.
    Again {
        /// Whether the work has waited too long.
        starving: bool,
    },
}

/// What the duty tick does at `now` with `work`, which starves once it has
/// waited `starve` ticks, on a processor `polling` the TPM's interface or
/// not.
///
/// A tick that polls never lapses: the interface is answered for as long as
/// the machine runs.
pub(super) const fn tick(work: Work, now: u64, starve: u64, polling: bool) -> Tick {
    match work {
        Work::Idle if polling => Tick::Again { starving: false },
        Work::Idle => Tick::Lapse,
        Work::Running => Tick::Again { starving: false },
        Work::Pending { since } => Tick::Again {
            starving: now.saturating_sub(since) >= starve,
        },
    }
}

/// Where a processor stands, as far as being given the work goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Standing {
    /// Not running the guest: not started, held, or gone.
    Absent,
    /// Running the guest.
    Guest {
        /// When its last forced slice ended, or zero if it never gave one.
        rested: u64,
    },
    /// Halted, because its guest is.
    Parked,
}

/// Who is asked to take the work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pick {
    /// The processor at this position is woken: it is parked, and runs the
    /// TPM in its guest's idle time.
    Wake(usize),
    /// The processor at this position gives the TPM a forced slice of its
    /// guest's time.
    Force(usize),
}

/// Who among `count` processors, standing as `standing` says, takes the work
/// at `now`, looking from the one after position `after` round to it again,
/// with `skip` never chosen.
///
/// A parked processor first, because its time is the guest's to give and the
/// guest gave it. Otherwise one running its guest that has run it for `guard`
/// ticks since its last forced slice, which keeps any one processor's guest
/// from losing more than half its time however few processors it has.
/// Otherwise nobody: the work waits for a guard to expire or a processor to
/// park.
pub(super) fn pick(
    count: usize,
    standing: impl Fn(usize) -> Standing,
    after: usize,
    skip: Option<usize>,
    now: u64,
    guard: u64,
) -> Option<Pick> {
    let order = || {
        (1..=count)
            .map(move |step| (after + step) % count)
            .filter(move |&position| Some(position) != skip)
    };
    order()
        .find(|&position| standing(position) == Standing::Parked)
        .map(Pick::Wake)
        .or_else(|| {
            order()
                .find(|&position| match standing(position) {
                    Standing::Guest { rested } => now.saturating_sub(rested) >= guard,
                    Standing::Absent | Standing::Parked => false,
                })
                .map(Pick::Force)
        })
}

#[cfg(test)]
mod tests {
    //! Every decision against every input it distinguishes.

    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn stretches_round_up_and_never_vanish() {
        assert_eq!(ticks(1_000, 1_000_000_000), 1_000_000);
        assert_eq!(ticks(1, 1_500_000), 2, "1.5 ticks round up");
        assert_eq!(ticks(1, 1), 1, "a fraction of a tick is a tick");
        assert_eq!(ticks(0, 3_000_000_000), 1, "nothing is still a tick");
        assert_eq!(ticks(u64::MAX, u64::MAX), u64::MAX);
        let times = Times::at(2_000_000_000);
        assert_eq!(
            times,
            Times {
                starve: 2_000_000,
                forced: 4_000_000,
                wait: 200_000,
                poll: 2_000_000,
            }
        );
    }

    #[test]
    fn a_slice_goes_on_only_while_nothing_ends_it() {
        for kind in [Kind::Halt, Kind::Wait, Kind::Forced] {
            for bits in 0..16_u8 {
                let expired = bits & 1 != 0;
                let signals = Signals {
                    summoned: bits & 2 != 0,
                    arrived: bits & 4 != 0,
                    wakeable: bits & 8 != 0,
                };
                let expected = match kind {
                    Kind::Halt => !signals.wakeable,
                    Kind::Wait => !(expired || signals.summoned || signals.arrived),
                    Kind::Forced => !(expired || signals.summoned),
                };
                assert_eq!(
                    go_on(kind, expired, signals),
                    expected,
                    "{kind:?}, expired {expired}, {signals:?}"
                );
            }
        }
    }

    #[test]
    fn a_halt_has_no_time_limit_and_a_forced_slice_ignores_devices() {
        assert!(go_on(Kind::Halt, true, Signals::default()));
        let device = Signals {
            arrived: true,
            ..Signals::default()
        };
        assert!(go_on(Kind::Forced, false, device));
        assert!(!go_on(Kind::Wait, false, device));
    }

    #[test]
    fn the_tick_lapses_without_work_and_finds_starving_work() {
        for polling in [false, true] {
            assert_eq!(
                tick(Work::Running, 100, 10, polling),
                Tick::Again { starving: false }
            );
            assert_eq!(
                tick(Work::Pending { since: 91 }, 100, 10, polling),
                Tick::Again { starving: false }
            );
            assert_eq!(
                tick(Work::Pending { since: 90 }, 100, 10, polling),
                Tick::Again { starving: true }
            );
            assert_eq!(
                tick(Work::Pending { since: 200 }, 100, 10, polling),
                Tick::Again { starving: false },
                "a moment read on another processor slightly ahead is no starvation"
            );
        }
        assert_eq!(tick(Work::Idle, 100, 10, false), Tick::Lapse);
        assert_eq!(
            tick(Work::Idle, 100, 10, true),
            Tick::Again { starving: false },
            "a tick polling the interface goes on without work"
        );
    }

    /// The standings of a machine, by position.
    fn machine(standings: &[Standing]) -> impl Fn(usize) -> Standing + '_ {
        |position| standings[position]
    }

    #[test]
    fn a_parked_processor_is_woken_before_any_guest_is_forced() {
        use Standing::{Absent, Guest, Parked};
        let standings = [Guest { rested: 0 }, Absent, Parked, Guest { rested: 0 }];
        assert_eq!(
            pick(4, machine(&standings), 0, None, 1_000, 10),
            Some(Pick::Wake(2))
        );
        assert_eq!(
            pick(4, machine(&standings), 2, Some(2), 1_000, 10),
            Some(Pick::Force(3)),
            "a skipped processor is not woken"
        );
    }

    #[test]
    fn forced_slices_go_round_from_the_cursor() {
        use Standing::Guest;
        let standings = [Guest { rested: 0 }; 4];
        let mut after = 0;
        let mut chosen = Vec::new();
        for _ in 0..5 {
            let Some(Pick::Force(position)) = pick(4, machine(&standings), after, None, 100, 10)
            else {
                panic!("a guest is forced");
            };
            chosen.push(position);
            after = position;
        }
        assert_eq!(chosen, [1, 2, 3, 0, 1]);
    }

    #[test]
    fn the_guard_keeps_a_processor_until_it_has_run_its_guest_as_long() {
        use Standing::{Absent, Guest};
        let rested = [Guest { rested: 95 }, Guest { rested: 90 }, Absent];
        assert_eq!(
            pick(3, machine(&rested), 2, None, 100, 10),
            Some(Pick::Force(1)),
            "only the processor whose guard expired"
        );
        assert_eq!(
            pick(3, machine(&rested), 2, Some(1), 100, 10),
            None,
            "nobody, with the one that could skipped"
        );
        assert_eq!(pick(3, machine(&rested), 0, None, 99, 10), None);
        let alone = [Guest { rested: 0 }];
        assert_eq!(
            pick(1, machine(&alone), 0, None, 5, 10),
            None,
            "one that never gave a slice is guarded from boot"
        );
        assert_eq!(
            pick(1, machine(&alone), 0, None, 10, 10),
            Some(Pick::Force(0)),
            "a lone processor is its own next victim"
        );
    }

    #[test]
    fn absent_processors_are_never_asked() {
        let standings = [Standing::Absent; 3];
        assert_eq!(pick(3, machine(&standings), 1, None, u64::MAX, 0), None);
        assert_eq!(pick(0, |_| Standing::Parked, 0, None, 0, 0), None);
    }
}
