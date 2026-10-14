//! Which interrupters can have raised an interrupt that arrived at a
//! processor on a vector.
//!
//! Every interrupter of every controller whose MSI-X entry is unmasked has a
//! route: the vector its message names, and the processor it lands on. An
//! arrival is looked up by `(processor, vector)`: one load of the vector's word
//! says whether it can be a controller's at all, which is the answer for
//! nearly every interrupt of every other device.
//!
//! The first [`FAST`] routes sit in slots read without a lock, and a vector's
//! word names the slots that carry it. Further routes are kept apart, and a
//! vector one of them names has the top bit set: a reader then looks at them
//! under the lock, without waiting for it.

use alloc::{boxed::Box, vec::Vec};
use core::sync::atomic::{AtomicU64, Ordering};

use bitfield_struct::bitfield;

use super::message::{Message, Reach, Roster};
use crate::lock::IrqLock;

/// Routes kept where a reader needs no lock.
pub const FAST: usize = 63;

/// The bit of a vector's word that says a route kept apart names it.
const OVERFLOW: usize = FAST;

/// Routes the answer to one lookup holds.
const MATCHES: usize = 64;

/// A route as the lock-free slots hold it.
#[bitfield(u64)]
#[derive(PartialEq, Eq)]
struct Slot {
    /// Whether the slot holds a route.
    valid: bool,
    /// Whether the route is confirmed.
    confirmed: bool,
    /// Whether the route lands on any processor.
    anywhere: bool,
    /// The vector.
    #[bits(8)]
    vector: u8,
    /// The processor it lands on, unless anywhere.
    #[bits(16)]
    cpu: u16,
    /// The controller.
    #[bits(16)]
    controller: u16,
    /// The interrupter.
    #[bits(16)]
    interrupter: u16,
    /// Unused.
    #[bits(5)]
    __: u8,
}

impl Slot {
    /// Whether the route is the one of `interrupter` of `controller`.
    fn is(self, controller: u16, interrupter: u16) -> bool {
        self.valid() && self.controller() == controller && self.interrupter() == interrupter
    }

    /// Whether an interrupt on `vector` at `cpu` can be this route's.
    fn matches(self, cpu: u16, vector: u8) -> bool {
        self.valid() && self.vector() == vector && (self.anywhere() || self.cpu() == cpu)
    }

    /// The route.
    fn route(self) -> Route {
        Route {
            controller: self.controller(),
            interrupter: self.interrupter(),
            confirmed: self.confirmed(),
        }
    }
}

/// An interrupter that can have raised an interrupt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Route {
    /// The controller, by the number it was bound with.
    pub controller: u16,
    /// The interrupter.
    pub interrupter: u16,
    /// Whether its message provably names the processor the interrupt arrived
    /// at.
    pub confirmed: bool,
}

/// What a lookup found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Matches {
    /// The interrupters that can have raised the interrupt.
    pub routes: heapless::Vec<Route, MATCHES>,
    /// Whether there may be more than `routes` holds: the routes kept apart
    /// could not be read, or there were too many.
    pub unknown: bool,
}

/// Whether bit `bit` of `word` is set.
fn has(word: u64, bit: usize) -> bool {
    u32::try_from(bit)
        .ok()
        .and_then(|bit| 1_u64.checked_shl(bit))
        .is_some_and(|bit| word / bit % 2 == 1)
}

/// The word with only bit `bit` set.
fn only(bit: usize) -> u64 {
    u32::try_from(bit)
        .ok()
        .and_then(|bit| 1_u64.checked_shl(bit))
        .unwrap_or(0)
}

/// Every route of every controller.
pub struct Routes {
    /// For each vector, the slots whose route names it.
    vectors: [AtomicU64; 256],
    /// The routes read without a lock.
    slots: [AtomicU64; FAST],
    /// Every route, by position: the first [`FAST`] are the slots'.
    writer: IrqLock<Vec<Slot>>,
    /// The machine's processors.
    roster: Box<dyn Roster>,
}

impl core::fmt::Debug for Routes {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_struct("Routes").finish_non_exhaustive()
    }
}

impl Routes {
    /// No routes, on a machine whose processors are `roster`'s.
    #[must_use]
    pub fn new(roster: Box<dyn Roster>) -> Self {
        Self {
            vectors: [const { AtomicU64::new(0) }; 256],
            slots: [const { AtomicU64::new(0) }; FAST],
            writer: IrqLock::new(Vec::new()),
            roster,
        }
    }

    /// Makes the route of `interrupter` of `controller` what `message` says,
    /// or none if it is `None` or no interrupt: an entry that is masked has
    /// none.
    pub fn program(&self, controller: u16, interrupter: u16, message: Option<Message>) {
        let target = message.and_then(|message| message.target(&*self.roster));
        let mut routes = self.writer.lock();
        if let Some(position) = routes
            .iter()
            .position(|route| route.is(controller, interrupter))
        {
            self.withdraw(&mut routes, position);
        }
        let Some(target) = target else {
            return;
        };
        let (anywhere, cpu) = match target.reach {
            Reach::Cpu(cpu) => (false, cpu),
            Reach::Anywhere => (true, 0),
        };
        let route = Slot::new()
            .with_valid(true)
            .with_confirmed(target.confirmed)
            .with_anywhere(anywhere)
            .with_vector(target.vector)
            .with_cpu(cpu)
            .with_controller(controller)
            .with_interrupter(interrupter);
        let position = routes
            .iter()
            .position(|route| !route.valid())
            .unwrap_or(routes.len());
        if position == routes.len() {
            routes.push(route);
        } else if let Some(entry) = routes.get_mut(position) {
            *entry = route;
        }
        let vector = &self.vectors[usize::from(target.vector)];
        if let Some(slot) = self.slots.get(position) {
            slot.store(route.into_bits(), Ordering::Release);
            vector.fetch_or(only(position), Ordering::Release);
        } else {
            vector.fetch_or(only(OVERFLOW), Ordering::Release);
        }
    }

    /// Removes every route of `controller`.
    pub fn withdraw_controller(&self, controller: u16) {
        let mut routes = self.writer.lock();
        for position in 0..routes.len() {
            if routes
                .get(position)
                .is_some_and(|route| route.valid() && route.controller() == controller)
            {
                self.withdraw(&mut routes, position);
            }
        }
    }

    /// Removes the route at `position`: the vector stops naming it before the
    /// route goes.
    fn withdraw(&self, routes: &mut [Slot], position: usize) {
        let Some(route) = routes.get(position).copied() else {
            return;
        };
        let vector = &self.vectors[usize::from(route.vector())];
        if let Some(slot) = self.slots.get(position) {
            vector.fetch_and(!only(position), Ordering::Release);
            slot.store(0, Ordering::Release);
        }
        if let Some(entry) = routes.get_mut(position) {
            *entry = Slot::new();
        }
        if position >= FAST
            && !routes
                .iter()
                .skip(FAST)
                .any(|other| other.valid() && other.vector() == route.vector())
        {
            vector.fetch_and(!only(OVERFLOW), Ordering::Release);
        }
    }

    /// The interrupters that can have raised an interrupt that arrived at
    /// `cpu` on `vector`. Never waits.
    #[must_use]
    pub fn matching(&self, cpu: u16, vector: u8) -> Matches {
        let mut found = Matches::default();
        let word = self.vectors[usize::from(vector)].load(Ordering::Acquire);
        if word == 0 {
            return found;
        }
        for (position, slot) in self.slots.iter().enumerate() {
            if !has(word, position) {
                continue;
            }
            let route = Slot::from_bits(slot.load(Ordering::Acquire));
            if route.matches(cpu, vector) && found.routes.push(route.route()).is_err() {
                found.unknown = true;
            }
        }
        if has(word, OVERFLOW) {
            match self.writer.try_lock() {
                Some(routes) => {
                    for route in routes.iter().skip(FAST) {
                        if route.matches(cpu, vector) && found.routes.push(route.route()).is_err() {
                            found.unknown = true;
                        }
                    }
                }
                None => found.unknown = true,
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use alloc::{boxed::Box, vec::Vec};
    use std::collections::BTreeMap;

    use proptest::prelude::*;

    use super::{FAST, Route, Routes};
    use crate::interrupt::message::{
        Message, Reach, Target,
        tests::{Four, physical},
    };

    /// What a lookup answers, as a sorted list.
    fn found(routes: &Routes, cpu: u16, vector: u8) -> Vec<Route> {
        let matches = routes.matching(cpu, vector);
        assert!(!matches.unknown);
        let mut list = matches.routes.to_vec();
        list.sort();
        list
    }

    #[test]
    fn a_vector_nothing_names_matches_nothing() {
        let routes = Routes::new(Box::new(Four));
        assert_eq!(found(&routes, 0, 0x41), []);
        routes.program(0, 0, Some(physical(1, 0x41)));
        assert_eq!(found(&routes, 0, 0x41), []);
        assert_eq!(found(&routes, 1, 0x42), []);
    }

    #[test]
    fn a_confirmed_route_matches_its_processor_alone() {
        let routes = Routes::new(Box::new(Four));
        routes.program(3, 2, Some(physical(1, 0x41)));
        assert_eq!(
            found(&routes, 1, 0x41),
            [Route {
                controller: 3,
                interrupter: 2,
                confirmed: true
            }]
        );
        assert_eq!(found(&routes, 0, 0x41), []);
    }

    #[test]
    fn a_route_that_may_land_anywhere_matches_every_processor_unconfirmed() {
        let routes = Routes::new(Box::new(Four));
        routes.program(0, 0, Some(physical(0xFF, 0x41)));
        for cpu in 0..4 {
            assert_eq!(
                found(&routes, cpu, 0x41),
                [Route {
                    controller: 0,
                    interrupter: 0,
                    confirmed: false
                }]
            );
        }
    }

    #[test]
    fn two_interrupters_on_one_vector_and_processor_are_both_candidates() {
        let routes = Routes::new(Box::new(Four));
        routes.program(0, 0, Some(physical(2, 0x50)));
        routes.program(1, 5, Some(physical(2, 0x50)));
        assert_eq!(found(&routes, 2, 0x50).len(), 2);
    }

    #[test]
    fn reprogramming_moves_a_route_and_masking_removes_it() {
        let routes = Routes::new(Box::new(Four));
        routes.program(0, 0, Some(physical(2, 0x50)));
        routes.program(0, 0, Some(physical(3, 0x51)));
        assert_eq!(found(&routes, 2, 0x50), []);
        assert_eq!(found(&routes, 3, 0x51).len(), 1);
        routes.program(0, 0, None);
        assert_eq!(found(&routes, 3, 0x51), []);
        // A message that is no interrupt is no route either.
        routes.program(0, 0, Some(physical(3, 0x05)));
        assert_eq!(found(&routes, 3, 0x05), []);
    }

    #[test]
    fn a_controller_withdrawn_leaves_the_others() {
        let routes = Routes::new(Box::new(Four));
        for interrupter in 0..4 {
            routes.program(0, interrupter, Some(physical(1, 0x60)));
            routes.program(1, interrupter, Some(physical(1, 0x60)));
        }
        routes.withdraw_controller(0);
        let list = found(&routes, 1, 0x60);
        assert_eq!(list.len(), 4);
        assert!(list.iter().all(|route| route.controller == 1));
    }

    #[test]
    fn routes_beyond_the_slots_are_found_and_forgotten() {
        let routes = Routes::new(Box::new(Four));
        let count = u16::try_from(FAST + 1).expect("a small number");
        for interrupter in 0..count {
            routes.program(0, interrupter, Some(physical(1, 0x70)));
        }
        assert_eq!(found(&routes, 1, 0x70).len(), FAST + 1);
        for interrupter in 0..count {
            routes.program(0, interrupter, None);
        }
        assert_eq!(found(&routes, 1, 0x70), []);
        assert_eq!(
            routes.vectors[0x70].load(core::sync::atomic::Ordering::Relaxed),
            0
        );
    }

    #[test]
    fn more_routes_than_a_lookup_holds_are_reported_as_unknown() {
        let routes = Routes::new(Box::new(Four));
        for interrupter in 0..70 {
            routes.program(0, interrupter, Some(physical(1, 0x70)));
        }
        let matches = routes.matching(1, 0x70);
        assert!(matches.unknown);
        assert_eq!(matches.routes.len(), FAST + 1);
    }

    proptest! {
        /// After any sequence of programming, a lookup answers what scanning
        /// every live entry does.
        #[test]
        fn a_lookup_equals_a_scan_of_the_live_entries(
            steps in proptest::collection::vec(
                (0_u16..20, 0_u16..8, proptest::option::of((0_u8..6, 0_u8..4, 0_u8..3))),
                1..400,
            ),
            queries in proptest::collection::vec((0_u16..5, 0_u8..4), 1..8),
        ) {
            let routes = Routes::new(Box::new(Four));
            let mut live: BTreeMap<(u16, u16), Target> = BTreeMap::new();
            for (controller, interrupter, entry) in steps {
                let message = entry.map(|(vector, destination, style)| match style {
                    0 => physical(destination, 0x20 + vector),
                    1 => physical(0xFF, 0x20 + vector),
                    _ => Message {
                        address: 0xFEE0_0004 + u64::from(destination) * 0x1000,
                        data: u32::from(0x20 + vector),
                    },
                });
                routes.program(controller, interrupter, message);
                match message.and_then(|message| message.target(&Four)) {
                    Some(target) => { live.insert((controller, interrupter), target); }
                    None => { live.remove(&(controller, interrupter)); }
                }
            }
            for (cpu, vector) in queries {
                let vector = 0x20 + vector;
                let mut expected: Vec<Route> = live
                    .iter()
                    .filter(|(_, target)| {
                        target.vector == vector
                            && match target.reach {
                                Reach::Anywhere => true,
                                Reach::Cpu(owner) => owner == cpu,
                            }
                    })
                    .map(|(&(controller, interrupter), target)| Route {
                        controller,
                        interrupter,
                        confirmed: target.confirmed,
                    })
                    .collect();
                expected.sort();
                prop_assert_eq!(found(&routes, cpu, vector), expected);
            }
        }
    }
}
