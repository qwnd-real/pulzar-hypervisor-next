//! The completions a guest's control transfers are to be reported with:
//! xHCI §4.10.1, §4.11.2.2 and §4.11.5.2.
//!
//! The layer reads the TRBs of a guest's Default Control Endpoint before the
//! controller executes them, and sees the Transfer Events they generate before
//! the guest does. A TRB with Interrupt On Completion set is completed by an
//! event naming it; an Event Data TRB with it set, by an event that names no
//! TRB but carries the guest's own Event Data. Both are expected here in ring
//! order, so that every event, the second kind included, can be traced back
//! to the TRB it completes.
//!
//! # Invariants
//!
//! - Expectations are fulfilled in the order they were made. An event that
//!   fulfils one also drops every older one: events of one transfer ring are
//!   generated in ring order, so a completion that was skipped — an Event Data
//!   TRB past a short packet, say (xHCI §4.10.1.1) — will not come later.

use heapless::Deque;

use crate::{Iova, layout::TransferEventTrb};

/// Completions a queue expects at once at most.
pub const EXPECTED: usize = 32;

/// A completion a TRB asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expect {
    /// An event naming the TRB at this address: a TRB with Interrupt On
    /// Completion set.
    Trb(Iova),
    /// An event carrying this Event Data: an Event Data TRB with Interrupt On
    /// Completion set (xHCI §6.4.4.2).
    Data(u64),
}

impl Expect {
    /// Whether `event` is the completion expected.
    fn matches(self, event: TransferEventTrb) -> bool {
        match self {
            Self::Trb(at) => !event.event_data() && event.trb_pointer() == at.as_u64(),
            Self::Data(data) => event.event_data() && event.trb_pointer() == data,
        }
    }
}

/// The completions expected of one transfer ring, oldest first, each with
/// the tag the layer gave it.
#[derive(Debug)]
pub struct Expected<T> {
    /// The expectations, oldest first.
    queue: Deque<(Expect, T), EXPECTED>,
}

impl<T> Default for Expected<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Expected<T> {
    /// No expectations.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            queue: Deque::new(),
        }
    }

    /// How many completions are expected.
    #[must_use]
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    /// Whether no completion is expected.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Expects `expect`, after every completion already expected.
    ///
    /// # Errors
    ///
    /// The expectation and its tag, if [`EXPECTED`] are expected already.
    pub fn push(&mut self, expect: Expect, tag: T) -> Result<(), (Expect, T)> {
        self.queue.push_back((expect, tag))
    }

    /// The tag of the oldest expectation `event` fulfils, if any. Every older
    /// one is dropped, as its completion will not come; an event that
    /// fulfils none, such as a short packet's on a TRB without Interrupt On
    /// Completion, changes nothing.
    pub fn fulfil(&mut self, event: TransferEventTrb) -> Option<T> {
        let position = self
            .queue
            .iter()
            .position(|&(expect, _)| expect.matches(event))?;
        for _ in 0..position {
            self.queue.pop_front();
        }
        self.queue.pop_front().map(|(_, tag)| tag)
    }

    /// Drops every expectation: the ring is read again from elsewhere, and
    /// nothing read before is to complete.
    pub fn clear(&mut self) {
        self.queue.clear();
    }
}

#[cfg(test)]
mod tests {
    //! The queue against a run of control transfers whose completions come
    //! in ring order, some skipped and others unexpected among them.

    use alloc::vec::Vec;

    use proptest::prelude::*;

    use super::{EXPECTED, Expect, Expected};
    use crate::{
        Iova,
        layout::{CompletionCode, TransferEventTrb, TrbView},
    };

    /// The event naming the TRB at `at`.
    fn naming(at: u64) -> TransferEventTrb {
        TransferEventTrb::typed()
            .with_trb_pointer(at)
            .with_completion_code(CompletionCode::Success.into())
    }

    /// The event carrying Event Data `data`.
    fn carrying(data: u64) -> TransferEventTrb {
        naming(data).with_event_data(true)
    }

    /// The event an expectation is fulfilled by.
    fn event_of(expect: Expect) -> TransferEventTrb {
        match expect {
            Expect::Trb(at) => naming(at.as_u64()),
            Expect::Data(data) => carrying(data),
        }
    }

    #[test]
    fn an_event_fulfils_the_oldest_expectation_it_matches_and_drops_the_ones_before() {
        let mut expected = Expected::new();
        expected
            .push(Expect::Trb(Iova::new(0x1000)), 'a')
            .expect("room");
        expected.push(Expect::Data(0xBEEF), 'b').expect("room");
        expected
            .push(Expect::Trb(Iova::new(0x1020)), 'c')
            .expect("room");
        expected.push(Expect::Data(0xBEEF), 'd').expect("room");
        // An event naming a TRB nobody expects changes nothing.
        assert_eq!(expected.fulfil(naming(0x1010)), None);
        assert_eq!(expected.len(), 4);
        // Event Data is not a TRB's address, nor the other way around.
        assert_eq!(expected.fulfil(naming(0xBEEF)), None);
        assert_eq!(expected.fulfil(carrying(0x1000)), None);
        assert_eq!(expected.fulfil(naming(0x1000)), Some('a'));
        // Of two Event Data TRBs with the same Event Data, the older is
        // fulfilled first.
        assert_eq!(expected.fulfil(carrying(0xBEEF)), Some('b'));
        assert_eq!(expected.fulfil(carrying(0xBEEF)), Some('d'));
        // 'c' was older than 'd', and its completion will not come.
        assert!(expected.is_empty());
    }

    #[test]
    fn a_full_queue_hands_an_expectation_back_and_a_cleared_one_expects_nothing() {
        let mut expected = Expected::new();
        for index in 0..EXPECTED as u64 {
            expected.push(Expect::Data(index), index).expect("room");
        }
        assert_eq!(
            expected.push(Expect::Data(99), 99),
            Err((Expect::Data(99), 99))
        );
        expected.clear();
        assert!(expected.is_empty());
        assert_eq!(expected.fulfil(carrying(0)), None);
    }

    proptest! {
        #[test]
        fn completions_in_ring_order_fulfil_their_expectations_whatever_is_skipped(
            run in prop::collection::vec((any::<bool>(), any::<bool>(), 0..4_u8), 1..EXPECTED),
        ) {
            // Each TRB: an Event Data TRB or not, whether its completion
            // comes, and how many unexpected events come before it.
            let mut expected = Expected::new();
            let mut plan = Vec::new();
            for (index, &(data, comes, noise)) in (0_u64..).zip(&run) {
                let expect = if data {
                    Expect::Data(0xD000 + index)
                } else {
                    Expect::Trb(Iova::new(0x1000 + 16 * index))
                };
                expected.push(expect, index).expect("room");
                plan.push((expect, comes, noise));
            }
            let mut fulfilled = Vec::new();
            for (index, &(expect, comes, noise)) in (0_u64..).zip(&plan) {
                for unexpected in 0..u64::from(noise) {
                    prop_assert_eq!(expected.fulfil(naming(0x9000 + 16 * unexpected)), None);
                }
                if comes {
                    prop_assert_eq!(expected.fulfil(event_of(expect)), Some(index));
                    fulfilled.push(index);
                }
            }
            let last = plan.iter().rposition(|&(_, comes, _)| comes);
            let left = last.map_or(plan.len(), |last| plan.len() - last - 1);
            prop_assert_eq!(expected.len(), left);
        }
    }
}
