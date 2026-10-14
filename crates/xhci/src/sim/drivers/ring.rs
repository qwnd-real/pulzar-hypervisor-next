//! A ring a driver produces: segments of TRBs, each ending in a Link TRB, that
//! it can grow while the controller consumes it (xHCI §4.9.2).

use alloc::{collections::VecDeque, vec::Vec};

use crate::{
    DmaSpace, Iova,
    layout::{LinkTrb, Ptr16, Trb, TrbView},
    sim::driver::DriverApi,
};

/// Bytes in a TRB.
const TRB: u64 = 16;

/// A Command or Transfer Ring.
pub(super) struct Ring {
    /// The segments, in ring order.
    segments: Vec<Iova>,
    /// TRBs in a segment, its Link TRB included.
    trbs: u16,
    /// The segment the next TRB goes in.
    segment: usize,
    /// Its slot in the segment.
    index: u16,
    /// The Producer Cycle State.
    cycle: bool,
    /// The TRBs the controller has not passed, Link TRBs marked.
    outstanding: VecDeque<(Iova, bool)>,
}

impl Ring {
    /// A ring of one segment of `trbs` TRBs.
    pub(super) fn new(api: &mut impl DriverApi, trbs: u16) -> Self {
        let first = Self::segment(api, trbs);
        Self {
            segments: alloc::vec![first],
            trbs,
            segment: 0,
            index: 0,
            cycle: true,
            outstanding: VecDeque::new(),
        }
    }

    /// Memory for a segment: zeroed, and within a 64 KiB block (xHCI §4.9.2.3).
    fn segment(api: &mut impl DriverApi, trbs: u16) -> Iova {
        let bytes = u64::from(trbs) * TRB;
        api.allocate(bytes, bytes.next_power_of_two())
    }

    /// The first TRB, and the cycle state the controller starts at.
    pub(super) fn start(&self) -> (Iova, bool) {
        (self.segments[0], true)
    }

    /// Where the next TRB goes, and its Producer Cycle State.
    pub(super) fn enqueue(&self) -> (Iova, bool) {
        (self.slot(self.segment, self.index), self.cycle)
    }

    /// The address of slot `index` of segment `segment`.
    fn slot(&self, segment: usize, index: u16) -> Iova {
        Iova::new(self.segments[segment].as_u64() + TRB * u64::from(index))
    }

    /// TRBs that can be queued: one slot is always kept free.
    fn free(&self) -> usize {
        (self.segments.len() * usize::from(self.trbs) - 1).saturating_sub(self.outstanding.len())
    }

    /// Segments the ring has.
    pub(super) fn segments(&self) -> usize {
        self.segments.len()
    }

    /// Makes room for `count` TRBs, and the Link TRBs they may cross, by
    /// adding a segment after the one being filled while the controller runs
    /// (the Link TRB of the segment being filled is not written yet).
    pub(super) fn reserve(&mut self, api: &mut impl DriverApi, count: usize) {
        while self.free() < count + 2 {
            let new = Self::segment(api, self.trbs);
            self.segments.insert(self.segment + 1, new);
        }
    }

    /// Queues `trb` and returns where it went.
    pub(super) fn push(&mut self, api: &mut impl DriverApi, trb: Trb) -> Iova {
        if self.index + 1 == self.trbs {
            let next = (self.segment + 1) % self.segments.len();
            let wraps = next == 0;
            let link = LinkTrb::typed()
                .with_ring_segment_pointer(Ptr16::new(self.segments[next]).expect("a segment"))
                .with_toggle_cycle(wraps)
                .with_cycle_bit(self.cycle);
            let at = self.slot(self.segment, self.index);
            api.memory()
                .publish_trb(at, link.into_trb())
                .expect("ring memory");
            self.outstanding.push_back((at, true));
            self.cycle ^= wraps;
            self.segment = next;
            self.index = 0;
        }
        let at = self.slot(self.segment, self.index);
        api.memory()
            .publish_trb(at, trb.with_cycle_bit(self.cycle))
            .expect("ring memory");
        self.outstanding.push_back((at, false));
        self.index += 1;
        at
    }

    /// The controller has passed every TRB up to and including `through`.
    pub(super) fn complete(&mut self, through: Iova) {
        if !self.outstanding.iter().any(|(at, _)| *at == through) {
            return;
        }
        while let Some((at, _)) = self.outstanding.pop_front() {
            if at == through {
                break;
            }
        }
        while self.outstanding.front().is_some_and(|(_, link)| *link) {
            self.outstanding.pop_front();
        }
    }
}
