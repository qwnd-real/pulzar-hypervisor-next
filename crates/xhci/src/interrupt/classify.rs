//! What becomes of an interrupt that arrived at a processor on a vector the
//! controllers' messages name.
//!
//! Every interrupter whose message can have raised it is looked at: its
//! controller reads the events it wrote, and says whether the guest is due an
//! interrupt now. If one is, the arrival is that interrupt and the guest has
//! it. If none is, the arrival was raised for events the guest is not to see
//! — or for events it is not due an interrupt for yet — and it is consumed,
//! provided every doubt is settled: that each interrupter is the one the
//! message names, that the controller did raise an interrupt since the layer
//! last looked, and that the function would write the message at all.

use super::route::Routes;
use crate::controller::Nanos;

/// What a controller found when an interrupt it may have raised arrived.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Arrival {
    /// The interrupter's events were moved and the guest is due an interrupt
    /// for them: this arrival is it, and the controller will not make another.
    pub carried: bool,
    /// The controller's lock was held, so the events were left to its holder.
    pub contended: bool,
    /// The controller's events are shadowed: only then is what the layer found
    /// the whole story.
    pub shadowed: bool,
}

/// An interrupter of a controller, as an arrival asks about it.
pub trait Candidate {
    /// Whether the controller raised an interrupt for interrupter
    /// `interrupter` since the layer last moved its events: its Event Handler
    /// Busy flag is set.
    fn asserted(&self, interrupter: u16) -> bool;

    /// Moves the events of interrupter `interrupter`, if the controller's lock
    /// is free, at `now`.
    fn arrive(&self, interrupter: u16, now: Nanos) -> Arrival;

    /// Whether the function would write the message of an unmasked entry now,
    /// read from its configuration space.
    fn gate_open(&self) -> bool;
}

/// The controllers, by the number their routes name them with.
pub trait Controllers {
    /// The controller numbered `id`.
    fn controller(&self, id: u16) -> Option<&dyn Candidate>;
}

/// What becomes of an arrival.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// No controller can have raised it: it is another device's.
    NotOurs,
    /// The guest has it.
    Forward,
    /// It was raised for events the guest is not due an interrupt for: it is
    /// consumed.
    Suppress,
}

/// What one interrupter that can have raised an arrival found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a separate fact the decision needs"
)]
pub struct Outcome {
    /// The arrival is the interrupt the guest is due.
    pub carried: bool,
    /// The controller's lock was held, so nothing was looked at.
    pub contended: bool,
    /// The route is confirmed and the controller's events are shadowed.
    pub trusted: bool,
    /// The controller had raised an interrupt.
    pub asserted: bool,
    /// The function would write the message.
    pub gate_open: bool,
}

/// What becomes of an arrival, given what every interrupter that can have
/// raised it found. `unknown` says there may be interrupters that were not
/// looked at.
///
/// A contended arrival is always forwarded: the controller's lock was held
/// by another processor, so the events were not moved and nothing has been
/// looked at — the arrival may be the interrupt the guest is due, and the
/// holder will raise it again only once it reaches a safe point. Forwarding
/// costs the guest one look at a ring that may be empty; suppressing one the
/// guest was owed costs it the interrupt the layer already consumed from the
/// controller, which no later event need remind it of.
#[must_use]
pub fn decide(outcomes: &[Outcome], unknown: bool) -> Verdict {
    if outcomes.is_empty() && !unknown {
        return Verdict::NotOurs;
    }
    let settled = |outcome: &Outcome| {
        !outcome.carried
            && !outcome.contended
            && outcome.trusted
            && outcome.asserted
            && outcome.gate_open
    };
    if !unknown && outcomes.iter().all(settled) {
        Verdict::Suppress
    } else {
        Verdict::Forward
    }
}

/// What becomes of an interrupt that arrived at `cpu` on `vector` at `now`,
/// after the events of every interrupter that can have raised it were moved.
///
/// Runs in the interrupt handler: it waits for nothing.
#[must_use]
pub fn classify(
    routes: &Routes,
    controllers: &dyn Controllers,
    cpu: u16,
    vector: u8,
    now: Nanos,
) -> Verdict {
    let matches = routes.matching(cpu, vector);
    let mut unknown = matches.unknown;
    let mut outcomes = heapless::Vec::<Outcome, 64>::new();
    for route in &matches.routes {
        let Some(controller) = controllers.controller(route.controller) else {
            unknown = true;
            continue;
        };
        // Before the events are moved, which clears the flag.
        let asserted = controller.asserted(route.interrupter);
        let arrival = controller.arrive(route.interrupter, now);
        let outcome = Outcome {
            carried: arrival.carried,
            contended: arrival.contended,
            trusted: route.confirmed && arrival.shadowed,
            asserted,
            gate_open: controller.gate_open(),
        };
        if outcomes.push(outcome).is_err() {
            unknown = true;
        }
    }
    decide(&outcomes, unknown)
}

#[cfg(test)]
mod tests {
    use alloc::{boxed::Box, vec, vec::Vec};
    use core::cell::RefCell;

    use proptest::prelude::*;

    use super::{Arrival, Candidate, Controllers, Outcome, Verdict, classify, decide};
    use crate::{
        controller::Nanos,
        interrupt::{
            message::tests::{Four, physical},
            route::Routes,
        },
    };

    /// All sixteen outcomes.
    fn outcomes() -> impl Iterator<Item = Outcome> {
        (0..32_u8).map(|bits| Outcome {
            carried: bits % 2 == 1,
            contended: bits / 2 % 2 == 1,
            trusted: bits / 4 % 2 == 1,
            asserted: bits / 8 % 2 == 1,
            gate_open: bits / 16 % 2 == 1,
        })
    }

    #[test]
    fn nothing_that_can_have_raised_an_arrival_is_not_ours() {
        assert_eq!(decide(&[], false), Verdict::NotOurs);
        // But something unseen might have.
        assert_eq!(decide(&[], true), Verdict::Forward);
    }

    #[test]
    fn an_arrival_is_consumed_only_when_every_doubt_is_settled() {
        let settled = Outcome {
            carried: false,
            contended: false,
            trusted: true,
            asserted: true,
            gate_open: true,
        };
        assert_eq!(decide(&[settled], false), Verdict::Suppress);
        assert_eq!(decide(&[settled, settled], false), Verdict::Suppress);
        assert_eq!(decide(&[settled], true), Verdict::Forward);
        for doubt in [
            Outcome {
                carried: true,
                ..settled
            },
            Outcome {
                contended: true,
                ..settled
            },
            Outcome {
                trusted: false,
                ..settled
            },
            Outcome {
                asserted: false,
                ..settled
            },
            Outcome {
                gate_open: false,
                ..settled
            },
        ] {
            assert_eq!(decide(&[doubt], false), Verdict::Forward, "{doubt:?}");
            assert_eq!(decide(&[settled, doubt], false), Verdict::Forward);
            assert_eq!(decide(&[doubt, settled], false), Verdict::Forward);
        }
    }

    #[test]
    fn every_pair_of_outcomes_is_decided_by_the_one_rule() {
        for first in outcomes() {
            for second in outcomes() {
                let expected = [first, second].iter().all(|outcome| {
                    !outcome.carried
                        && !outcome.contended
                        && outcome.trusted
                        && outcome.asserted
                        && outcome.gate_open
                });
                let verdict = decide(&[first, second], false);
                assert_eq!(
                    verdict == Verdict::Suppress,
                    expected,
                    "{first:?} {second:?}"
                );
                assert_ne!(verdict, Verdict::NotOurs);
            }
        }
    }

    /// A controller that says what it was told to, and what was asked of it.
    struct Fake {
        arrival: Arrival,
        asserted: bool,
        gate_open: bool,
        asked: RefCell<Vec<&'static str>>,
    }

    impl Fake {
        fn new(arrival: Arrival, asserted: bool, gate_open: bool) -> Self {
            Self {
                arrival,
                asserted,
                gate_open,
                asked: RefCell::new(Vec::new()),
            }
        }
    }

    impl Candidate for Fake {
        fn asserted(&self, _: u16) -> bool {
            self.asked.borrow_mut().push("asserted");
            self.asserted
        }

        fn arrive(&self, _: u16, _: Nanos) -> Arrival {
            self.asked.borrow_mut().push("arrive");
            self.arrival
        }

        fn gate_open(&self) -> bool {
            self.asked.borrow_mut().push("gate");
            self.gate_open
        }
    }

    struct Machine(Vec<Fake>);

    impl Controllers for Machine {
        fn controller(&self, id: u16) -> Option<&dyn Candidate> {
            self.0
                .get(usize::from(id))
                .map(|fake| fake as &dyn Candidate)
        }
    }

    const QUIET: Arrival = Arrival {
        carried: false,
        contended: false,
        shadowed: true,
    };

    #[test]
    fn a_vector_no_route_names_touches_no_controller() {
        let routes = Routes::new(Box::new(Four));
        routes.program(0, 0, Some(physical(1, 0x41)));
        let machine = Machine(vec![Fake::new(QUIET, true, true)]);
        assert_eq!(classify(&routes, &machine, 1, 0x42, 0), Verdict::NotOurs);
        assert_eq!(classify(&routes, &machine, 0, 0x41, 0), Verdict::NotOurs);
        assert!(machine.0[0].asked.borrow().is_empty());
    }

    #[test]
    fn the_flag_is_read_before_the_events_are_moved() {
        let routes = Routes::new(Box::new(Four));
        routes.program(0, 0, Some(physical(1, 0x41)));
        let machine = Machine(vec![Fake::new(QUIET, true, true)]);
        assert_eq!(classify(&routes, &machine, 1, 0x41, 0), Verdict::Suppress);
        assert_eq!(*machine.0[0].asked.borrow(), ["asserted", "arrive", "gate"]);
    }

    #[test]
    fn every_interrupter_that_can_have_raised_an_arrival_is_looked_at() {
        let routes = Routes::new(Box::new(Four));
        routes.program(0, 0, Some(physical(1, 0x41)));
        routes.program(1, 3, Some(physical(1, 0x41)));
        let carried = Arrival {
            carried: true,
            ..QUIET
        };
        let machine = Machine(vec![
            Fake::new(carried, true, true),
            Fake::new(QUIET, true, true),
        ]);
        assert_eq!(classify(&routes, &machine, 1, 0x41, 0), Verdict::Forward);
        for fake in &machine.0 {
            assert_eq!(*fake.asked.borrow(), ["asserted", "arrive", "gate"]);
        }
    }

    #[test]
    fn what_the_layer_cannot_vouch_for_is_forwarded() {
        let routes = Routes::new(Box::new(Four));
        routes.program(0, 0, Some(physical(1, 0x41)));
        let verdict = |arrival, asserted, gate_open| {
            let machine = Machine(vec![Fake::new(arrival, asserted, gate_open)]);
            classify(&routes, &machine, 1, 0x41, 0)
        };
        assert_eq!(verdict(QUIET, true, true), Verdict::Suppress);
        // The controller's events are not shadowed (it was handed back to the
        // guest), it raised nothing, or the function is masked.
        assert_eq!(
            verdict(
                Arrival {
                    shadowed: false,
                    ..QUIET
                },
                true,
                true
            ),
            Verdict::Forward
        );
        assert_eq!(verdict(QUIET, false, true), Verdict::Forward);
        assert_eq!(verdict(QUIET, true, false), Verdict::Forward);
        // A contended arrival is forwarded: the lock was held, so nothing
        // was looked at, and whoever holds it may be the only one that knows
        // whether the guest is due this interrupt.
        assert_eq!(
            verdict(
                Arrival {
                    contended: true,
                    ..QUIET
                },
                true,
                true
            ),
            Verdict::Forward
        );
    }

    #[test]
    fn an_unconfirmed_route_is_never_suppressed() {
        let routes = Routes::new(Box::new(Four));
        routes.program(0, 0, Some(physical(0xFF, 0x41)));
        let machine = Machine(vec![Fake::new(QUIET, true, true)]);
        assert_eq!(classify(&routes, &machine, 2, 0x41, 0), Verdict::Forward);
    }

    #[test]
    fn a_route_to_a_controller_that_is_gone_is_forwarded() {
        let routes = Routes::new(Box::new(Four));
        routes.program(5, 0, Some(physical(1, 0x41)));
        let machine = Machine(vec![]);
        assert_eq!(classify(&routes, &machine, 1, 0x41, 0), Verdict::Forward);
    }

    proptest! {
        /// An arrival is consumed only if every interrupter that can have
        /// raised it is settled, however many there are.
        #[test]
        fn a_consumed_arrival_has_every_candidate_settled(
            outcomes in proptest::collection::vec(
                (any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>()),
                0..6,
            ),
            unknown in any::<bool>(),
        ) {
            let outcomes: Vec<Outcome> = outcomes
                .into_iter()
                .map(|(carried, contended, trusted, asserted, gate_open)| Outcome {
                    carried,
                    contended,
                    trusted,
                    asserted,
                    gate_open,
                })
                .collect();
            if decide(&outcomes, unknown) == Verdict::Suppress {
                prop_assert!(!unknown && !outcomes.is_empty());
                for outcome in outcomes {
                    prop_assert!(!outcome.carried && !outcome.contended);
                    prop_assert!(outcome.trusted && outcome.asserted && outcome.gate_open);
                }
            }
        }
    }
}
