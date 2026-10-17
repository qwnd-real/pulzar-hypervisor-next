//! The transfer ring of an endpoint the hypervisor runs on its own: xHCI
//! §4.9.2, §4.10.1 and Table 4-2.
//!
//! A mouse's interrupt IN endpoint that the layer takes over is given a ring
//! of the hypervisor's own, of TDs of one Normal TRB each into buffers of its
//! own, so that the device's reports arrive where the guest does not see
//! them. The ring is one segment, closed by a Link TRB that toggles the cycle
//! state, and its TDs are queued, completed and queued again in turn.
//!
//! # Invariants
//!
//! - No more TDs are in flight than the ring was made for, and no two TDs in
//!   flight share a buffer.
//! - TDs complete in the order they were queued, and a completion is taken only
//!   for the oldest TD in flight.

use heapless::{Deque, Vec};
use thiserror::Error;

use super::{RingMemory, TRB_BYTES};
use crate::{
    DmaError, Iova,
    layout::{
        CompletionCode, CompletionCodeRaw, InterrupterTarget, LinkTrb, NormalTrb, Ptr16,
        TransferEventTrb, TransferLength, Trb, TrbView,
    },
};

/// TDs a private ring holds in flight at most.
pub const PRIVATE_TDS: usize = 8;

/// The boundary no TRB's buffer crosses (xHCI §4.11.7.1).
const BOUNDARY: u64 = 64 * 1024;

/// What a Transfer Event for a private ring means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Delivery {
    /// The oldest TD completed with `bytes` bytes from the device, copied out
    /// as far as they fit.
    Received {
        /// How many bytes the device sent.
        bytes: u32,
    },
    /// The endpoint was stopped: a TD it was in resumes where it was when the
    /// endpoint's doorbell is rung again (xHCI Table 4-2).
    Stopped,
    /// The oldest TD ended with this code, which is not a success.
    Failed(CompletionCodeRaw),
}

/// Why a private ring could not do what it was asked to.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum PrivateError {
    /// Its memory could not be reached.
    #[error("a private ring could not be reached: {0}")]
    Memory(#[from] DmaError),
    /// The memory given for it cannot be used: the ring is not 16-byte
    /// aligned or has no room for every TD and its Link TRB, the TDs are
    /// none or more than [`PRIVATE_TDS`], or a TD's share of the buffers is
    /// smaller than its length or crosses a 64 KiB boundary.
    #[error("the memory at {at:#x} cannot hold that private ring")]
    Unusable {
        /// Where the memory refused begins.
        at: Iova,
    },
    /// An event names a TRB other than the oldest TD's in flight, or reports
    /// more bytes left over than the TD has: what the layer knows of the ring
    /// is lost.
    #[error("an event names {at:#x}, which is not the TD in flight")]
    Unexpected {
        /// The TRB the event names.
        at: Iova,
    },
}

/// A TD in flight.
#[derive(Clone, Copy, Debug)]
struct Td {
    /// Its TRB.
    at: Iova,
    /// Its buffer.
    buffer: Iova,
    /// Its length.
    length: TransferLength,
}

/// The ring of an endpoint the hypervisor runs on its own, and the buffers
/// its TDs read into.
///
/// `M` is the memory of the ring and of the buffers.
#[derive(Debug)]
pub struct PrivateRing<M> {
    /// The ring: its places, then a Link TRB back to the first.
    ring: M,
    /// The buffers, a share for each TD.
    buffers: M,
    /// Where the ring begins.
    first: Ptr16,
    /// The Link TRB closing the ring, but for its Cycle bit.
    link: LinkTrb,
    /// The TRBs before the Link TRB.
    places: u16,
    /// The place the next TD goes to.
    enqueue: u16,
    /// The Producer Cycle State.
    pcs: bool,
    /// How many TDs are kept in flight, each with a share of the buffers.
    tds: u16,
    /// The bytes of each share.
    share: u64,
    /// The share the next TD reads into.
    next: u16,
    /// The TDs in flight, oldest first.
    in_flight: Deque<Td, PRIVATE_TDS>,
    /// The length of the TDs queued from now on.
    length: TransferLength,
    /// The interrupter their events go to.
    interrupter: InterrupterTarget,
}

impl<M: RingMemory> PrivateRing<M> {
    /// A ring in `ring`, which is zeroed, for `tds` TDs in flight at once,
    /// each reading up to `length` bytes into its share of `buffers`, their
    /// events going to `interrupter`. The endpoint is to be pointed at
    /// [`Self::start`] with Dequeue Cycle State 1.
    ///
    /// # Errors
    ///
    /// [`PrivateError::Unusable`] if the memory cannot hold the ring or its
    /// buffers, or [`PrivateError::Memory`] if the ring could not be written.
    pub fn new(
        ring: M,
        buffers: M,
        tds: u16,
        length: TransferLength,
        interrupter: InterrupterTarget,
    ) -> Result<Self, PrivateError> {
        let unusable = |at| PrivateError::Unusable { at };
        let first = Ptr16::new(ring.iova()).ok_or(unusable(ring.iova()))?;
        let places = u16::try_from(ring.bytes() / TRB_BYTES)
            .ok()
            .and_then(|trbs| trbs.checked_sub(1))
            .ok_or(unusable(ring.iova()))?;
        let usable_count = (1..=PRIVATE_TDS).contains(&usize::from(tds)) && tds < places;
        if !usable_count {
            return Err(unusable(ring.iova()));
        }
        let share = buffers.bytes() / u64::from(tds);
        for index in 0..u64::from(tds) {
            let start = buffers.iova().as_u64() + index * share;
            if share == 0 || start / BOUNDARY != (start + share - 1) / BOUNDARY {
                return Err(unusable(buffers.iova()));
            }
        }
        let mut private = Self {
            ring,
            buffers,
            first,
            link: LinkTrb::typed()
                .with_ring_segment_pointer(first)
                .with_toggle_cycle(true),
            places,
            enqueue: 0,
            pcs: true,
            tds,
            share,
            next: 0,
            in_flight: Deque::new(),
            length,
            interrupter,
        };
        private.set_transfer(length, interrupter)?;
        private.write_link(false)?;
        Ok(private)
    }

    /// Where the endpoint's TR Dequeue Pointer is to point, with Dequeue Cycle
    /// State 1: the ring's first TRB, from its creation or [`Self::rewind`]
    /// on.
    #[must_use]
    pub const fn start(&self) -> Ptr16 {
        self.first
    }

    /// Whether `at` lies in this ring's private storage, including its Link
    /// TRB. This identifies the source of an event, not whether it is valid
    /// for the TD currently in flight.
    #[must_use]
    pub fn contains(&self, at: Iova) -> bool {
        at.as_u64()
            .checked_sub(self.ring.iova().as_u64())
            .is_some_and(|offset| offset < self.ring.bytes())
    }

    /// The length and interrupter of the TDs queued from now on.
    ///
    /// # Errors
    ///
    /// [`PrivateError::Unusable`] if `length` exceeds a TD's share of the
    /// buffers.
    pub fn set_transfer(
        &mut self,
        length: TransferLength,
        interrupter: InterrupterTarget,
    ) -> Result<(), PrivateError> {
        if u64::from(length.get()) > self.share {
            return Err(PrivateError::Unusable {
                at: self.buffers.iova(),
            });
        }
        self.length = length;
        self.interrupter = interrupter;
        Ok(())
    }

    /// How many TDs are in flight.
    #[must_use]
    pub fn in_flight(&self) -> usize {
        self.in_flight.len()
    }

    /// Queues TDs until as many are in flight as the ring was made for, and
    /// returns how many it queued: if any, the endpoint's doorbell is to be
    /// rung. The controller sees all of them or none.
    ///
    /// # Errors
    ///
    /// [`PrivateError::Memory`] if the ring could not be written.
    pub fn fill(&mut self) -> Result<usize, PrivateError> {
        let mut batch: Vec<(Iova, Trb), { 2 * PRIVATE_TDS }> = Vec::new();
        let mut queued = 0;
        while self.in_flight.len() < usize::from(self.tds) {
            let at = self.address(self.enqueue);
            let buffer =
                Iova::new(self.buffers.iova().as_u64() + u64::from(self.next) * self.share);
            let trb = NormalTrb::typed()
                .with_data_buffer_pointer(buffer.as_u64())
                .with_trb_transfer_length(self.length)
                .with_interrupter_target(self.interrupter)
                .with_interrupt_on_short_packet(true)
                .with_interrupt_on_completion(true)
                .with_cycle_bit(self.pcs)
                .into_trb();
            let td = Td {
                at,
                buffer,
                length: self.length,
            };
            if batch.push((at, trb)).is_err() || self.in_flight.push_back(td).is_err() {
                break;
            }
            queued += 1;
            self.next = (self.next + 1) % self.tds;
            self.enqueue += 1;
            if self.enqueue == self.places {
                let link = (
                    self.address(self.places),
                    self.link.with_cycle_bit(self.pcs).into_trb(),
                );
                if batch.push(link).is_err() {
                    break;
                }
                self.pcs = !self.pcs;
                self.enqueue = 0;
            }
        }
        self.ring.publish_batch(&batch)?;
        Ok(queued)
    }

    /// What `event`, a Transfer Event for the endpoint, means. A report a TD
    /// completed with is copied into `into`, as far as it fits, before the
    /// TD's buffer can be used again.
    ///
    /// # Errors
    ///
    /// [`PrivateError::Unexpected`] if the event names a TRB other than the
    /// oldest TD's in flight, carries Event Data, or reports more bytes left
    /// over than the TD has; [`PrivateError::Memory`] if the report could not
    /// be read.
    pub fn complete(
        &mut self,
        event: TransferEventTrb,
        into: &mut [u8],
    ) -> Result<Delivery, PrivateError> {
        let code = event.completion_code();
        let stopped = matches!(
            code.known(),
            Some(
                CompletionCode::Stopped
                    | CompletionCode::StoppedLengthInvalid
                    | CompletionCode::StoppedShortPacket
            )
        );
        if stopped {
            return Ok(Delivery::Stopped);
        }
        let at = Iova::new(event.trb_pointer());
        let unexpected = PrivateError::Unexpected { at };
        let td = *self.in_flight.front().ok_or(unexpected)?;
        if td.at != at || event.event_data() {
            return Err(unexpected);
        }
        let delivery = match code.known() {
            Some(CompletionCode::Success | CompletionCode::ShortPacket) => {
                let residual = event.trb_transfer_length().get();
                let bytes = td.length.get().checked_sub(residual).ok_or(unexpected)?;
                let copied = into.len().min(bytes as usize);
                self.buffers.read(td.buffer, &mut into[..copied])?;
                Delivery::Received { bytes }
            }
            _ => Delivery::Failed(code),
        };
        self.in_flight.pop_front();
        Ok(delivery)
    }

    /// Empties the ring, abandoning every TD in flight, so that the endpoint
    /// can be pointed at [`Self::start`] again with Dequeue Cycle State 1: to
    /// recover it from a halt.
    ///
    /// # Errors
    ///
    /// [`PrivateError::Memory`] if the ring could not be written.
    pub fn rewind(&mut self) -> Result<(), PrivateError> {
        for place in 0..self.places {
            self.ring.publish_trb(self.address(place), Trb::new())?;
        }
        self.write_link(false)?;
        self.enqueue = 0;
        self.pcs = true;
        self.next = 0;
        self.in_flight.clear();
        Ok(())
    }

    /// The ring's memory and the buffers', to be retired once the controller
    /// no longer reaches them.
    pub fn into_memory(self) -> (M, M) {
        (self.ring, self.buffers)
    }

    /// Writes the Link TRB closing the ring with Cycle bit `cycle`.
    fn write_link(&self, cycle: bool) -> Result<(), PrivateError> {
        let link = self.link.with_cycle_bit(cycle).into_trb();
        Ok(self.ring.publish_trb(self.address(self.places), link)?)
    }

    /// The address of place `index`; the Link TRB's for the number of places.
    fn address(&self, index: u16) -> Iova {
        Iova::new(self.first.iova().as_u64() + TRB_BYTES * u64::from(index))
    }
}

#[cfg(test)]
mod tests {
    //! The private ring against a reference controller serving the endpoint
    //! and a device sending reports of any size.

    use alloc::{collections::VecDeque, vec, vec::Vec};

    use proptest::prelude::*;

    use super::{Delivery, PRIVATE_TDS, PrivateError, PrivateRing};
    use crate::{
        DmaSpace, Iova,
        iova::TestMemory,
        layout::{
            CompletionCode, InterrupterTarget, NormalTrb, ResidualLength, TransferEventTrb,
            TransferLength, TrbView,
        },
        ring::model::{InterruptEndpoint, TestRun},
    };

    /// Where the ring is.
    const RING: u64 = 0x10_0000;

    /// Where the buffers are.
    const BUFFERS: u64 = 0x20_0000;

    /// The length `bytes`.
    fn length(bytes: u32) -> TransferLength {
        TransferLength::new(bytes).expect("a TD length")
    }

    /// Interrupter `index`.
    fn interrupter(index: u16) -> InterrupterTarget {
        InterrupterTarget::new(index).expect("an interrupter")
    }

    /// A ring of `trbs` TRBs for `tds` TDs of `bytes` bytes, the buffers a
    /// page.
    fn ring(memory: &TestMemory, trbs: u64, tds: u16, bytes: u32) -> PrivateRing<TestRun<'_>> {
        let ring = TestRun::new(memory, Iova::new(RING), 16 * trbs);
        let buffers = TestRun::new(memory, Iova::new(BUFFERS), 0x1000);
        PrivateRing::new(ring, buffers, tds, length(bytes), interrupter(1)).expect("a ring")
    }

    /// What the device and the layer do.
    #[derive(Clone, Debug)]
    enum Action {
        /// The layer queues TDs.
        Fill,
        /// The device sends a report of this many bytes.
        Report(u8),
        /// The layer stops the endpoint and starts it again.
        Stop,
        /// The device stalls, and the layer recovers the endpoint.
        Stall,
        /// The layer changes the length of the TDs it queues.
        Length(u8),
        /// This many of the controller's events reach the layer.
        Deliver(u8),
    }

    /// Any action.
    fn action() -> impl Strategy<Value = Action> {
        prop_oneof![
            3 => Just(Action::Fill),
            6 => (0..=72_u8).prop_map(Action::Report),
            1 => Just(Action::Stop),
            1 => Just(Action::Stall),
            1 => (1..=64_u8).prop_map(Action::Length),
            4 => (1..=4_u8).prop_map(Action::Deliver),
        ]
    }

    /// Recovers the endpoint from a halt as the layer does: the ring
    /// emptied, the endpoint reset and pointed at its start, TDs queued.
    fn recover(ring: &mut PrivateRing<TestRun<'_>>, endpoint: &mut InterruptEndpoint) {
        ring.rewind().expect("a rewind");
        endpoint.reset(ring.start().iova(), true);
        ring.fill().expect("a fill");
    }

    proptest! {
        #[test]
        fn every_report_a_td_takes_arrives_once_and_whole(
            (tds, trbs) in (1..=u16::try_from(PRIVATE_TDS).expect("a few TDs"))
                .prop_flat_map(|tds| (Just(tds), u64::from(tds) + 2..=24)),
            first_length in 1..=64_u32,
            actions in prop::collection::vec(action(), 1..200),
        ) {
            let memory = TestMemory::new();
            let mut ring = ring(&memory, trbs, tds, first_length);
            let mut endpoint = InterruptEndpoint::new(ring.start().iova(), true);
            // Events posted and not yet handed to the ring, with the report
            // each carries.
            let mut posted: VecDeque<(TransferEventTrb, Vec<u8>)> = VecDeque::new();
            let mut sent = 0_u8;
            for action in actions {
                match action {
                    Action::Fill => {
                        ring.fill().expect("a fill");
                    }
                    Action::Report(bytes) => {
                        sent = sent.wrapping_add(1);
                        let report = vec![sent; usize::from(bytes)];
                        if let Some(event) = endpoint.send(&memory, &report) {
                            posted.push_back((event, report));
                        }
                    }
                    Action::Stop => {
                        if let Some(event) = endpoint.stop() {
                            posted.push_back((event, Vec::new()));
                        }
                    }
                    Action::Stall => {
                        if let Some(event) = endpoint.stall(&memory) {
                            posted.push_back((event, Vec::new()));
                        }
                    }
                    Action::Length(bytes) => {
                        ring.set_transfer(length(bytes.into()), interrupter(2)).expect("a length");
                    }
                    Action::Deliver(count) => {
                        for _ in 0..count {
                            let Some((event, report)) = posted.pop_front() else {
                                break;
                            };
                            let before = ring.in_flight();
                            let mut into = [0; 128];
                            match ring.complete(event, &mut into).expect("an event for the TD") {
                                Delivery::Received { bytes } => {
                                    prop_assert_eq!(bytes as usize, report.len());
                                    prop_assert_eq!(&into[..report.len()], &report[..]);
                                }
                                Delivery::Failed(code) => {
                                    let halting = [
                                        CompletionCode::BabbleDetectedError,
                                        CompletionCode::StallError,
                                    ];
                                    prop_assert!(code.known().is_some_and(|code| halting.contains(&code)));
                                    prop_assert!(posted.is_empty(), "a halted endpoint posts nothing");
                                    recover(&mut ring, &mut endpoint);
                                }
                                Delivery::Stopped => prop_assert_eq!(ring.in_flight(), before),
                            }
                        }
                    }
                }
                prop_assert!(ring.in_flight() <= usize::from(tds));
            }
        }
    }

    #[test]
    fn a_fill_queues_tds_of_one_normal_trb_each_into_their_own_buffers() {
        let memory = TestMemory::new();
        let mut ring = ring(&memory, 8, 4, 16);
        assert_eq!(ring.fill(), Ok(4));
        assert_eq!(ring.fill(), Ok(0));
        let mut buffers = Vec::new();
        for index in 0..4 {
            let trb = memory
                .read_trb(Iova::new(RING + 16 * index))
                .expect("ring memory")
                .view::<NormalTrb>()
                .expect("a Normal TRB");
            assert!(trb.cycle_bit() && trb.interrupt_on_completion());
            assert!(trb.interrupt_on_short_packet() && !trb.chain_bit());
            assert_eq!(trb.trb_transfer_length(), length(16));
            assert_eq!(trb.interrupter_target(), interrupter(1));
            buffers.push(trb.data_buffer_pointer());
        }
        assert_eq!(
            buffers,
            [BUFFERS, BUFFERS + 0x400, BUFFERS + 0x800, BUFFERS + 0xC00]
        );
        // The next is not handed over yet.
        let next = memory.read_trb(Iova::new(RING + 64)).expect("ring memory");
        assert!(!next.cycle_bit());
    }

    #[test]
    fn the_ring_wraps_through_a_link_that_toggles_the_cycle() {
        let memory = TestMemory::new();
        let mut ring = ring(&memory, 4, 2, 8);
        let mut endpoint = InterruptEndpoint::new(ring.start().iova(), true);
        let mut into = [0; 8];
        for round in 0..10_u8 {
            ring.fill().expect("a fill");
            let event = endpoint.send(&memory, &[round; 5]).expect("a TD");
            assert_eq!(
                ring.complete(event, &mut into),
                Ok(Delivery::Received { bytes: 5 })
            );
            assert_eq!(into[..5], [round; 5]);
        }
    }

    #[test]
    fn a_completion_for_any_but_the_oldest_td_is_lost_state() {
        let memory = TestMemory::new();
        let mut ring = ring(&memory, 8, 2, 8);
        ring.fill().expect("a fill");
        let mut into = [0; 8];
        let second = TransferEventTrb::typed()
            .with_trb_pointer(RING + 16)
            .with_completion_code(CompletionCode::Success.into());
        assert_eq!(
            ring.complete(second, &mut into),
            Err(PrivateError::Unexpected {
                at: Iova::new(RING + 16)
            })
        );
        let overlong = TransferEventTrb::typed()
            .with_trb_pointer(RING)
            .with_completion_code(CompletionCode::ShortPacket.into())
            .with_trb_transfer_length(ResidualLength::new(9).expect("fits"));
        assert_eq!(
            ring.complete(overlong, &mut into),
            Err(PrivateError::Unexpected {
                at: Iova::new(RING)
            })
        );
        assert_eq!(ring.in_flight(), 2);
    }

    #[test]
    fn memory_that_cannot_hold_the_ring_or_its_buffers_is_refused() {
        let memory = TestMemory::new();
        let run = |at, bytes| TestRun::new(&memory, Iova::new(at), bytes);
        let unusable = |at| Err(PrivateError::Unusable { at: Iova::new(at) });
        let made = |ring, buffers, tds, bytes| {
            PrivateRing::new(ring, buffers, tds, length(bytes), interrupter(0)).map(|_| ())
        };
        // Four TDs need five places and a Link TRB.
        assert_eq!(
            made(run(0x1_0000, 16 * 5), run(0x2_0000, 0x1000), 4, 8),
            unusable(0x1_0000)
        );
        assert_eq!(
            made(run(0x3_0008, 16 * 8), run(0x4_0000, 0x1000), 2, 8),
            unusable(0x3_0008)
        );
        assert_eq!(
            made(run(0x5_0000, 16 * 8), run(0x6_0000, 0x1000), 0, 8),
            unusable(0x5_0000)
        );
        // A share of 32 bytes is too small for a TD of 64.
        assert_eq!(
            made(run(0x7_0000, 16 * 8), run(0x8_0000, 64), 2, 64),
            unusable(0x8_0000)
        );
        // A share across a 64 KiB boundary.
        assert_eq!(
            made(run(0x9_0000, 16 * 8), run(0xF_FF00, 0x200), 1, 8),
            unusable(0xF_FF00)
        );
        let mut ring = ring(&memory, 8, 2, 8);
        assert!(ring.set_transfer(length(0x800), interrupter(0)).is_ok());
        assert_eq!(
            ring.set_transfer(length(0x801), interrupter(0)),
            Err(PrivateError::Unusable {
                at: Iova::new(BUFFERS)
            })
        );
    }

    #[test]
    fn a_rewound_ring_starts_over_empty() {
        let memory = TestMemory::new();
        let mut ring = ring(&memory, 4, 2, 8);
        let mut endpoint = InterruptEndpoint::new(ring.start().iova(), true);
        ring.fill().expect("a fill");
        let mut into = [0; 8];
        let event = endpoint.send(&memory, &[1; 4]).expect("a TD");
        assert_eq!(
            ring.complete(event, &mut into),
            Ok(Delivery::Received { bytes: 4 })
        );
        ring.fill().expect("a fill");
        ring.rewind().expect("a rewind");
        assert_eq!(ring.in_flight(), 0);
        let mut fresh = InterruptEndpoint::new(ring.start().iova(), true);
        assert_eq!(fresh.send(&memory, &[2; 4]), None);
        assert_eq!(ring.fill(), Ok(2));
        let event = fresh.send(&memory, &[3; 4]).expect("a TD");
        assert_eq!(event.trb_pointer(), RING);
        assert_eq!(
            ring.complete(event, &mut into),
            Ok(Delivery::Received { bytes: 4 })
        );
    }
}
