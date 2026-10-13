//! Event rings: xHCI §4.9.4 and §6.5.
//!
//! A controller writes its events into a ring of the hypervisor's own, which
//! the layer reads as software reads an Event Ring ([`ShadowEventRing`]). The
//! events the guest is to see the layer writes into the guest's own ring, as
//! the controller would have ([`GuestEventRing`]).
//!
//! # Invariants
//!
//! - The guest's ring is written exactly as a controller writes an Event Ring
//!   (xHCI Figure 4-12): from the first entry of its Event Ring Segment Table
//!   on, each segment as the table describes it when the segment is reached,
//!   the Producer Cycle State toggled at each wrap, and one slot kept for the
//!   Event Ring Full Error event that reports the ring full.
//! - The ring of the hypervisor's own is read as software reads an Event Ring,
//!   segments added while the controller runs included (xHCI §4.9.4.1).

use heapless::Vec;
use thiserror::Error;

use super::{RingMemory, TRB_BYTES};
use crate::{
    DmaError, DmaSpace, Iova,
    layout::{
        CompletionCode, EventRingSegmentTableEntry, HostControllerEventTrb, Ptr16, Ptr64,
        TransferEventTrb, Trb, TrbView,
    },
};

/// Segments a ring of the hypervisor's own has at most: as many as the
/// Dequeue ERST Segment Index that the Event Ring Dequeue Pointer register
/// carries can tell apart (xHCI Table 5-42).
pub const SHADOW_SEGMENTS: usize = 8;

/// The fewest TRBs an Event Ring segment holds (xHCI Table 6-95).
const SEGMENT_MIN: u16 = 16;

/// The most TRBs an Event Ring segment holds (xHCI Table 6-95).
const SEGMENT_MAX: u16 = 4096;

/// Bytes of an Event Ring Segment Table entry (xHCI §6.5).
const ENTRY_BYTES: u64 = 16;

/// The boundary no Event Ring segment crosses (xHCI Table 6-1).
const BOUNDARY: u64 = 64 * 1024;

/// Whether an Event Ring has room for one more event: the Event Ring Full
/// check of xHCI Figure 4-12.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    /// It has.
    Yes,
    /// It is full but for the slot kept for the Event Ring Full Error event,
    /// which has not been written yet.
    Last,
    /// It is full and was reported so: nothing is written until software next
    /// writes its Event Ring Dequeue Pointer.
    No,
}

/// What became of an event pushed to the guest's ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Pushed {
    /// It was written.
    Written,
    /// The ring is full: an Event Ring Full Error event was written in the
    /// slot kept for it, and the event was not.
    Full,
    /// The ring is full and was reported so: nothing was written.
    Stalled,
}

/// Why an Event Ring could not be written or read.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum EventError {
    /// Its memory, or its Event Ring Segment Table, could not be reached.
    #[error("an event ring could not be reached: {0}")]
    Memory(#[from] DmaError),
    /// Its Event Ring Segment Table has no entries.
    #[error("the event ring segment table is empty")]
    NoSegments,
    /// An entry of its Event Ring Segment Table describes no segment a
    /// controller can use: fewer than 16 or more than 4096 TRBs, or a segment
    /// crossing a 64 KiB boundary.
    #[error("event ring segment table entry {index} is unusable: {entry:?}")]
    Segment {
        /// The entry's index.
        index: u16,
        /// The entry.
        entry: EventRingSegmentTableEntry,
    },
    /// Memory given for a ring of the hypervisor's own cannot be used: it is
    /// not 64-byte aligned, a segment's size is no size a segment can be, or
    /// the table has no room for another entry.
    #[error("{bytes:#x} bytes at {at:#x} cannot be used for an event ring")]
    Unusable {
        /// Where the memory begins.
        at: Iova,
        /// How long it is.
        bytes: u64,
    },
}

/// The guest's Event Ring, as the controller writes it: the producer side
/// of xHCI Figure 4-12, run by the layer on the controller's behalf.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuestEventRing {
    /// The Event Ring Segment Table Base Address.
    table: Ptr64,
    /// The Event Ring Segment Table Size: the entries in use.
    size: u16,
    /// The entry of the segment being written: the ERST Count.
    index: u16,
    /// Where the next event goes: the Event Ring Enqueue Pointer.
    enqueue: Iova,
    /// The TRBs left in the segment: the TRB Count.
    left: u16,
    /// The Producer Cycle State.
    pcs: bool,
    /// The Event Ring Dequeue Pointer the guest last wrote.
    dequeue: Iova,
    /// Whether an Event Ring Full Error event was written and the guest has
    /// not written its Event Ring Dequeue Pointer since.
    reported: bool,
}

impl GuestEventRing {
    /// The guest wrote its Event Ring Segment Table Base Address `table`,
    /// with `size` entries in use and its Event Ring Dequeue Pointer at
    /// `dequeue`: the state machine starts, with Producer Cycle State 1, at
    /// the segment of the table's first entry, read from `guest`.
    ///
    /// # Errors
    ///
    /// [`EventError::NoSegments`] if `size` is 0, [`EventError::Segment`] if
    /// the first entry is unusable, or [`EventError::Memory`] if it could not
    /// be read.
    pub fn start(
        guest: &impl DmaSpace,
        table: Ptr64,
        size: u16,
        dequeue: Ptr16,
    ) -> Result<Self, EventError> {
        let mut ring = Self {
            table,
            size,
            index: 0,
            enqueue: Iova::new(0),
            left: 0,
            pcs: true,
            dequeue: dequeue.iova(),
            reported: false,
        };
        ring.enter(guest, 0)?;
        Ok(ring)
    }

    /// The guest wrote its Event Ring Segment Table Size. Entries added are
    /// used, and entries removed left, from the next time the ring moves on
    /// to another segment (xHCI §4.9.4.1, §4.9.4.2).
    pub fn set_size(&mut self, size: u16) {
        self.size = size;
    }

    /// The guest wrote its Event Ring Dequeue Pointer: whatever room that
    /// made is the ring's, and a ring that was reported full is checked again.
    pub fn set_dequeue(&mut self, dequeue: Ptr16) {
        self.dequeue = dequeue.iova();
        self.reported = false;
    }

    /// Whether the guest has consumed every event written: its Event Ring
    /// Dequeue Pointer is where the next event goes, and the ring was not
    /// filled up to it.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.enqueue == self.dequeue && !self.reported
    }

    /// Whether the ring has room for an event, as xHCI Figure 4-12 checks it.
    ///
    /// # Errors
    ///
    /// As [`Self::start`], for the entry of the next segment, which is read
    /// when the segment being written has one slot left.
    pub fn room(&self, guest: &impl DmaSpace) -> Result<Room, EventError> {
        if self.reported {
            return Ok(Room::No);
        }
        let full = if self.left > 1 {
            self.enqueue.checked_add(TRB_BYTES) == Some(self.dequeue)
        } else {
            self.segment(guest, self.next())?.0 == self.dequeue
        };
        Ok(if full { Room::Last } else { Room::Yes })
    }

    /// Writes `event` into the ring, as is but for its Cycle bit, if the ring
    /// has room for it; if the ring is full, writes the Event Ring Full Error
    /// event that reports it, once.
    ///
    /// # Errors
    ///
    /// As [`Self::room`], and as [`Self::start`] for the entry of the next
    /// segment when the event filled the one it went to — the event was
    /// written then, but the ring can take no other.
    pub fn push(&mut self, guest: &impl DmaSpace, event: Trb) -> Result<Pushed, EventError> {
        match self.room(guest)? {
            Room::Yes => {
                self.write(guest, event)?;
                Ok(Pushed::Written)
            }
            Room::Last => {
                let full = HostControllerEventTrb::typed()
                    .with_completion_code(CompletionCode::EventRingFullError.into());
                self.write(guest, full.into_trb())?;
                self.reported = true;
                Ok(Pushed::Full)
            }
            Room::No => Ok(Pushed::Stalled),
        }
    }

    /// Writes `event` at the Enqueue Pointer with the Producer Cycle State,
    /// and advances the pointer, on to the next segment when the TRB Count
    /// runs out.
    fn write(&mut self, guest: &impl DmaSpace, event: Trb) -> Result<(), EventError> {
        guest.publish_trb(self.enqueue, event.with_cycle_bit(self.pcs))?;
        self.left -= 1;
        if self.left == 0 {
            let next = self.next();
            if next == 0 {
                self.pcs = !self.pcs;
            }
            self.enter(guest, next)
        } else {
            self.enqueue = self.enqueue.checked_add(TRB_BYTES).ok_or(DmaError::Range {
                iova: self.enqueue,
                bytes: TRB_BYTES,
            })?;
            Ok(())
        }
    }

    /// Fetches the table's entry `index`, and starts writing at its segment.
    fn enter(&mut self, guest: &impl DmaSpace, index: u16) -> Result<(), EventError> {
        let (base, trbs) = self.segment(guest, index)?;
        self.index = index;
        self.enqueue = base;
        self.left = trbs;
        Ok(())
    }

    /// The entry after the one being written, wrapping to the first past the
    /// last in use — and past the last when entries were removed while the
    /// one being written was among them.
    fn next(&self) -> u16 {
        match self.index.checked_add(1) {
            Some(next) if next < self.size => next,
            _ => 0,
        }
    }

    /// The segment the table's entry `index` describes: its base and its
    /// length in TRBs.
    fn segment(&self, guest: &impl DmaSpace, index: u16) -> Result<(Iova, u16), EventError> {
        if self.size == 0 {
            return Err(EventError::NoSegments);
        }
        let at = self
            .table
            .iova()
            .checked_add(ENTRY_BYTES * u64::from(index))
            .ok_or(DmaError::Range {
                iova: self.table.iova(),
                bytes: ENTRY_BYTES * u64::from(index),
            })?;
        let mut bytes = [0; 16];
        guest.read(at, &mut bytes)?;
        let entry: EventRingSegmentTableEntry = zerocopy::transmute!(bytes);
        usable(entry).ok_or(EventError::Segment { index, entry })
    }
}

/// The segment an Event Ring Segment Table entry describes, its base and its
/// length in TRBs, if a controller can use it.
fn usable(entry: EventRingSegmentTableEntry) -> Option<(Iova, u16)> {
    let base = entry.ring_segment_base_address().iova();
    let trbs = entry.ring_segment_size();
    if !(SEGMENT_MIN..=SEGMENT_MAX).contains(&trbs) {
        return None;
    }
    let last = base.checked_add(TRB_BYTES * u64::from(trbs) - 1)?;
    (base.as_u64() / BOUNDARY == last.as_u64() / BOUNDARY).then_some((base, trbs))
}

/// Whether `event` was written on the pass of Cycle State `cycle`.
///
/// Every event has a Completion Code, at Dword 2 bits 31:24 (xHCI §6.4.2),
/// and none is 0 (Invalid), which a segment added while the controller runs
/// holds until its first pass (xHCI §4.9.4.1). A TRB with a Completion Code
/// was written, so its Cycle bit is the Producer Cycle State of the pass that
/// wrote it.
fn written_on(event: Trb, cycle: bool) -> bool {
    TransferEventTrb::from_trb(event)
        .completion_code()
        .into_bits()
        != 0
        && event.cycle_bit() == cycle
}

/// A segment of a ring of the hypervisor's own.
#[derive(Debug)]
struct Segment<M> {
    /// Its memory.
    memory: M,
    /// Its length in TRBs.
    trbs: u16,
    /// Whether it was added while the controller ran and has not been read
    /// through yet: whether the segment before it is followed by it or by the
    /// first is not known until the controller writes one of them (xHCI
    /// §4.9.4.1).
    first_pass: bool,
}

/// An Event Ring of the hypervisor's own that a controller writes, read as
/// software reads one (xHCI §4.9.4).
///
/// `M` is the memory of its segments and of its Event Ring Segment Table.
#[derive(Debug)]
pub struct ShadowEventRing<M> {
    /// The Event Ring Segment Table.
    table: M,
    /// Where the table begins.
    base: Ptr64,
    /// The segments, in the order of the table.
    segments: Vec<Segment<M>, SHADOW_SEGMENTS>,
    /// How many segments there are: the Event Ring Segment Table Size.
    size: u8,
    /// The segment of the Dequeue Pointer.
    segment: u8,
    /// The TRB of the Dequeue Pointer in its segment; the segment's length
    /// when which segment comes next is not known yet.
    offset: u16,
    /// The Consumer Cycle State.
    ccs: bool,
}

impl<M: RingMemory> ShadowEventRing<M> {
    /// A ring of `segments`, which are zeroed, described by a table in
    /// `table`. The controller is to be given the table and its size, and the
    /// ring's Dequeue Pointer, before it starts writing the ring.
    ///
    /// # Errors
    ///
    /// [`EventError::Unusable`] if `table` or a segment is not 64-byte
    /// aligned, a segment holds fewer than 16 or more than 4096 TRBs or
    /// crosses a 64 KiB boundary, there are none or more than
    /// [`SHADOW_SEGMENTS`], or `table` has no room for them all;
    /// [`EventError::Memory`] if the table could not be written.
    pub fn new(table: M, segments: impl IntoIterator<Item = M>) -> Result<Self, EventError> {
        let unusable = EventError::Unusable {
            at: table.iova(),
            bytes: table.bytes(),
        };
        let base = Ptr64::new(table.iova()).ok_or(unusable)?;
        let mut ring = Self {
            table,
            base,
            segments: Vec::new(),
            size: 0,
            segment: 0,
            offset: 0,
            ccs: true,
        };
        for segment in segments {
            ring.add(segment, false)?;
        }
        if ring.size == 0 {
            return Err(unusable);
        }
        Ok(ring)
    }

    /// Adds `segment`, which is zeroed, to the end of the ring while the
    /// controller may be running, and returns the Event Ring Segment Table
    /// Size the controller is to be given now.
    ///
    /// # Errors
    ///
    /// As [`Self::new`].
    pub fn append(&mut self, segment: M) -> Result<u16, EventError> {
        self.add(segment, true)?;
        Ok(self.size())
    }

    /// The Event Ring Segment Table Base Address the controller is given.
    #[must_use]
    pub const fn table(&self) -> Ptr64 {
        self.base
    }

    /// The Event Ring Segment Table Size the controller is given.
    #[must_use]
    pub fn size(&self) -> u16 {
        u16::from(self.size)
    }

    /// The Event Ring Dequeue Pointer the controller is given, and the index
    /// of the table entry of the segment it lies in, below
    /// [`SHADOW_SEGMENTS`]: the Dequeue ERST Segment Index.
    ///
    /// At the end of a segment followed by one added while the controller
    /// ran, which of the two the controller writes next is not known until it
    /// writes; the pointer is the added segment's first TRB until then.
    #[must_use]
    pub fn dequeue(&self) -> (Ptr16, u8) {
        let (segment, offset) = if self.offset == self.trbs(self.segment) {
            (self.after(self.segment).0, 0)
        } else {
            (self.segment, self.offset)
        };
        (Ptr16::containing(self.address(segment, offset)), segment)
    }

    /// The event at the Dequeue Pointer, if the controller has written it.
    ///
    /// # Errors
    ///
    /// [`EventError::Memory`] if the ring could not be read.
    pub fn peek(&mut self) -> Result<Option<Trb>, EventError> {
        if self.offset == self.trbs(self.segment) && !self.cross()? {
            return Ok(None);
        }
        let event = self.read(self.segment, self.offset)?;
        Ok(written_on(event, self.ccs).then_some(event))
    }

    /// Moves past the event [`Self::peek`] returned.
    pub fn advance(&mut self) {
        self.offset += 1;
    }

    /// The ring's memory, its table first, to be retired once the controller
    /// no longer writes it.
    pub fn into_memory(self) -> (M, impl Iterator<Item = M>) {
        (
            self.table,
            self.segments.into_iter().map(|segment| segment.memory),
        )
    }

    /// From the end of the Dequeue Pointer's segment, moves on to the segment
    /// the controller wrote next, if that is known yet, and returns whether it
    /// moved.
    ///
    /// After a segment that was in the ring when the controller last moved on
    /// from it, that is the next, or the first past the last. After one
    /// followed by a segment added since, the controller may have taken the
    /// added segment or wrapped before it was added (xHCI §4.9.4.1): it took
    /// it once the added segment's first event is of this pass, and wrapped
    /// once the first segment's first event is of the next. Telling the
    /// passes apart, not only whether an event was written, keeps a reader a
    /// pass behind from taking the added segment the controller reached only
    /// on the next pass.
    fn cross(&mut self) -> Result<bool, EventError> {
        let (next, wraps) = self.after(self.segment);
        if !wraps && self.at(next).first_pass {
            if written_on(self.read(next, 0)?, self.ccs) {
                self.enter(next, false);
                return Ok(true);
            }
            if written_on(self.read(0, 0)?, !self.ccs) {
                self.enter(0, true);
                return Ok(true);
            }
            return Ok(false);
        }
        self.enter(next, wraps);
        Ok(true)
    }

    /// Leaves the Dequeue Pointer's segment, which was read through, for the
    /// start of segment `next`, toggling the Consumer Cycle State if `wraps`.
    fn enter(&mut self, next: u8, wraps: bool) {
        self.segments[usize::from(self.segment)].first_pass = false;
        self.segment = next;
        self.offset = 0;
        self.ccs ^= wraps;
    }

    /// The segment after `segment` in the table, and whether that wraps to
    /// the first.
    fn after(&self, segment: u8) -> (u8, bool) {
        if segment + 1 < self.size {
            (segment + 1, false)
        } else {
            (0, true)
        }
    }

    /// Adds `memory` as the last segment, writing its table entry.
    fn add(&mut self, memory: M, first_pass: bool) -> Result<(), EventError> {
        let unusable = EventError::Unusable {
            at: memory.iova(),
            bytes: memory.bytes(),
        };
        let base = Ptr64::new(memory.iova()).ok_or(unusable)?;
        let trbs = u16::try_from(memory.bytes() / TRB_BYTES).map_err(|_| unusable)?;
        let entry = EventRingSegmentTableEntry::new()
            .with_ring_segment_base_address(base)
            .with_ring_segment_size(trbs);
        let offset = ENTRY_BYTES * u64::from(self.size);
        if usable(entry).is_none() || offset + ENTRY_BYTES > self.table.bytes() {
            return Err(unusable);
        }
        self.segments
            .push(Segment {
                memory,
                trbs,
                first_pass,
            })
            .map_err(|_| unusable)?;
        let bytes: [u8; 16] = zerocopy::transmute!(entry);
        let at = Iova::new(self.base.iova().as_u64() + offset);
        self.table.write(at, &bytes)?;
        self.size += 1;
        Ok(())
    }

    /// Segment `segment`.
    fn at(&self, segment: u8) -> &Segment<M> {
        &self.segments[usize::from(segment)]
    }

    /// The length of `segment` in TRBs.
    fn trbs(&self, segment: u8) -> u16 {
        self.at(segment).trbs
    }

    /// TRB `offset` of `segment`.
    fn read(&self, segment: u8, offset: u16) -> Result<Trb, EventError> {
        Ok(self
            .at(segment)
            .memory
            .read_trb(self.address(segment, offset))?)
    }

    /// The address of TRB `offset` of `segment`.
    fn address(&self, segment: u8, offset: u16) -> Iova {
        let base = self.at(segment).memory.iova().as_u64();
        Iova::new(base + TRB_BYTES * u64::from(offset))
    }
}

#[cfg(test)]
mod tests {
    //! The guest's event ring against a reference controller writing the
    //! guest's ring itself, and the ring of the hypervisor's own against a
    //! reference controller writing it: a guest reading its ring through the
    //! layer must read exactly what it reads with nothing between it and the
    //! controller.

    use alloc::vec::Vec;

    use proptest::prelude::*;

    use super::{EventError, GuestEventRing, Pushed, Room, SHADOW_SEGMENTS, ShadowEventRing};
    use crate::{
        DmaSpace, Iova,
        iova::TestMemory,
        layout::{
            CommandCompletionEventTrb, CompletionCode, EventRingSegmentTableEntry,
            HostControllerEventTrb, Ptr16, Ptr64, TransferEventTrb, Trb, TrbType, TrbView,
        },
        ring::model::{EventConsumer, EventController, TestRun},
    };

    /// Where the guest's Event Ring Segment Table is.
    const TABLE: u64 = 0x10_0000;

    /// Where the guest's segments are, a page each.
    const SEGMENTS: u64 = 0x20_0000;

    /// Where the table of the ring of the hypervisor's own is.
    const SHADOW_TABLE: u64 = 0x80_0000;

    /// Where its segments are, a page each.
    const SHADOW_SEGMENTS_AT: u64 = 0x90_0000;

    /// A Transfer Event numbered `number`, an event the guest is to see.
    fn event(number: u64) -> Trb {
        TransferEventTrb::typed()
            .with_trb_pointer(number)
            .with_completion_code(CompletionCode::Success.into())
            .into_trb()
    }

    /// A Command Completion Event numbered `number`, an event the layer hides.
    fn hidden(number: u64) -> Trb {
        CommandCompletionEventTrb::typed()
            .with_command_trb_pointer(Ptr16::new(Iova::new(16 * number)).expect("aligned"))
            .with_completion_code(CompletionCode::Success.into())
            .into_trb()
    }

    /// Whether the layer hides `event` from the guest: the layer's own events,
    /// and the controller reporting the ring of the hypervisor's own full.
    fn hides(event: Trb) -> bool {
        let full = event.view::<HostControllerEventTrb>().is_some_and(|event| {
            event.completion_code().known() == Some(CompletionCode::EventRingFullError)
        });
        full || event.trb_type().known() == Some(TrbType::CommandCompletionEvent)
    }

    /// The pointer to `at`.
    fn ptr(at: Iova) -> Ptr16 {
        Ptr16::new(at).expect("a TRB address")
    }

    /// A ring of the hypervisor's own, of segments of `sizes` TRBs.
    fn shadow<'m>(memory: &'m TestMemory, sizes: &[u16]) -> ShadowEventRing<TestRun<'m>> {
        let table = TestRun::new(memory, Iova::new(SHADOW_TABLE), 16 * SHADOW_SEGMENTS as u64);
        let segments = (0..).zip(sizes).map(|(index, &trbs)| {
            let at = Iova::new(SHADOW_SEGMENTS_AT + 0x1000 * index);
            TestRun::new(memory, at, 16 * u64::from(trbs))
        });
        ShadowEventRing::new(table, segments).expect("a ring")
    }

    /// What is done to the two worlds.
    #[derive(Clone, Debug)]
    enum Action {
        /// The controller has this many events for the guest.
        Produce(u8),
        /// The controller has this many events the layer hides.
        Hidden(u8),
        /// The guest reads at most this many events, and writes its ERDP if
        /// it read any.
        Consume(u8),
        /// The guest adds a segment of this many TRBs to its ring.
        Grow(u16),
        /// The guest removes the last segment of its ring.
        Shrink,
        /// The layer adds a segment of this many TRBs to its own ring.
        GrowShadow(u16),
    }

    /// Any action.
    fn action() -> impl Strategy<Value = Action> {
        prop_oneof![
            5 => (1..=6_u8).prop_map(Action::Produce),
            2 => (1..=4_u8).prop_map(Action::Hidden),
            5 => (1..=12_u8).prop_map(Action::Consume),
            1 => (16..=40_u16).prop_map(Action::Grow),
            1 => Just(Action::Shrink),
            1 => (16..=64_u16).prop_map(Action::GrowShadow),
        ]
    }

    /// A guest reading its Event Ring straight from a reference controller,
    /// and the same guest reading it through the layer, the controller
    /// writing the ring of the hypervisor's own.
    struct Worlds<'m> {
        /// The memory of the first world.
        bare: &'m TestMemory,
        /// The controller writing the guest's ring in the first world.
        bare_controller: EventController,
        /// The guest reading it.
        bare_guest: EventConsumer,
        /// The memory of the second world.
        layered: &'m TestMemory,
        /// The controller writing the ring of the hypervisor's own.
        controller: EventController,
        /// The ring of the hypervisor's own.
        shadow: ShadowEventRing<TestRun<'m>>,
        /// The guest's ring, as the layer writes it.
        ring: GuestEventRing,
        /// The guest reading it.
        guest: EventConsumer,
        /// The events made so far.
        made: u64,
        /// The shadow segments added so far.
        added: u64,
        /// The events the guest has read so far, in either world.
        read: usize,
    }

    impl<'m> Worlds<'m> {
        /// Both worlds, the guest's ring of segments of `guest` TRBs and the
        /// layer's of `shadow`.
        fn new(
            bare: &'m TestMemory,
            layered: &'m TestMemory,
            guest: &[u16],
            shadow_sizes: &[u16],
        ) -> Self {
            let bare_guest = EventConsumer::new(bare, Iova::new(TABLE), SEGMENTS, guest);
            let bare_controller = EventController::new(
                bare,
                bare_guest.table(),
                bare_guest.size(),
                bare_guest.erdp(),
            );
            let layered_guest = EventConsumer::new(layered, Iova::new(TABLE), SEGMENTS, guest);
            let table = Ptr64::new(layered_guest.table()).expect("a page");
            let ring = GuestEventRing::start(
                layered,
                table,
                layered_guest.size(),
                ptr(layered_guest.erdp()),
            )
            .expect("a guest ring");
            let shadow = shadow(layered, shadow_sizes);
            let controller = EventController::new(
                layered,
                shadow.table().iova(),
                shadow.size(),
                shadow.dequeue().0.iova(),
            );
            Self {
                bare,
                bare_controller,
                bare_guest,
                layered,
                controller,
                shadow,
                ring,
                guest: layered_guest,
                made: 0,
                added: shadow_sizes.len() as u64,
                read: 0,
            }
        }

        /// Does `action` in both worlds, and checks the guest read the same
        /// in both.
        fn act(&mut self, action: &Action) {
            match *action {
                Action::Produce(count) => {
                    for _ in 0..count {
                        self.made += 1;
                        self.bare_controller.queue(event(self.made));
                        self.controller.queue(event(self.made));
                    }
                    self.bare_controller.run(self.bare);
                    self.pump();
                }
                Action::Hidden(count) => {
                    for _ in 0..count {
                        self.made += 1;
                        self.controller.queue(hidden(self.made));
                    }
                    self.pump();
                }
                Action::Consume(most) => {
                    let bare = self.bare_guest.consume(self.bare, most.into());
                    self.read += bare.len();
                    let layered = self.guest.consume(self.layered, most.into());
                    assert_eq!(layered, bare, "the guest reads what it reads bare");
                    if !bare.is_empty() {
                        self.bare_controller.set_erdp(self.bare_guest.erdp());
                        self.bare_controller.run(self.bare);
                        self.ring.set_dequeue(ptr(self.guest.erdp()));
                        self.pump();
                    }
                }
                Action::Grow(trbs) => {
                    if let Some(size) = self.bare_guest.grow(self.bare, trbs) {
                        assert_eq!(self.guest.grow(self.layered, trbs), Some(size));
                        self.bare_controller.set_size(size);
                        self.ring.set_size(size);
                    }
                }
                Action::Shrink => {
                    // The Event Ring Full check cannot see a guest still
                    // reading a removed segment (its ERDP is outside the ring
                    // the controller uses), so a guest lagging there can be
                    // overrun (xHCI Figure 4-12, §4.9.4.2). It removes a
                    // segment only having read everything, with the controller
                    // in a segment that stays.
                    self.catch_up();
                    let size = self.bare_guest.size();
                    let staying = self.bare_controller.segment() + 1 < size;
                    let quiet = self.bare_controller.queued() == 0 && staying;
                    if let Some(size) = quiet.then(|| self.bare_guest.shrink()).flatten() {
                        assert_eq!(self.guest.shrink(), Some(size));
                        self.bare_controller.set_size(size);
                        self.ring.set_size(size);
                    }
                }
                Action::GrowShadow(trbs) => {
                    let at = Iova::new(SHADOW_SEGMENTS_AT + 0x1000 * self.added);
                    let segment = TestRun::new(self.layered, at, 16 * u64::from(trbs));
                    if let Ok(size) = self.shadow.append(segment) {
                        self.added += 1;
                        self.controller.set_size(size);
                        self.pump();
                    }
                }
            }
        }

        /// The layer's work: the controller writes what it may into the ring
        /// of the hypervisor's own, and the layer passes the events the guest
        /// is to see on to its ring, until neither can do more.
        fn pump(&mut self) {
            loop {
                self.controller.run(self.layered);
                let mut consumed = false;
                while let Some(event) = self.shadow.peek().expect("the ring") {
                    if !hides(event) {
                        let pushed = self.ring.push(self.layered, event).expect("the guest ring");
                        if pushed != Pushed::Written {
                            break;
                        }
                    }
                    self.shadow.advance();
                    consumed = true;
                }
                if !consumed {
                    return;
                }
                self.controller.set_erdp(self.shadow.dequeue().0.iova());
            }
        }

        /// Reads both rings until there is nothing left to read.
        fn catch_up(&mut self) {
            for _ in 0..1_000 {
                let before = self.read;
                self.act(&Action::Consume(u8::MAX));
                if self.read == before {
                    return;
                }
            }
        }

        /// Reads both rings to the end.
        fn finish(&mut self) {
            for _ in 0..10_000 {
                self.act(&Action::Consume(64));
                let quiet = self.bare_controller.queued() == 0 && self.controller.queued() == 0;
                if quiet && self.shadow.peek().expect("the ring").is_none() {
                    break;
                }
            }
            self.act(&Action::Consume(64));
            assert_eq!(self.bare_controller.queued(), 0);
        }
    }

    proptest! {
        #[test]
        fn a_guest_reads_its_event_ring_through_the_layer_as_it_does_bare(
            guest in prop::collection::vec(16..=40_u16, 1..=3),
            shadow_sizes in prop::collection::vec(16..=64_u16, 1..=2),
            actions in prop::collection::vec(action(), 1..120),
        ) {
            let bare = TestMemory::new();
            let layered = TestMemory::new();
            let mut worlds = Worlds::new(&bare, &layered, &guest, &shadow_sizes);
            for action in &actions {
                worlds.act(action);
            }
            worlds.finish();
        }
    }

    /// A guest ring of segments of `sizes` TRBs and its consumer.
    fn guest_ring(memory: &TestMemory, sizes: &[u16]) -> (GuestEventRing, EventConsumer) {
        let consumer = EventConsumer::new(memory, Iova::new(TABLE), SEGMENTS, sizes);
        let table = Ptr64::new(consumer.table()).expect("a page");
        let ring = GuestEventRing::start(memory, table, consumer.size(), ptr(consumer.erdp()))
            .expect("a guest ring");
        (ring, consumer)
    }

    #[test]
    fn a_ring_is_full_one_slot_early_and_says_so_once() {
        let memory = TestMemory::new();
        let (mut ring, _) = guest_ring(&memory, &[16]);
        for number in 1..=15 {
            assert_eq!(ring.room(&memory), Ok(Room::Yes));
            assert_eq!(ring.push(&memory, event(number)), Ok(Pushed::Written));
        }
        // One TRB left, and the next segment's base is the ERDP.
        assert_eq!(ring.room(&memory), Ok(Room::Last));
        assert_eq!(ring.push(&memory, event(16)), Ok(Pushed::Full));
        let error = memory
            .read_trb(Iova::new(SEGMENTS + 15 * 16))
            .expect("ring memory")
            .view::<HostControllerEventTrb>()
            .expect("a Host Controller Event");
        assert_eq!(
            error.completion_code().known(),
            Some(CompletionCode::EventRingFullError)
        );
        assert_eq!(ring.room(&memory), Ok(Room::No));
        assert_eq!(ring.push(&memory, event(16)), Ok(Pushed::Stalled));
        assert!(!ring.is_empty());
    }

    #[test]
    fn a_ring_full_within_a_segment_is_the_enqueue_pointer_just_behind_the_dequeue_pointer() {
        let memory = TestMemory::new();
        let (mut ring, _) = guest_ring(&memory, &[32]);
        for number in 1..=4 {
            assert_eq!(ring.push(&memory, event(number)), Ok(Pushed::Written));
        }
        // The guest has read those four events.
        ring.set_dequeue(ptr(Iova::new(SEGMENTS + 4 * 16)));
        // The rest of the segment, then three TRBs of the next pass: the
        // fourth, behind the guest, is the one kept.
        for number in 5..=35 {
            assert_eq!(ring.push(&memory, event(number)), Ok(Pushed::Written));
        }
        assert_eq!(ring.room(&memory), Ok(Room::Last));
        assert_eq!(ring.push(&memory, event(36)), Ok(Pushed::Full));
        assert_eq!(ring.room(&memory), Ok(Room::No));
    }

    #[test]
    fn a_dequeue_pointer_write_that_frees_one_slot_fills_it_with_another_full_error() {
        let memory = TestMemory::new();
        let (mut ring, mut consumer) = guest_ring(&memory, &[16]);
        for number in 1..=16 {
            let _ = ring.push(&memory, event(number));
        }
        assert_eq!(consumer.consume(&memory, 1).len(), 1);
        ring.set_dequeue(ptr(consumer.erdp()));
        assert_eq!(ring.room(&memory), Ok(Room::Last));
        assert_eq!(ring.push(&memory, event(16)), Ok(Pushed::Full));
        // Fourteen events and two Event Ring Full Errors are left. Reading
        // them all and writing the same ERDP as before empties the ring.
        let rest = consumer.consume(&memory, 64);
        assert_eq!(rest.len(), 16);
        let full = |trb: &Trb| trb.view::<HostControllerEventTrb>().is_some();
        assert_eq!(rest.iter().filter(|trb| full(trb)).count(), 2);
        assert!(rest[14..].iter().all(full));
        assert_eq!(consumer.erdp(), Iova::new(SEGMENTS + 16));
        ring.set_dequeue(ptr(consumer.erdp()));
        assert!(ring.is_empty());
        assert_eq!(ring.room(&memory), Ok(Room::Yes));
    }

    #[test]
    fn the_last_slot_of_a_segment_has_room_unless_the_next_segment_is_where_the_guest_is() {
        let memory = TestMemory::new();
        let (mut ring, _) = guest_ring(&memory, &[16, 16]);
        // The guest is in the middle of the second segment.
        ring.set_dequeue(ptr(Iova::new(SEGMENTS + 0x1000 + 8 * 16)));
        for number in 1..=15 {
            assert_eq!(ring.push(&memory, event(number)), Ok(Pushed::Written));
        }
        assert_eq!(ring.room(&memory), Ok(Room::Yes));
        assert_eq!(ring.push(&memory, event(16)), Ok(Pushed::Written));
        // Now in the second segment, up to the guest.
        for number in 17..=23 {
            assert_eq!(ring.push(&memory, event(number)), Ok(Pushed::Written));
        }
        assert_eq!(ring.room(&memory), Ok(Room::Last));

        let memory = TestMemory::new();
        let (mut ring, _) = guest_ring(&memory, &[16, 16]);
        ring.set_dequeue(ptr(Iova::new(SEGMENTS + 0x1000)));
        for number in 1..=15 {
            assert_eq!(ring.push(&memory, event(number)), Ok(Pushed::Written));
        }
        // One slot left, and the guest is at the next segment's first TRB.
        assert_eq!(ring.room(&memory), Ok(Room::Last));
    }

    #[test]
    fn the_producer_cycle_state_toggles_at_each_wrap() {
        let memory = TestMemory::new();
        let (mut ring, mut consumer) = guest_ring(&memory, &[16, 16]);
        for round in 0..5_u64 {
            for number in 0..10 {
                assert_eq!(
                    ring.push(&memory, event(round * 10 + number)),
                    Ok(Pushed::Written)
                );
            }
            let read = consumer.consume(&memory, 64);
            let numbers: Vec<_> = read.iter().map(Trb::parameter).collect();
            let expected: Vec<_> = (round * 10..round * 10 + 10).collect();
            assert_eq!(numbers, expected);
            ring.set_dequeue(ptr(consumer.erdp()));
            assert!(ring.is_empty());
        }
    }

    #[test]
    fn a_table_with_no_usable_first_entry_starts_no_ring() {
        let memory = TestMemory::new();
        memory.ram(Iova::new(TABLE), 0x1000);
        let table = Ptr64::new(Iova::new(TABLE)).expect("a page");
        let dequeue = ptr(Iova::new(SEGMENTS));
        assert_eq!(
            GuestEventRing::start(&memory, table, 0, dequeue),
            Err(EventError::NoSegments)
        );
        for (base, trbs) in [(SEGMENTS, 8), (SEGMENTS, 4097), (0x2_FFC0, 16)] {
            let entry = EventRingSegmentTableEntry::new()
                .with_ring_segment_base_address(Ptr64::new(Iova::new(base)).expect("aligned"))
                .with_ring_segment_size(trbs);
            let bytes: [u8; 16] = zerocopy::transmute!(entry);
            memory
                .write(Iova::new(TABLE), &bytes)
                .expect("table memory");
            assert_eq!(
                GuestEventRing::start(&memory, table, 1, dequeue),
                Err(EventError::Segment { index: 0, entry })
            );
        }
    }

    #[test]
    fn a_shadow_ring_is_read_by_cycle_and_its_dequeue_pointer_names_its_segment() {
        let memory = TestMemory::new();
        let mut ring = shadow(&memory, &[16, 16]);
        assert_eq!(ring.table().iova(), Iova::new(SHADOW_TABLE));
        assert_eq!(ring.size(), 2);
        let mut controller = EventController::new(
            &memory,
            ring.table().iova(),
            ring.size(),
            ring.dequeue().0.iova(),
        );
        for round in 0..4_u64 {
            for number in 0..20 {
                controller.queue(event(round * 20 + number));
            }
            controller.run(&memory);
            for number in 0..20 {
                let read = ring.peek().expect("the ring").expect("an event");
                assert_eq!(read.parameter(), round * 20 + number);
                ring.advance();
            }
            assert_eq!(ring.peek(), Ok(None));
            let (pointer, segment) = ring.dequeue();
            let at = (round + 1) * 20 % 32;
            let base = SHADOW_SEGMENTS_AT + 0x1000 * (at / 16);
            assert_eq!(pointer.iova(), Iova::new(base + 16 * (at % 16)));
            assert_eq!(u64::from(segment), at / 16);
            controller.set_erdp(pointer.iova());
        }
    }

    /// A ring of the hypervisor's own of one segment, written to its last TRB
    /// and read, then grown by a segment, with its controller.
    fn grown(memory: &TestMemory) -> (ShadowEventRing<TestRun<'_>>, EventController) {
        let mut ring = shadow(memory, &[16]);
        let mut controller =
            EventController::new(memory, ring.table().iova(), 1, ring.dequeue().0.iova());
        for number in 0..15 {
            controller.queue(event(number));
        }
        controller.run(memory);
        for _ in 0..15 {
            assert!(ring.peek().expect("the ring").is_some());
            ring.advance();
        }
        controller.set_erdp(ring.dequeue().0.iova());
        (ring, controller)
    }

    #[test]
    fn a_segment_added_is_read_once_the_controller_takes_it() {
        let memory = TestMemory::new();
        let (mut ring, mut controller) = grown(&memory);
        // Added while the controller is at the last TRB of the first segment:
        // it takes the new one next.
        let segment = TestRun::new(&memory, Iova::new(SHADOW_SEGMENTS_AT + 0x1000), 16 * 16);
        controller.set_size(ring.append(segment).expect("room for a segment"));
        controller.queue(event(15));
        controller.queue(event(16));
        controller.run(&memory);
        assert_eq!(read_all(&mut ring), [15, 16]);
        assert_eq!(
            ring.dequeue().0.iova(),
            Iova::new(SHADOW_SEGMENTS_AT + 0x1000 + 16)
        );
    }

    #[test]
    fn a_segment_added_after_the_controller_wrapped_is_left_for_the_next_pass() {
        let memory = TestMemory::new();
        let (mut ring, mut controller) = grown(&memory);
        // The controller fills the last TRB and wraps before the segment is
        // added.
        controller.queue(event(15));
        controller.run(&memory);
        let segment = TestRun::new(&memory, Iova::new(SHADOW_SEGMENTS_AT + 0x1000), 16 * 16);
        controller.set_size(ring.append(segment).expect("room for a segment"));
        assert_eq!(
            ring.peek()
                .expect("the ring")
                .map(|event| event.parameter()),
            Some(15)
        );
        ring.advance();
        // Neither the added segment nor the first has an event yet.
        assert_eq!(ring.peek(), Ok(None));
        controller.queue(event(16));
        controller.run(&memory);
        assert_eq!(
            ring.peek()
                .expect("the ring")
                .map(|event| event.parameter()),
            Some(16)
        );
        assert_eq!(ring.dequeue().1, 0);
    }

    /// The numbers of the events `ring` holds, read until it holds no more.
    fn read_all(ring: &mut ShadowEventRing<TestRun<'_>>) -> Vec<u64> {
        core::iter::from_fn(|| {
            let event = ring.peek().expect("the ring")?;
            ring.advance();
            Some(event.parameter())
        })
        .collect()
    }

    #[test]
    fn a_reader_a_pass_behind_is_not_misled_by_a_segment_taken_on_the_next_pass() {
        let memory = TestMemory::new();
        let mut ring = shadow(&memory, &[16]);
        let mut controller =
            EventController::new(&memory, ring.table().iova(), 1, ring.dequeue().0.iova());
        for number in 0..10 {
            controller.queue(event(number));
        }
        controller.run(&memory);
        assert_eq!(read_all(&mut ring), (0..10).collect::<Vec<_>>());
        controller.set_erdp(ring.dequeue().0.iova());
        // The rest of the first pass, and nine events of the second.
        for number in 10..25 {
            controller.queue(event(number));
        }
        controller.run(&memory);
        // The reader reads to the end of the first pass, and looks no further.
        for number in 10..16 {
            assert_eq!(
                ring.peek()
                    .expect("the ring")
                    .map(|event| event.parameter()),
                Some(number)
            );
            ring.advance();
        }
        // A segment is added; the controller, on its second pass, fills the
        // first segment and takes the added one.
        let segment = TestRun::new(&memory, Iova::new(SHADOW_SEGMENTS_AT + 0x1000), 16 * 16);
        controller.set_size(ring.append(segment).expect("room for a segment"));
        controller.set_erdp(Iova::new(SHADOW_SEGMENTS_AT));
        for number in 25..34 {
            controller.queue(event(number));
        }
        controller.run(&memory);
        // The added segment's events are of the second pass: the first
        // segment's come first.
        assert_eq!(read_all(&mut ring), (16..34).collect::<Vec<_>>());
    }

    #[test]
    fn memory_unfit_for_a_shadow_ring_is_refused() {
        let memory = TestMemory::new();
        let table = |at| TestRun::new(&memory, Iova::new(at), 16 * SHADOW_SEGMENTS as u64);
        let segment = |at, trbs: u64| TestRun::new(&memory, Iova::new(at), 16 * trbs);
        let unusable = |at, bytes| EventError::Unusable {
            at: Iova::new(at),
            bytes,
        };
        assert_eq!(
            ShadowEventRing::new(table(0x1_0010), [segment(0x2_0000, 16)]).map(|_| ()),
            Err(unusable(0x1_0010, 128))
        );
        assert_eq!(
            ShadowEventRing::new(table(0x3_0000), [segment(0x4_0000, 8)]).map(|_| ()),
            Err(unusable(0x4_0000, 128))
        );
        assert_eq!(
            ShadowEventRing::new(table(0x5_0000), core::iter::empty()).map(|_| ()),
            Err(unusable(0x5_0000, 128))
        );
        let mut ring =
            ShadowEventRing::new(table(0x6_0000), [segment(0x7_0000, 16)]).expect("a ring");
        for index in 1..SHADOW_SEGMENTS as u64 {
            ring.append(segment(0x7_0000 + 0x1000 * index, 16))
                .expect("room for a segment");
        }
        let at = 0x7_0000 + 0x1000 * SHADOW_SEGMENTS as u64;
        assert_eq!(ring.append(segment(at, 16)), Err(unusable(at, 256)));
    }
}
