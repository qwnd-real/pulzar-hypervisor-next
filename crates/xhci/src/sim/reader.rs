//! Software consuming an Event Ring it set up (xHCI §4.9.4).
//!
//! It reads events by their Cycle bits, adds segments and removes them as
//! §4.9.4.1 and §4.9.4.2 describe, and reads a ring whose size changed by the
//! rules those give. It touches no register: a driver programs ERSTSZ, ERSTBA
//! and ERDP from what it says.

use alloc::vec::Vec;

use crate::{
    DmaSpace, Iova,
    iova::TestMemory,
    layout::{EventRingSegmentTableEntry, Ptr64, TransferEventTrb, Trb, TrbView},
};

/// The minimum allocation for an Event Ring segment.
const PAGE: u64 = 4096;

/// Bytes in a TRB.
const TRB: u64 = 16;

/// Whether `event` was written on the pass of cycle state `cycle`: its
/// Completion Code is valid, and its Cycle bit that pass's.
///
/// Every event has its Completion Code in the same place.
fn of_pass(event: Trb, cycle: bool) -> bool {
    TransferEventTrb::from_trb(event)
        .completion_code()
        .into_bits()
        != 0
        && event.cycle_bit() == cycle
}

/// A segment of an Event Ring software keeps.
#[derive(Clone, Copy, Debug)]
struct Segment {
    /// Its first TRB.
    base: Iova,
    /// Its TRBs.
    trbs: u16,
    /// Whether it was added while the ring ran and not read through yet.
    first_pass: bool,
}

/// Software consuming an Event Ring.
#[derive(Debug)]
pub(crate) struct EventReader {
    /// The Event Ring Segment Table.
    table: Iova,
    /// The segments the table describes, by entry, and past `size` the ones
    /// removed that the controller may not be done with.
    segments: Vec<Segment>,
    /// ERSTSZ as software last wrote it.
    size: usize,
    /// The segment being read.
    segment: usize,
    /// The TRB to read next in it; its length at its end.
    index: u16,
    /// The Consumer Cycle State.
    cycle: bool,
    /// The first address available for the next segment.
    next_page: u64,
}

impl EventReader {
    /// A ring of segments of `sizes` TRBs set up in `memory`, its table at
    /// `table` and its segments in pages of their own from `pages` on, as
    /// software sets one up before writing ERSTBA: segments zeroed, table
    /// written.
    pub(crate) fn new(memory: &TestMemory, table: Iova, pages: Iova, sizes: &[u16]) -> Self {
        memory.ram(table, PAGE);
        let mut reader = Self {
            table,
            segments: Vec::new(),
            size: 0,
            segment: 0,
            index: 0,
            cycle: true,
            next_page: pages.as_u64(),
        };
        for &trbs in sizes {
            reader.add(memory, trbs, false);
        }
        reader
    }

    /// ERSTBA.
    pub(crate) fn table(&self) -> Iova {
        self.table
    }

    /// ERSTSZ.
    pub(crate) fn size(&self) -> u16 {
        u16::try_from(self.size).expect("a small table")
    }

    /// The first TRB of the first segment: where ERDP starts.
    pub(crate) fn start(&self) -> Iova {
        self.segments[0].base
    }

    /// The ERDP software writes: the next event it reads, or at the end of a
    /// segment whose successor it cannot tell yet, the next segment the ring
    /// has now, or the first: never a segment removed, which the controller's
    /// Event Ring Full check would not see it in.
    pub(crate) fn dequeue(&self) -> Iova {
        let here = self.segments[self.segment];
        if self.index < here.trbs {
            Iova::new(here.base.as_u64() + TRB * u64::from(self.index))
        } else if self.segment + 1 < self.size {
            self.segments[self.segment + 1].base
        } else {
            self.segments[0].base
        }
    }

    /// The index of the segment being read, as DESI says it.
    pub(crate) fn segment(&self) -> usize {
        self.segment
    }

    /// Reads at most `most` events.
    pub(crate) fn read(&mut self, memory: &impl DmaSpace, most: usize) -> Vec<Trb> {
        let mut read = Vec::new();
        while read.len() < most {
            if self.index == self.segments[self.segment].trbs && !self.cross(memory) {
                break;
            }
            let event = self.trb(memory, self.segment, self.index);
            if !of_pass(event, self.cycle) {
                break;
            }
            read.push(event);
            self.index += 1;
        }
        read
    }

    /// Adds a segment of `trbs` TRBs to the ring (xHCI §4.9.4.1) and returns
    /// the new ERSTSZ, unless segments removed are not done with yet.
    pub(crate) fn grow(&mut self, memory: &TestMemory, trbs: u16) -> Option<u16> {
        (self.segments.len() == self.size).then(|| {
            self.add(memory, trbs, true);
            self.size()
        })
    }

    /// Removes the last segment from the ring (xHCI §4.9.4.2) and returns the
    /// new ERSTSZ, unless it is the only one, segments removed before are not
    /// done with yet, or it was added and is not read through yet.
    pub(crate) fn shrink(&mut self) -> Option<u16> {
        let last = self.segments.last()?;
        if self.size < 2 || self.segments.len() != self.size || last.first_pass {
            return None;
        }
        self.size -= 1;
        Some(self.size())
    }

    /// From the end of a segment, moves on to the segment the controller
    /// wrote next, if that can be told, and returns whether it moved.
    ///
    /// A segment added or removed since the controller last passed may have
    /// been taken or not: it was once its first event is of this pass, and
    /// was not once the first segment's first event is of the next.
    fn cross(&mut self, memory: &impl DmaSpace) -> bool {
        let next = self.segment + 1;
        if next >= self.segments.len() {
            self.segments.truncate(self.size);
            self.go(0, true);
            return true;
        }
        let settled = next < self.size && !self.segments[next].first_pass;
        if settled || of_pass(self.trb(memory, next, 0), self.cycle) {
            self.go(next, false);
            return true;
        }
        if of_pass(self.trb(memory, 0, 0), !self.cycle) {
            self.segments.truncate(self.size);
            self.go(0, true);
            return true;
        }
        false
    }

    /// Moves to the start of segment `next`, the segment left read through,
    /// toggling the Consumer Cycle State if `wraps`.
    fn go(&mut self, next: usize, wraps: bool) {
        if let Some(left) = self.segments.get_mut(self.segment) {
            left.first_pass = false;
        }
        self.segment = next;
        self.index = 0;
        self.cycle ^= wraps;
    }

    /// TRB `index` of `segment`.
    fn trb(&self, memory: &impl DmaSpace, segment: usize, index: u16) -> Trb {
        let at = self.segments[segment].base.as_u64() + TRB * u64::from(index);
        memory.read_trb(Iova::new(at)).expect("event ring memory")
    }

    /// Adds a zeroed segment of `trbs` TRBs and its table entry. Power-of-two
    /// alignment keeps each legal segment within a 64-KiB boundary.
    fn add(&mut self, memory: &TestMemory, trbs: u16, first_pass: bool) {
        let bytes = (u64::from(trbs) * TRB).max(PAGE).next_power_of_two();
        let base = Iova::new(self.next_page.next_multiple_of(bytes));
        self.next_page = base.as_u64() + bytes;
        memory.ram(base, bytes);
        // The segment is zeroed before the controller uses it.
        memory
            .write(
                base,
                &alloc::vec![0; usize::try_from(bytes).expect("a bounded segment")],
            )
            .expect("segment memory");
        let entry = EventRingSegmentTableEntry::new()
            .with_ring_segment_base_address(Ptr64::new(base).expect("a page"))
            .with_ring_segment_size(trbs);
        let bytes: [u8; 16] = zerocopy::transmute!(entry);
        let at = Iova::new(self.table.as_u64() + TRB * self.segments.len() as u64);
        memory.write(at, &bytes).expect("table memory");
        self.segments.push(Segment {
            base,
            trbs,
            first_pass,
        });
        self.size = self.segments.len();
    }
}
