//! Walking a guest's transfer ring by its structure: xHCI §4.9.2.1 and
//! §4.11.5.1.
//!
//! A [`Cursor`](super::Cursor) follows a ring as its consumer does, by Cycle
//! bits. A walk follows it by its Link TRBs alone, whatever has been handed
//! over, to find what precedes a TRB in ring order: whether the TRB starts a
//! TD, which decides whether an endpoint stopped on it can be taken over
//! without splitting a TD between two owners (xHCI Table 4-2).
//!
//! # Invariants
//!
//! - A walk reads at most [`WALK_TRBS`] TRBs and follows at most
//!   [`WALK_SEGMENTS`] Link TRBs, however the ring is built.

use thiserror::Error;

use super::TRB_BYTES;
use crate::{
    DmaError, DmaSpace, Iova,
    layout::{
        DataStageTrb, EventDataTrb, IsochTrb, LinkTrb, NoOpTrb, NormalTrb, StatusStageTrb, Trb,
        TrbType, TrbView,
    },
};

/// TRBs a walk reads at most: a ring segment's worth (xHCI §6.5).
pub const WALK_TRBS: u64 = 4096;

/// Link TRBs a walk follows at most.
pub const WALK_SEGMENTS: usize = 16;

/// Why a walk did not find what it looked for.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum WalkError {
    /// The ring's memory could not be reached.
    #[error(transparent)]
    Dma(#[from] DmaError),
    /// The walk took more TRBs or Link TRBs than any ring it may walk has.
    #[error("the ring around {at:#x} is longer than a walk goes")]
    TooLong {
        /// The TRB the walk started from.
        at: Iova,
    },
}

/// Whether the TRB at `at` is the first of its TD: the TRB before it in ring
/// order does not chain to it.
///
/// # Errors
///
/// As [`predecessor`].
pub fn starts_td(guest: &impl DmaSpace, at: Iova) -> Result<bool, WalkError> {
    Ok(!chains(predecessor(guest, at)?.1))
}

/// The TRB before the one at `at` in ring order, and where it is: the Link
/// TRB that points at `at` if a segment of the ring starts there, else the
/// TRB just before it in memory.
///
/// From the segment holding `at`, the walk follows each segment's Link TRB to
/// the next until it is back in that segment: one of the Link TRBs on the way
/// points at `at`, or none does.
///
/// # Errors
///
/// [`WalkError::TooLong`] if the walk does not get back to the segment it
/// started in within its bounds, or [`WalkError::Dma`] if a TRB could not be
/// read.
pub fn predecessor(guest: &impl DmaSpace, at: Iova) -> Result<(Iova, Trb), WalkError> {
    let mut budget = WALK_TRBS;
    let own = link_after(guest, at, at, &mut budget)?;
    let mut link = own;
    for _ in 0..WALK_SEGMENTS {
        let target = link.1.ring_segment_pointer().iova();
        if target == at {
            return Ok((link.0, link.1.into_trb()));
        }
        let next = link_after(guest, at, target, &mut budget)?;
        if next.0 == own.0 {
            // Back in the segment holding `at`, entered elsewhere: no segment
            // starts at `at`.
            let before = preceding(at)?;
            return Ok((before, guest.read_trb(before)?));
        }
        link = next;
    }
    Err(WalkError::TooLong { at })
}

/// The first Link TRB from `from` on in memory, and where it is, for a walk
/// started at `at`.
fn link_after(
    guest: &impl DmaSpace,
    at: Iova,
    from: Iova,
    budget: &mut u64,
) -> Result<(Iova, LinkTrb), WalkError> {
    let mut here = from;
    loop {
        *budget = budget.checked_sub(1).ok_or(WalkError::TooLong { at })?;
        if let Some(link) = guest.read_trb(here)?.view::<LinkTrb>() {
            return Ok((here, link));
        }
        here = here.checked_add(TRB_BYTES).ok_or(DmaError::Range {
            iova: here,
            bytes: TRB_BYTES,
        })?;
    }
}

/// Whether `trb` chains to the TRB after it: its Chain bit. Every TRB a TD
/// may hold has one but a Setup Stage TRB, which is a TD by itself (xHCI
/// §4.11.2.2, §4.11.5.1); any other TRB ends whatever it is part of.
fn chains(trb: Trb) -> bool {
    match trb.trb_type().known() {
        Some(TrbType::Normal) => NormalTrb::from_trb(trb).chain_bit(),
        Some(TrbType::DataStage) => DataStageTrb::from_trb(trb).chain_bit(),
        Some(TrbType::StatusStage) => StatusStageTrb::from_trb(trb).chain_bit(),
        Some(TrbType::Isoch) => IsochTrb::from_trb(trb).chain_bit(),
        Some(TrbType::NoOp) => NoOpTrb::from_trb(trb).chain_bit(),
        Some(TrbType::Link) => LinkTrb::from_trb(trb).chain_bit(),
        Some(TrbType::EventData) => EventDataTrb::from_trb(trb).chain_bit(),
        _ => false,
    }
}

/// The address of the TRB before the one at `at` in memory.
///
/// # Errors
///
/// [`WalkError::Dma`] if the TRB at `at` is the first of the address space.
fn preceding(at: Iova) -> Result<Iova, WalkError> {
    let before = at.as_u64().checked_sub(TRB_BYTES).ok_or(DmaError::Range {
        iova: at,
        bytes: TRB_BYTES,
    })?;
    Ok(Iova::new(before))
}

#[cfg(test)]
mod tests {
    //! The walk against rings a reference producer builds, whose structure
    //! and TDs it knows.

    use alloc::{collections::BTreeMap, vec::Vec};

    use proptest::prelude::*;

    use super::{WALK_SEGMENTS, WalkError, predecessor, starts_td};
    use crate::{
        DmaError, DmaSpace, Iova,
        iova::TestMemory,
        layout::{DataStageTrb, LinkTrb, NormalTrb, Ptr16, SetupStageTrb, Trb, TrbView},
        ring::{
            Cursor,
            model::{self, Op, Producer},
        },
    };

    /// A page of memory at 10000h holding `trbs` from its start.
    fn ring(trbs: &[Trb]) -> TestMemory {
        let memory = TestMemory::new();
        memory.ram(Iova::new(0x1_0000), 0x1000);
        for (index, trb) in (0..).zip(trbs) {
            memory
                .write(Iova::new(0x1_0000 + 16 * index), &trb.to_le_bytes())
                .expect("write");
        }
        memory
    }

    /// A Link TRB to `to`.
    fn link(to: u64) -> Trb {
        LinkTrb::typed()
            .with_ring_segment_pointer(Ptr16::new(Iova::new(to)).expect("aligned"))
            .with_toggle_cycle(true)
            .into_trb()
    }

    proptest! {
        #[test]
        fn a_walk_finds_the_trb_before_any_trb_of_a_ring_and_where_tds_start(
            shape in model::shape(1),
            ops in prop::collection::vec(model::op(), 1..80),
        ) {
            let memory = TestMemory::new();
            let mut producer = Producer::new(&memory, &shape);
            let (start, ccs) = producer.start();
            let mut cursor = Cursor::new(Ptr16::new(start).expect("a TRB"), ccs);
            // Whether each TRB published starts its TD, by address.
            let mut starts = BTreeMap::new();
            for op in ops {
                match op {
                    Op::Publish(trbs) => {
                        let before = producer.published().count();
                        if producer.publish_td(trbs) {
                            for (index, (at, _)) in producer.published().skip(before).enumerate() {
                                starts.insert(at, index == 0);
                            }
                        }
                    }
                    Op::Consume(most) => {
                        for _ in 0..most {
                            if cursor.next(&memory).expect("a ring").is_none() {
                                break;
                            }
                            producer.retire();
                        }
                    }
                    Op::Grow { trbs, offset, cycle_of_producer } => {
                        producer.grow(trbs, offset, cycle_of_producer, cursor.at());
                    }
                }
            }
            // A ring of more segments than a walk follows is too long for one.
            let walkable = producer.segment_count() <= WALK_SEGMENTS;
            for (at, before) in producer.predecessors() {
                let expected = if walkable { Ok(before) } else { Err(WalkError::TooLong { at }) };
                prop_assert_eq!(predecessor(&memory, at).map(|(found, _)| found), expected);
            }
            let published: Vec<_> = producer.published().collect();
            for (at, _) in published {
                let expected = if walkable { Ok(starts[&at]) } else { Err(WalkError::TooLong { at }) };
                prop_assert_eq!(starts_td(&memory, at), expected);
            }
        }
    }

    #[test]
    fn a_setup_stage_ends_its_td_and_a_chained_data_stage_does_not() {
        let setup = SetupStageTrb::typed().into_trb();
        let data = DataStageTrb::typed().with_chain_bit(true).into_trb();
        let last = DataStageTrb::typed().into_trb();
        let normal = NormalTrb::typed().into_trb();
        let memory = ring(&[setup, data, normal, last, normal, link(0x1_0000)]);
        let at = |index: u64| Iova::new(0x1_0000 + 16 * index);
        assert_eq!(starts_td(&memory, at(1)), Ok(true));
        assert_eq!(starts_td(&memory, at(2)), Ok(false));
        assert_eq!(starts_td(&memory, at(3)), Ok(true));
        assert_eq!(starts_td(&memory, at(4)), Ok(true));
        // The first TRB of the only segment follows its Link TRB.
        assert_eq!(predecessor(&memory, at(0)), Ok((at(5), link(0x1_0000))));
    }

    #[test]
    fn a_trb_no_link_points_at_follows_the_one_before_it_in_memory() {
        // A ring entered at its third TRB: the Link TRB goes back to the
        // first, so the third follows the second.
        let normal = NormalTrb::typed().with_chain_bit(true).into_trb();
        let memory = ring(&[normal, normal, normal, link(0x1_0000)]);
        let at = |index: u64| Iova::new(0x1_0000 + 16 * index);
        assert_eq!(predecessor(&memory, at(2)), Ok((at(1), normal)));
        assert_eq!(starts_td(&memory, at(2)), Ok(false));
    }

    #[test]
    fn a_walk_that_does_not_come_back_is_too_long() {
        // Seventeen segments of one Link TRB each, each to the next, and the
        // last to itself: the walk, which follows sixteen Link TRBs at most,
        // never returns to the first.
        let mut trbs: Vec<Trb> = (1..=17).map(|next| link(0x1_0000 + 16 * next)).collect();
        trbs.push(link(0x1_0000 + 16 * 17));
        let memory = ring(&trbs);
        let at = Iova::new(0x1_0000);
        assert_eq!(predecessor(&memory, at), Err(WalkError::TooLong { at }));
    }

    #[test]
    fn a_segment_longer_than_a_walk_goes_is_too_long() {
        let memory = TestMemory::new();
        memory.ram(Iova::new(0x10_0000), 0x2_0000);
        let at = Iova::new(0x10_0000);
        assert_eq!(predecessor(&memory, at), Err(WalkError::TooLong { at }));
    }

    #[test]
    fn memory_ending_under_a_walk_is_reported_where_it_ends() {
        let memory = ring(&[NormalTrb::typed().into_trb(), link(0x8_0000)]);
        assert_eq!(
            predecessor(&memory, Iova::new(0x1_0000)),
            Err(WalkError::Dma(DmaError::NotRam {
                iova: Iova::new(0x8_0008)
            }))
        );
    }
}
