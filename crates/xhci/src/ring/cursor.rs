//! A consumer's place in a ring: xHCI §4.9.2.

use super::{RingError, following};
use crate::{
    DmaSpace, Iova,
    layout::{Aligned, LinkTrb, Trb},
};

/// Where a consumer of a ring is: the TRB it executes next, and the Consumer
/// Cycle State that TRB's Cycle bit is compared with (xHCI §4.9.2).
///
/// It follows a ring the way a controller consuming it does, so reading a ring
/// the guest built for a controller through a cursor sees what the controller
/// executes, in the order it executes it: a TRB is the consumer's once its
/// Cycle bit equals the Consumer Cycle State, and a Link TRB the consumer owns
/// is followed to the segment it names, toggling the Cycle State if its Toggle
/// Cycle flag is set (xHCI §4.9.2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    /// The TRB the consumer executes next.
    at: Iova,
    /// The Consumer Cycle State.
    ccs: bool,
}

impl Cursor {
    /// Link TRBs followed in a row before a ring is taken to loop through Link
    /// TRBs alone. A ring has one Link TRB between two TRBs it holds; the
    /// rest is room for segments that hold nothing but their Link TRB.
    pub const MAX_HOPS: usize = 8;

    /// A consumer about to execute the TRB at `dequeue` once its Cycle bit is
    /// `ccs`: a ring's Dequeue Pointer and the cycle state it was given with,
    /// such as an Endpoint Context's TR Dequeue Pointer and DCS.
    #[must_use]
    pub const fn new<const LOW: u32>(dequeue: Aligned<LOW>, ccs: bool) -> Self {
        const { assert!(LOW >= 4, "a TRB is 16-byte aligned") };
        Self {
            at: dequeue.iova(),
            ccs,
        }
    }

    /// The TRB the consumer executes next.
    #[must_use]
    pub const fn at(self) -> Iova {
        self.at
    }

    /// The Consumer Cycle State.
    #[must_use]
    pub const fn ccs(self) -> bool {
        self.ccs
    }

    /// The TRB at the cursor, if the producer has handed it to the consumer.
    ///
    /// A Link TRB the consumer owns is not returned but followed, as a
    /// consumer follows it, so the cursor may have moved however this returns:
    /// past every Link TRB it followed.
    ///
    /// # Errors
    ///
    /// [`RingError::Dma`] if a TRB could not be read, or
    /// [`RingError::LinkLoop`] if [`Self::MAX_HOPS`] Link TRBs were followed
    /// and the TRB after them is a Link TRB too.
    pub fn peek(&mut self, memory: &impl DmaSpace) -> Result<Option<Trb>, RingError> {
        let mut hops = 0;
        loop {
            let trb = memory.read_trb(self.at)?;
            if trb.cycle_bit() != self.ccs {
                return Ok(None);
            }
            let Some(link) = trb.view::<LinkTrb>() else {
                return Ok(Some(trb));
            };
            if hops == Self::MAX_HOPS {
                return Err(RingError::LinkLoop { at: self.at });
            }
            hops += 1;
            self.at = link.ring_segment_pointer().iova();
            self.ccs ^= link.toggle_cycle();
        }
    }

    /// Moves past the TRB at the cursor, which [`Self::peek`] returned, onto
    /// the TRB after it in memory. If that is a Link TRB handed to the
    /// consumer, a controller's Dequeue Pointer would be past it already
    /// (xHCI §4.9.2.2); the cursor is once it is peeked.
    ///
    /// # Errors
    ///
    /// [`RingError::Dma`] if that TRB is the last of the address space.
    pub fn advance(&mut self) -> Result<(), RingError> {
        self.at = following(self.at)?;
        Ok(())
    }

    /// The TRB at the cursor and where it is, if the producer has handed it to
    /// the consumer, moving past it.
    ///
    /// # Errors
    ///
    /// As [`Self::peek`] and [`Self::advance`].
    pub fn next(&mut self, memory: &impl DmaSpace) -> Result<Option<(Iova, Trb)>, RingError> {
        let Some(trb) = self.peek(memory)? else {
            return Ok(None);
        };
        let at = self.at;
        self.advance()?;
        Ok(Some((at, trb)))
    }

    /// Consumes one TRB, including a Link TRB rather than hiding it.
    ///
    /// Link completions can report progress within a control transfer, so an
    /// observer must retain them too. The caller must bound its walk.
    ///
    /// # Errors
    ///
    /// [`RingError::Dma`] if the TRB cannot be reached or advanced past.
    pub fn next_with_links(
        &mut self,
        memory: &impl DmaSpace,
    ) -> Result<Option<(Iova, Trb)>, RingError> {
        let at = self.at;
        let trb = memory.read_trb(at)?;
        if trb.cycle_bit() != self.ccs {
            return Ok(None);
        }
        if let Some(link) = trb.view::<LinkTrb>() {
            self.at = link.ring_segment_pointer().iova();
            self.ccs ^= link.toggle_cycle();
        } else {
            self.advance()?;
        }
        Ok(Some((at, trb)))
    }
}

#[cfg(test)]
mod tests {
    //! The cursor against rings a reference producer builds and against a
    //! reference consumer.

    use alloc::vec::Vec;

    use proptest::prelude::*;

    use super::Cursor;
    use crate::{
        DmaError, DmaSpace, Iova,
        iova::TestMemory,
        layout::{LinkTrb, NormalTrb, Ptr16, Trb, TrbView},
        ring::{
            RingError,
            model::{self, Consumed, Op, Producer},
        },
    };

    /// The pointer to `at`.
    fn ptr(at: u64) -> Ptr16 {
        Ptr16::new(Iova::new(at)).expect("a TRB address")
    }

    /// A Normal TRB numbered `number`, with Cycle bit `cycle`.
    fn normal(number: u64, cycle: bool) -> Trb {
        NormalTrb::typed()
            .with_data_buffer_pointer(number)
            .with_cycle_bit(cycle)
            .into_trb()
    }

    /// A Link TRB to `to`, with Cycle bit `cycle` and Toggle Cycle `toggle`.
    fn link(to: u64, cycle: bool, toggle: bool) -> Trb {
        LinkTrb::typed()
            .with_ring_segment_pointer(ptr(to))
            .with_toggle_cycle(toggle)
            .with_cycle_bit(cycle)
            .into_trb()
    }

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

    /// Everything a cursor reads before it stops, and why it stopped.
    fn drain(memory: &TestMemory, cursor: &mut Cursor, max: usize) -> (Vec<(Iova, Trb)>, Consumed) {
        let mut read = Vec::new();
        while read.len() < max {
            match cursor.next(memory) {
                Ok(Some(trb)) => read.push(trb),
                Ok(None) => return (read, Consumed::Empty),
                Err(error) => return (read, Consumed::Failed(error)),
            }
        }
        (read, Consumed::Full)
    }

    #[test]
    fn a_trb_of_the_other_cycle_is_where_the_ring_ends() {
        let memory = ring(&[normal(1, true), normal(2, true), normal(3, false)]);
        let mut cursor = Cursor::new(ptr(0x1_0000), true);
        let (read, stop) = drain(&memory, &mut cursor, 10);
        assert_eq!(read.len(), 2);
        assert_eq!(stop, Consumed::Empty);
        assert_eq!(cursor.at(), Iova::new(0x1_0020));
        assert_eq!(cursor.peek(&memory), Ok(None));
    }

    #[test]
    fn a_link_toggles_the_cycle_state_only_if_it_says_so() {
        // 10000h: two TRBs, then a Link without Toggle Cycle to 10100h; there
        // one TRB, then a Link with Toggle Cycle back to the start.
        let mut trbs = [Trb::new(); 0x12];
        trbs[0] = normal(1, true);
        trbs[1] = normal(2, true);
        trbs[2] = link(0x1_0100, true, false);
        trbs[0x10] = normal(3, true);
        trbs[0x11] = link(0x1_0000, true, true);
        let memory = ring(&trbs);
        let mut cursor = Cursor::new(ptr(0x1_0000), true);
        let (read, stop) = drain(&memory, &mut cursor, 10);
        let numbers: Vec<_> = read.iter().map(|(_, trb)| trb.parameter()).collect();
        assert_eq!(numbers, [1, 2, 3]);
        assert_eq!(stop, Consumed::Empty);
        assert_eq!((cursor.at(), cursor.ccs()), (Iova::new(0x1_0000), false));
    }

    #[test]
    fn a_link_not_yet_handed_over_ends_the_ring_where_it_is() {
        let memory = ring(&[normal(1, true), link(0x1_0000, false, true)]);
        let mut cursor = Cursor::new(ptr(0x1_0000), true);
        assert_eq!(drain(&memory, &mut cursor, 10).1, Consumed::Empty);
        assert_eq!((cursor.at(), cursor.ccs()), (Iova::new(0x1_0010), true));
    }

    #[test]
    fn a_ring_started_with_a_cycle_state_of_zero_is_read_by_cycle_bits_of_zero() {
        let memory = ring(&[
            normal(1, false),
            normal(2, true),
            link(0x1_0000, true, true),
        ]);
        let mut cursor = Cursor::new(ptr(0x1_0000), false);
        let (read, stop) = drain(&memory, &mut cursor, 10);
        assert_eq!(read, [(Iova::new(0x1_0000), normal(1, false))]);
        assert_eq!(stop, Consumed::Empty);
    }

    #[test]
    fn as_many_links_in_a_row_as_allowed_are_followed_and_one_more_is_a_loop() {
        let chain = |links: u64| {
            let mut trbs: Vec<Trb> = (1..=links)
                .map(|next| link(0x1_0000 + 16 * next, true, false))
                .collect();
            trbs.push(normal(7, true));
            trbs
        };
        let allowed = u64::try_from(Cursor::MAX_HOPS).expect("a small count");
        let memory = ring(&chain(allowed));
        let mut cursor = Cursor::new(ptr(0x1_0000), true);
        assert_eq!(cursor.peek(&memory), Ok(Some(normal(7, true))));

        let memory = ring(&chain(allowed + 1));
        let mut cursor = Cursor::new(ptr(0x1_0000), true);
        assert_eq!(
            cursor.peek(&memory),
            Err(RingError::LinkLoop {
                at: Iova::new(0x1_0000 + 16 * allowed)
            })
        );
    }

    #[test]
    fn a_link_to_itself_without_a_toggle_is_a_loop_and_with_one_an_empty_ring() {
        let memory = ring(&[link(0x1_0000, true, false)]);
        let mut cursor = Cursor::new(ptr(0x1_0000), true);
        assert!(matches!(
            cursor.peek(&memory),
            Err(RingError::LinkLoop { .. })
        ));

        let memory = ring(&[link(0x1_0000, true, true)]);
        let mut cursor = Cursor::new(ptr(0x1_0000), true);
        assert_eq!(cursor.peek(&memory), Ok(None));
        assert_eq!((cursor.at(), cursor.ccs()), (Iova::new(0x1_0000), false));
    }

    #[test]
    fn a_link_out_of_memory_is_reported_where_it_leads() {
        let memory = ring(&[normal(1, true), link(0x8_0000, true, false)]);
        let mut cursor = Cursor::new(ptr(0x1_0000), true);
        let (read, stop) = drain(&memory, &mut cursor, 10);
        assert_eq!(read.len(), 1);
        assert_eq!(
            stop,
            Consumed::Failed(RingError::Dma(DmaError::NotRam {
                iova: Iova::new(0x8_0008)
            }))
        );
    }

    #[test]
    fn the_reserved_low_bits_of_a_link_pointer_are_ignored() {
        let target = 0x1_0040;
        // The pointer's bits 3:0, in the first byte, are RsvdZ: set them all.
        let mut bytes = link(target, true, false).to_le_bytes();
        bytes[0] += 15;
        let link_with_low_bits = Trb::from_le_bytes(bytes);
        let memory = ring(&[
            link_with_low_bits,
            Trb::new(),
            Trb::new(),
            Trb::new(),
            normal(5, true),
        ]);
        let mut cursor = Cursor::new(ptr(0x1_0000), true);
        assert_eq!(
            cursor.next(&memory),
            Ok(Some((Iova::new(target), normal(5, true))))
        );
    }

    #[test]
    fn the_last_trb_of_the_address_space_has_nothing_after_it() {
        let last = u64::MAX - 15;
        let mut cursor = Cursor::new(ptr(last), true);
        assert_eq!(
            cursor.advance(),
            Err(RingError::Dma(DmaError::Range {
                iova: Iova::new(last),
                bytes: 16
            }))
        );
    }

    proptest! {
        #[test]
        fn a_cursor_reads_exactly_what_a_producer_published(
            shape in model::shape(1),
            ops in prop::collection::vec(model::op(), 1..120),
        ) {
            let memory = TestMemory::new();
            let mut producer = Producer::new(&memory, &shape);
            let (start, ccs) = producer.start();
            let mut cursor = Cursor::new(Ptr16::new(start).expect("a TRB"), ccs);
            for op in ops {
                match op {
                    Op::Publish(trbs) => {
                        producer.publish_td(trbs);
                    }
                    Op::Consume(most) => {
                        for _ in 0..most {
                            let read = cursor.next(&memory).expect("the ring is well formed");
                            prop_assert_eq!(read, producer.retire());
                            if read.is_none() {
                                break;
                            }
                        }
                    }
                    Op::Grow { trbs, offset, cycle_of_producer } => {
                        producer.grow(trbs, offset, cycle_of_producer, cursor.at());
                    }
                }
            }
            while let Some(read) = cursor.next(&memory).expect("the ring is well formed") {
                prop_assert_eq!(Some(read), producer.retire());
            }
            prop_assert_eq!(producer.retire(), None);
        }

        #[test]
        fn a_cursor_reads_any_memory_as_a_controller_does(
            trbs in prop::collection::vec(model::any_trb(0x1_0000, 0x1000), 256),
            start in 0..256_u64,
            ccs in any::<bool>(),
        ) {
            let memory = ring(&trbs);
            let at = 0x1_0000 + 16 * start;
            let mut cursor = Cursor::new(ptr(at), ccs);
            let (read, stop) = drain(&memory, &mut cursor, 600);
            let (expected, expected_stop) = model::consume(&memory, Iova::new(at), ccs, 600);
            prop_assert_eq!(read, expected);
            prop_assert_eq!(stop, expected_stop);
        }
    }
}
