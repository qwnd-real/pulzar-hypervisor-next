//! Software producing a command or transfer ring (xHCI §4.9.2).
//!
//! The ring is made of segments, each ending in a Link TRB to the next, the
//! last to the first with Toggle Cycle set. Software writes each TRB with its
//! Producer Cycle State, and toggles the state where the ring wraps.

use alloc::vec::Vec;

use crate::{
    DmaSpace, Iova,
    iova::TestMemory,
    layout::{LinkTrb, Ptr16, Trb, TrbView},
};

/// Bytes in a TRB.
const TRB: u64 = 16;

/// Bytes between the starts of two segments: a segment may not cross a 64 KiB
/// boundary (xHCI §4.9.2.3).
const SEGMENT_STRIDE: u64 = 0x1_0000;

/// A segment of the ring.
#[derive(Clone, Copy, Debug)]
struct Segment {
    /// Its first TRB.
    base: Iova,
    /// Its TRBs, its Link TRB included.
    trbs: u16,
}

/// A ring software produces.
#[derive(Debug)]
pub(crate) struct Producer {
    /// The segments, in ring order.
    segments: Vec<Segment>,
    /// The segment the next TRB goes in.
    segment: usize,
    /// The TRB in it the next one goes at.
    index: u16,
    /// The Producer Cycle State.
    cycle: bool,
}

impl Producer {
    /// A ring of segments of `sizes` TRBs, Link TRBs included, each in a 64 KiB
    /// block of memory from `base` on, zeroed.
    pub(crate) fn new(memory: &TestMemory, base: Iova, sizes: &[u16]) -> Self {
        let segments = sizes
            .iter()
            .zip(0..)
            .map(|(&trbs, index)| {
                let base = Iova::new(base.as_u64() + index * SEGMENT_STRIDE);
                memory.ram(base, u64::from(trbs) * TRB);
                // Software zeroes a ring before it uses it (xHCI §4.9.2.2).
                let zeroes = alloc::vec![0; usize::from(trbs) * 16];
                memory.write(base, &zeroes).expect("ring memory");
                Segment { base, trbs }
            })
            .collect();
        Self {
            segments,
            segment: 0,
            index: 0,
            cycle: true,
        }
    }

    /// The ring's first TRB, with the cycle state the consumer starts at.
    pub(crate) fn start(&self) -> (Iova, bool) {
        (self.segments[0].base, true)
    }

    /// Writes `trb` at the next free slot with the Producer Cycle State,
    /// writing the Link TRB first if the slot is the segment's last, and
    /// returns the address of `trb`.
    pub(crate) fn push(&mut self, memory: &impl DmaSpace, trb: Trb) -> Iova {
        let segment = self.segments[self.segment];
        if self.index + 1 == segment.trbs {
            let next = (self.segment + 1) % self.segments.len();
            let wraps = next == 0;
            let link = LinkTrb::typed()
                .with_ring_segment_pointer(
                    Ptr16::new(self.segments[next].base).expect("a segment address"),
                )
                .with_toggle_cycle(wraps)
                .with_cycle_bit(self.cycle);
            let at = Iova::new(segment.base.as_u64() + TRB * u64::from(self.index));
            memory
                .publish_trb(at, link.into_trb())
                .expect("ring memory");
            self.cycle ^= wraps;
            self.segment = next;
            self.index = 0;
            return self.push(memory, trb);
        }
        let at = Iova::new(segment.base.as_u64() + TRB * u64::from(self.index));
        memory
            .publish_trb(at, trb.with_cycle_bit(self.cycle))
            .expect("ring memory");
        self.index += 1;
        at
    }
}
