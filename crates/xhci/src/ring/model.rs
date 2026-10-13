//! Reference models of the parties to a ring, each written from the
//! specification's description of that party alone, for the ring types to be
//! tested against.

use alloc::{collections::VecDeque, vec::Vec};

use proptest::prelude::*;

use super::{Cursor, RingError, TRB_BYTES};
use crate::{
    DmaSpace, Iova,
    iova::TestMemory,
    layout::{LinkTrb, NormalTrb, Ptr16, Trb, TrbView},
};

/// Bytes in a page of test memory.
const PAGE: u64 = 4096;

/// Where the rings a [`Producer`] builds are: each segment is given a page of
/// its own, from here on.
const RINGS: u64 = 0x10_0000;

/// One segment of a ring: TRBs from `base`, the last of them a Link TRB to the
/// next segment in ring order.
#[derive(Clone, Copy, Debug)]
struct Segment {
    /// Its first TRB.
    base: Iova,
    /// Its TRBs, its Link TRB included.
    trbs: u64,
    /// Whether its Link TRB has Toggle Cycle set.
    toggle: bool,
}

impl Segment {
    /// The address of its TRB `index`.
    fn at(self, index: u64) -> Iova {
        Iova::new(self.base.as_u64() + index * TRB_BYTES)
    }

    /// The index of its Link TRB.
    fn link(self) -> u64 {
        self.trbs - 1
    }

    /// The index of the TRB at `at`, if the segment holds it.
    fn index_of(self, at: Iova) -> Option<u64> {
        let offset = at.as_u64().checked_sub(self.base.as_u64())?;
        let index = offset / TRB_BYTES;
        (offset % TRB_BYTES == 0 && index < self.trbs).then_some(index)
    }
}

/// How a ring is laid out when it is created.
#[derive(Clone, Debug)]
pub(super) struct Shape {
    /// Each segment's length in TRBs, its Link TRB included, and where in its
    /// page it begins, in TRBs.
    segments: Vec<(u64, u64)>,
    /// The segment whose Link TRB has Toggle Cycle set.
    toggle: usize,
    /// The TRB of the first segment the consumer starts at.
    start: u64,
    /// The cycle state the ring starts with: its consumer's DCS or RCS.
    cycle: bool,
}

/// Any ring of one to four segments of up to 20 TRBs, started anywhere in its
/// first segment with either cycle state, one Link TRB toggling the cycle.
pub(super) fn shape() -> impl Strategy<Value = Shape> {
    prop::collection::vec((2..=20_u64, 0..=200_u64), 1..=4)
        .prop_flat_map(|segments| {
            let count = segments.len();
            let first = segments[0].0;
            (Just(segments), 0..count, 0..first - 1, any::<bool>())
        })
        .prop_map(|(segments, toggle, start, cycle)| Shape {
            segments,
            toggle,
            start,
            cycle,
        })
}

/// What a producer and the consumer of its ring are asked to do.
#[derive(Clone, Debug)]
pub(super) enum Op {
    /// Publish a TD of this many TRBs, if the ring has room for it.
    Publish(u64),
    /// Consume at most this many TRBs.
    Consume(usize),
    /// Grow the ring by a segment of `trbs` TRBs at `offset` TRBs into its
    /// page, its TRBs initialized with the producer's cycle state if
    /// `cycle_of_producer`, else with the other.
    Grow {
        /// The new segment's TRBs, its Link TRB included.
        trbs: u64,
        /// Where in its page it begins, in TRBs.
        offset: u64,
        /// Which of the two ways of xHCI §4.9.2.3 it is initialized in.
        cycle_of_producer: bool,
    },
}

/// Any request to a producer or a consumer.
pub(super) fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (1..=4_u64).prop_map(Op::Publish),
        3 => (1..=8_usize).prop_map(Op::Consume),
        1 => (2..=20_u64, 0..=200_u64, any::<bool>()).prop_map(|(trbs, offset, cycle_of_producer)| Op::Grow {
            trbs,
            offset,
            cycle_of_producer,
        }),
    ]
}

/// Software producing a transfer or command ring, as xHCI §4.9.2 describes
/// it: it writes TRBs at its Enqueue Pointer with its Producer Cycle State,
/// hands a Link TRB over by writing its Cycle bit as it passes it, and never
/// writes a TRB the consumer owns.
pub(super) struct Producer<'m> {
    /// The memory the ring is in.
    memory: &'m TestMemory,
    /// The segments, in ring order: each links to the next, the last to the
    /// first.
    segments: Vec<Segment>,
    /// The segment and TRB the next TRB is written to, never a Link TRB.
    enqueue: (usize, u64),
    /// The Producer Cycle State.
    pcs: bool,
    /// TRBs published that the consumer has not retired, oldest first.
    pending: VecDeque<(Iova, Trb)>,
    /// TRBs published so far, which numbers each.
    published: u64,
    /// Pages given to segments so far.
    pages: u64,
    /// Where the consumer starts, and with which cycle state.
    start: (Iova, bool),
}

impl<'m> Producer<'m> {
    /// A ring of `shape` in `memory`, every TRB of it not yet handed to the
    /// consumer.
    pub(super) fn new(memory: &'m TestMemory, shape: &Shape) -> Self {
        let mut producer = Self {
            memory,
            segments: Vec::new(),
            enqueue: (0, shape.start),
            pcs: shape.cycle,
            pending: VecDeque::new(),
            published: 0,
            pages: 0,
            start: (Iova::new(0), shape.cycle),
        };
        for &(trbs, offset) in &shape.segments {
            let base = producer.page(offset);
            producer.segments.push(Segment {
                base,
                trbs,
                toggle: false,
            });
        }
        producer.segments[shape.toggle].toggle = true;
        producer.lay_out(shape.start, shape.cycle);
        producer.start = (producer.segments[0].at(shape.start), shape.cycle);
        producer
    }

    /// Where the consumer starts, and with which cycle state.
    pub(super) fn start(&self) -> (Iova, bool) {
        self.start
    }

    /// Publishes a TD of `count` Normal TRBs, each numbered in the order
    /// published, if the ring has room for it.
    pub(super) fn publish_td(&mut self, count: u64) -> bool {
        let slots: u64 = self.segments.iter().map(|segment| segment.trbs - 1).sum();
        if self.pending.len() as u64 + count > slots - 1 {
            return false;
        }
        let mut batch = Vec::new();
        for index in 0..count {
            self.published += 1;
            let last = index + 1 == count;
            let trb = NormalTrb::typed()
                .with_data_buffer_pointer(self.published)
                .with_chain_bit(!last)
                .with_interrupt_on_completion(last)
                .with_cycle_bit(self.pcs)
                .into_trb();
            let (segment, slot) = self.enqueue;
            let at = self.segments[segment].at(slot);
            batch.push((at, trb));
            self.pending.push_back((at, trb));
            self.step(&mut batch, !last);
        }
        self.memory.publish_batch(&batch).expect("ring memory");
        true
    }

    /// The oldest TRB published and not yet retired, which the consumer
    /// retires now.
    pub(super) fn retire(&mut self) -> Option<(Iova, Trb)> {
        self.pending.pop_front()
    }

    /// Inserts a new segment of `trbs` TRBs, at `offset` TRBs into a page of
    /// its own, after the segment the Enqueue Pointer is in, as xHCI §4.9.2.3
    /// describes: unless the consumer, whose Dequeue Pointer is `dequeue`,
    /// owns that segment's Link TRB, which is the only one rewritten.
    ///
    /// With `cycle_of_producer`, the new segment's TRBs are initialized with
    /// the Producer Cycle State and both Link TRBs toggle the cycle across it;
    /// otherwise they get the other cycle state and the cycle is not toggled
    /// on the way into it. Either way the cycle toggles across the pair as it
    /// did across the old Link TRB.
    pub(super) fn grow(
        &mut self,
        trbs: u64,
        offset: u64,
        cycle_of_producer: bool,
        dequeue: Iova,
    ) -> bool {
        let segment = self.enqueue.0;
        if self.consumer_owns(dequeue, (segment, self.segments[segment].link())) {
            return false;
        }
        let toggle = self.segments[segment].toggle;
        let (cycle, into, out_of) = if cycle_of_producer {
            (self.pcs, true, !toggle)
        } else {
            (!self.pcs, false, toggle)
        };
        let base = self.page(offset);
        self.segments.insert(
            segment + 1,
            Segment {
                base,
                trbs,
                toggle: out_of,
            },
        );
        self.initialize(segment + 1, cycle);
        self.segments[segment].toggle = into;
        let old = self.segments[segment];
        let handed = self
            .memory
            .read_trb(old.at(old.link()))
            .expect("ring memory")
            .cycle_bit();
        let (at, link) = self.link(segment, handed, false);
        self.memory.publish_trb(at, link).expect("ring memory");
        true
    }

    /// Whether the TRB at `position` lies between the consumer's Dequeue
    /// Pointer `dequeue` and the Enqueue Pointer, so that the consumer owns it
    /// (xHCI §4.9).
    fn consumer_owns(&self, dequeue: Iova, position: (usize, u64)) -> bool {
        let mut at = self
            .segments
            .iter()
            .enumerate()
            .find_map(|(segment, here)| here.index_of(dequeue).map(|slot| (segment, slot)))
            .expect("the dequeue pointer is in the ring");
        while at != self.enqueue {
            if at == position {
                return true;
            }
            at = if at.1 == self.segments[at.0].link() {
                ((at.0 + 1) % self.segments.len(), 0)
            } else {
                (at.0, at.1 + 1)
            };
        }
        false
    }

    /// Moves the Enqueue Pointer past the TRB just written. At a Link TRB it
    /// hands the Link TRB over, with Chain bit `chain`, adding it to `batch`,
    /// and follows it.
    fn step(&mut self, batch: &mut Vec<(Iova, Trb)>, chain: bool) {
        let (segment, slot) = self.enqueue;
        if slot + 1 < self.segments[segment].link() {
            self.enqueue.1 += 1;
            return;
        }
        batch.push(self.link(segment, self.pcs, chain));
        self.pcs ^= self.segments[segment].toggle;
        self.enqueue = ((segment + 1) % self.segments.len(), 0);
    }

    /// Segment `index`'s Link TRB, with Cycle bit `cycle` and Chain bit
    /// `chain`, and where it is.
    fn link(&self, index: usize, cycle: bool, chain: bool) -> (Iova, Trb) {
        let segment = self.segments[index];
        let next = self.segments[(index + 1) % self.segments.len()];
        let trb = LinkTrb::typed()
            .with_ring_segment_pointer(Ptr16::new(next.base).expect("a segment base"))
            .with_toggle_cycle(segment.toggle)
            .with_chain_bit(chain)
            .with_cycle_bit(cycle)
            .into_trb();
        (segment.at(segment.link()), trb)
    }

    /// Writes every TRB of the ring with the Cycle bit its consumer, starting
    /// at TRB `start` of the first segment with cycle state `cycle`, does not
    /// execute it with on its first pass.
    ///
    /// A ring started at the first TRB of a segment is all of the other Cycle
    /// bit, as xHCI §4.9.2 asks. A ring started further in, as one is when a
    /// used ring is handed over at its Dequeue Pointer, holds TRBs before the
    /// start that the consumer reaches only after a Link TRB toggled its cycle
    /// state, and those are of the cycle state it started with.
    fn lay_out(&self, start: u64, cycle: bool) {
        let mut cycle = cycle;
        let (mut segment, mut slot) = (0, start);
        loop {
            let here = self.segments[segment];
            if slot == here.link() {
                let (at, link) = self.link(segment, !cycle, false);
                self.memory.publish_trb(at, link).expect("ring memory");
                cycle ^= here.toggle;
                segment = (segment + 1) % self.segments.len();
                slot = 0;
            } else {
                self.memory
                    .publish_trb(here.at(slot), Trb::new().with_cycle_bit(!cycle))
                    .expect("ring memory");
                slot += 1;
            }
            if (segment, slot) == (0, start) {
                return;
            }
        }
    }

    /// Writes segment `index` as a new segment is initialized: every TRB of
    /// Cycle bit `cycle`, the last a Link TRB to the next segment.
    fn initialize(&self, index: usize, cycle: bool) {
        let segment = self.segments[index];
        for slot in 0..segment.link() {
            self.memory
                .publish_trb(segment.at(slot), Trb::new().with_cycle_bit(cycle))
                .expect("ring memory");
        }
        let (at, link) = self.link(index, cycle, false);
        self.memory.publish_trb(at, link).expect("ring memory");
    }

    /// The TRB `offset` TRBs into a page of memory of its own.
    fn page(&mut self, offset: u64) -> Iova {
        let page = RINGS + self.pages * PAGE;
        self.pages += 1;
        self.memory.ram(Iova::new(page), PAGE);
        Iova::new(page + offset * TRB_BYTES)
    }
}

/// Any TRB a ring in the `bytes` of memory from `base` may hold: Normal TRBs,
/// Link TRBs to anywhere in it or just past it, and arbitrary bits.
pub(super) fn any_trb(base: u64, bytes: u64) -> impl Strategy<Value = Trb> {
    let trbs = bytes / TRB_BYTES;
    prop_oneof![
        3 => (any::<u64>(), any::<bool>()).prop_map(|(number, cycle)| {
            NormalTrb::typed()
                .with_data_buffer_pointer(number)
                .with_cycle_bit(cycle)
                .into_trb()
        }),
        1 => (0..trbs + 8, any::<bool>(), any::<bool>()).prop_map(move |(index, toggle, cycle)| {
            let to = Iova::new(base + index * TRB_BYTES);
            LinkTrb::typed()
                .with_ring_segment_pointer(Ptr16::new(to).expect("a TRB address"))
                .with_toggle_cycle(toggle)
                .with_cycle_bit(cycle)
                .into_trb()
        }),
        1 => any::<[u8; 16]>().prop_map(Trb::from_le_bytes),
    ]
}

/// Why a consumer stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Consumed {
    /// The next TRB was not handed over.
    Empty,
    /// It retired as many TRBs as it was asked to.
    Full,
    /// The ring could not be followed.
    Failed(RingError),
}

/// What a controller retires from the ring at `at` with Consumer Cycle State
/// `ccs`, as xHCI §4.9.2.2 describes it: the TRBs it executes, at most `most`
/// of them, and why it stopped.
pub(super) fn consume(
    memory: &impl DmaSpace,
    mut at: Iova,
    mut ccs: bool,
    most: usize,
) -> (Vec<(Iova, Trb)>, Consumed) {
    let mut retired = Vec::new();
    let mut links_in_a_row = 0;
    while retired.len() < most {
        let trb = match memory.read_trb(at) {
            Ok(trb) => trb,
            Err(error) => return (retired, Consumed::Failed(error.into())),
        };
        if trb.cycle_bit() != ccs {
            return (retired, Consumed::Empty);
        }
        if let Some(link) = trb.view::<LinkTrb>() {
            links_in_a_row += 1;
            if links_in_a_row > Cursor::MAX_HOPS {
                return (retired, Consumed::Failed(RingError::LinkLoop { at }));
            }
            at = link.ring_segment_pointer().iova();
            if link.toggle_cycle() {
                ccs = !ccs;
            }
        } else {
            links_in_a_row = 0;
            retired.push((at, trb));
            at = Iova::new(at.as_u64() + TRB_BYTES);
        }
    }
    (retired, Consumed::Full)
}
