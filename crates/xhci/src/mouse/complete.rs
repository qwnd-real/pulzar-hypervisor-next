//! A guest's TD on an endpoint the layer emulates, read from its ring, and
//! completed with a report as the controller would complete it (xHCI
//! §4.10.1.1, §4.11.5.2).
//!
//! The report's bytes fill the TD's Normal TRBs in order. A report shorter
//! than the TD ends in a Short Packet, and the TD's TRBs report what the
//! specification has them report for one: the TRB the Short Packet happened
//! in if it asks to, the Event Data TRBs after it as Parse All Event Data
//! says, every Link TRB that asks to. A report longer than the TD is babble.
//! Every event points at the guest's own TRBs and goes to the interrupter
//! its TRB names.
//!
//! # Invariants
//!
//! - Reading a TD takes at most [`TD_TRBS`] TRBs and [`Cursor::MAX_HOPS`] Link
//!   TRBs in a row, however the ring is built.
//! - A TD generates at most one event per TRB, and none for a TRB that is not
//!   reached.

use core::ops::Range;

use heapless::Vec;
use thiserror::Error;

use crate::{
    DmaError, DmaSpace, Iova,
    layout::{
        CompletionCode, EndpointId, EventDataTrb, InterrupterTarget, LinkTrb, NoOpTrb, NormalTrb,
        Ptr16, ResidualLength, TransferEventTrb, Trb, TrbType, TrbView,
    },
    ring::Cursor,
};

/// TRBs a TD the layer completes holds at most, Link TRBs included.
pub const TD_TRBS: usize = 16;

/// Bytes in a TRB.
const TRB_BYTES: u64 = 16;

/// Why a TD could not be read.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum TdError {
    /// The ring could not be reached.
    #[error(transparent)]
    Dma(#[from] DmaError),
    /// More Link TRBs in a row than any ring has.
    #[error("the ring loops through Link TRBs at {at:#x}")]
    LinkLoop {
        /// The Link TRB the read stopped at.
        at: Iova,
    },
    /// A TD the layer cannot complete as the controller would: a TRB that
    /// does not belong on an interrupt IN ring, or more TRBs than
    /// [`TD_TRBS`]. The controller reports TRB Error at that TRB, which
    /// moves the endpoint to the Error state (xHCI §4.10.2.3).
    #[error("the TRB at {:#x} cannot be part of a TD here", at.at)]
    Invalid {
        /// The TRB, and where it is.
        at: TdTrb,
        /// Where the ring stopped: at that TRB.
        stopped: Cursor,
    },
}

/// One TRB of a TD, and where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TdTrb {
    /// Where the TRB is in the guest's ring.
    pub at: Iova,
    /// The TRB.
    pub trb: Trb,
}

/// A TD the guest handed over: its TRBs in ring order, the Link TRBs it was
/// reached through and spans included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Td {
    /// The TRBs.
    trbs: Vec<TdTrb, TD_TRBS>,
    /// Where the ring goes on after the TD.
    next: Cursor,
}

impl Td {
    /// Reads the TD that begins at `cursor` in the guest's ring, if the
    /// guest has handed all of it over: the controller waits for the rest
    /// of a TD whose last TRB it does not own yet.
    ///
    /// # Errors
    ///
    /// [`TdError::Dma`] if a TRB could not be read, [`TdError::LinkLoop`] if
    /// more Link TRBs follow each other than [`Cursor::MAX_HOPS`], or
    /// [`TdError::Invalid`] for a TD the layer cannot complete.
    pub fn read(guest: &impl DmaSpace, cursor: Cursor) -> Result<Option<Self>, TdError> {
        let mut trbs: Vec<TdTrb, TD_TRBS> = Vec::new();
        let (mut at, mut ccs) = (cursor.at(), cursor.ccs());
        let mut hops = 0;
        loop {
            let trb = guest.read_trb(at)?;
            if trb.cycle_bit() != ccs {
                return Ok(None);
            }
            let entry = TdTrb { at, trb };
            if !allowed(trb) || trbs.push(entry).is_err() {
                return Err(TdError::Invalid {
                    at: entry,
                    stopped: Cursor::new(Ptr16::containing(at), ccs),
                });
            }
            if let Some(link) = trb.view::<LinkTrb>() {
                if hops == Cursor::MAX_HOPS {
                    return Err(TdError::LinkLoop { at });
                }
                hops += 1;
                at = link.ring_segment_pointer().iova();
                ccs ^= link.toggle_cycle();
                continue;
            }
            hops = 0;
            at = at.checked_add(TRB_BYTES).ok_or(DmaError::Range {
                iova: at,
                bytes: TRB_BYTES,
            })?;
            if !chains(trb) {
                let next = Cursor::new(Ptr16::containing(at), ccs);
                return Ok(Some(Self { trbs, next }));
            }
        }
    }

    /// The TRBs, in ring order.
    #[must_use]
    pub fn trbs(&self) -> &[TdTrb] {
        &self.trbs
    }

    /// Where the ring goes on after the TD.
    #[must_use]
    pub const fn next(&self) -> Cursor {
        self.next
    }

    /// The bytes the TD can receive: the sum of its Normal TRBs' lengths.
    #[must_use]
    pub fn length(&self) -> u32 {
        self.normals().map(|(_, normal)| length_of(normal)).sum()
    }

    /// The first Normal TRB, where an error that ends the TD is reported, or
    /// the first TRB that is not a Link TRB if it has none; and the
    /// interrupter its events go to.
    #[must_use]
    pub fn first(&self) -> Option<(TdTrb, InterrupterTarget)> {
        self.normals()
            .next()
            .map(|(entry, normal)| (entry, normal.interrupter_target()))
            .or_else(|| {
                self.trbs
                    .iter()
                    .find(|entry| !is_link(entry.trb))
                    .map(|entry| (*entry, interrupter_of(entry.trb)))
            })
    }

    /// The Normal TRBs, in order.
    fn normals(&self) -> impl Iterator<Item = (TdTrb, NormalTrb)> + '_ {
        self.trbs
            .iter()
            .filter_map(|entry| entry.trb.view::<NormalTrb>().map(|normal| (*entry, normal)))
    }
}

/// A Transfer Event the TD generates, and the interrupter it goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    /// The interrupter the TRB that generated it names.
    pub interrupter: InterrupterTarget,
    /// The event.
    pub event: TransferEventTrb,
}

/// A TD completed: where the report's bytes go, and the events the
/// controller would generate.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Completion {
    /// Each buffer the report fills, and the bytes of the report it gets.
    pub writes: Vec<(Iova, Range<usize>), TD_TRBS>,
    /// The events, in the order they are generated.
    pub events: Vec<Event, TD_TRBS>,
    /// Whether the report was longer than the TD: the endpoint halts on
    /// Babble Detected Error (xHCI §4.10.2.4).
    pub babble: bool,
}

/// Where the endpoint is that a TD belongs to: what its events name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    /// The slot.
    pub slot: u8,
    /// The endpoint's Device Context Index.
    pub dci: EndpointId,
}

impl Source {
    /// A Transfer Event of this endpoint pointing at `pointer`, with `code`
    /// and `length`.
    fn event(
        self,
        pointer: u64,
        length: u32,
        code: CompletionCode,
        data: bool,
    ) -> TransferEventTrb {
        TransferEventTrb::typed()
            .with_trb_pointer(pointer)
            .with_trb_transfer_length(ResidualLength::from_bits(length))
            .with_completion_code(code.into())
            .with_event_data(data)
            .with_endpoint_id(self.dci)
            .with_slot_id(self.slot)
    }
}

/// Completes `td` with `report`, the bytes the device sent, its packets
/// being `max_packet` bytes at most; `parse_all` is the controller's Parse
/// All Event Data capability (PAE).
///
/// A report that ends short of the TD ends in a Short Packet: of the bytes
/// left over in the last packet, or a zero-length packet if the report is
/// a multiple of the packet size (HID 1.11 §8.4). The TRB the Short Packet
/// is reported at is the one the last byte went to, or for a zero-length
/// packet the one the next byte would have.
#[must_use]
pub fn complete(
    td: &Td,
    report: &[u8],
    max_packet: u16,
    parse_all: bool,
    source: Source,
) -> Completion {
    let mut completion = Completion::default();
    let received = u32::try_from(report.len()).unwrap_or(u32::MAX);
    let length = td.length();
    let babble = received > length;
    let sent = received.min(length);
    let short = received < length;
    let short_at = short.then(|| short_trb(td, sent, max_packet)).flatten();
    let last_normal = td.normals().last().map(|(entry, _)| entry.at);

    // Bytes of the report each Normal TRB gets, in order.
    let mut offset = 0_u32;
    let mut accumulated = 0_u32;
    let mut after_short = false;
    let mut residual = 0;
    let mut event_data_seen = false;
    for entry in &td.trbs {
        let ioc = interrupts_on_completion(entry.trb);
        let target = interrupter_of(entry.trb);
        let mut emit = |event: TransferEventTrb| {
            let _ = completion.events.push(Event {
                interrupter: target,
                event,
            });
        };
        let pointer = entry.at.as_u64();
        match entry.trb.trb_type().known() {
            Some(TrbType::Normal) => {
                let normal = NormalTrb::from_trb(entry.trb);
                let size = length_of(normal);
                let take = size.min(sent - offset.min(sent));
                if take > 0 {
                    let start = offset as usize;
                    let _ = completion.writes.push((
                        Iova::new(normal.data_buffer_pointer()),
                        start..start + take as usize,
                    ));
                }
                offset += take;
                accumulated = accumulated.wrapping_add(take);
                if babble && Some(entry.at) == last_normal {
                    emit(source.event(pointer, 0, CompletionCode::BabbleDetectedError, false));
                    completion.babble = true;
                    return completion;
                }
                if after_short {
                    if ioc {
                        emit(source.event(pointer, residual, CompletionCode::ShortPacket, false));
                    }
                } else if Some(entry.at) == short_at {
                    after_short = true;
                    residual = size - take;
                    if ioc || normal.interrupt_on_short_packet() {
                        emit(source.event(pointer, residual, CompletionCode::ShortPacket, false));
                    }
                } else if ioc {
                    emit(source.event(pointer, 0, CompletionCode::Success, false));
                }
            }
            Some(TrbType::EventData) => {
                let data = EventDataTrb::from_trb(entry.trb).event_data();
                if after_short {
                    if ioc && (!event_data_seen || parse_all) {
                        emit(source.event(data, accumulated, CompletionCode::ShortPacket, true));
                    }
                    event_data_seen = true;
                } else if ioc {
                    emit(source.event(data, accumulated, CompletionCode::Success, true));
                }
                accumulated = 0;
            }
            // Link and No Op TRBs move no data, and are parsed after a Short
            // Packet too.
            _ if ioc => emit(source.event(pointer, 0, CompletionCode::Success, false)),
            _ => {}
        }
    }
    completion
}

/// The event that ends `td` with the error `code`, the device having moved
/// none of its data: at its first Normal TRB, with all of that TRB's bytes
/// left over (xHCI §4.10.2.1). `None` for a TD that moves no data, which no
/// transaction serves.
#[must_use]
pub fn fail(td: &Td, code: CompletionCode, source: Source) -> Option<Event> {
    let (entry, normal) = td.normals().next()?;
    Some(Event {
        interrupter: normal.interrupter_target(),
        event: source.event(entry.at.as_u64(), length_of(normal), code, false),
    })
}

/// The event of a TRB Error at `at`: the TRB cannot be executed (xHCI
/// §4.10.2.3).
#[must_use]
pub fn trb_error(at: TdTrb, source: Source) -> Event {
    Event {
        interrupter: interrupter_of(at.trb),
        event: source.event(at.at.as_u64(), 0, CompletionCode::TrbError, false),
    }
}

/// The Normal TRB of `td` a Short Packet after `sent` bytes is reported at:
/// the one byte `sent - 1` went to if the last packet carried data, else the
/// one byte `sent` would have gone to.
fn short_trb(td: &Td, sent: u32, max_packet: u16) -> Option<Iova> {
    let packet = u32::from(max_packet.max(1));
    let zero_length = sent.is_multiple_of(packet);
    let mut start = 0_u32;
    td.normals().find_map(|(entry, normal)| {
        let end = start + length_of(normal);
        let holds = if zero_length {
            (start..end).contains(&sent)
        } else {
            (start..end).contains(&(sent - 1))
        };
        start = end;
        holds.then_some(entry.at)
    })
}

/// Whether `trb` may be part of a TD on an interrupt IN ring the layer
/// completes: a Normal TRB with a buffer, an Event Data, No Op or Link TRB.
fn allowed(trb: Trb) -> bool {
    match trb.trb_type().known() {
        Some(TrbType::Normal) => !NormalTrb::from_trb(trb).immediate_data(),
        Some(TrbType::EventData | TrbType::NoOp | TrbType::Link) => true,
        _ => false,
    }
}

/// Whether `trb` is a Link TRB.
fn is_link(trb: Trb) -> bool {
    trb.trb_type().known() == Some(TrbType::Link)
}

/// Whether `trb`, a TRB [`allowed`] in a TD, chains to the next.
fn chains(trb: Trb) -> bool {
    match trb.trb_type().known() {
        Some(TrbType::Normal) => NormalTrb::from_trb(trb).chain_bit(),
        Some(TrbType::EventData) => EventDataTrb::from_trb(trb).chain_bit(),
        Some(TrbType::NoOp) => NoOpTrb::from_trb(trb).chain_bit(),
        _ => false,
    }
}

/// Whether `trb`, a TRB [`allowed`] in a TD, has Interrupt On Completion.
fn interrupts_on_completion(trb: Trb) -> bool {
    match trb.trb_type().known() {
        Some(TrbType::Normal) => NormalTrb::from_trb(trb).interrupt_on_completion(),
        Some(TrbType::EventData) => EventDataTrb::from_trb(trb).interrupt_on_completion(),
        Some(TrbType::NoOp) => NoOpTrb::from_trb(trb).interrupt_on_completion(),
        Some(TrbType::Link) => LinkTrb::from_trb(trb).interrupt_on_completion(),
        _ => false,
    }
}

/// The interrupter the events of `trb` go to.
fn interrupter_of(trb: Trb) -> InterrupterTarget {
    match trb.trb_type().known() {
        Some(TrbType::Normal) => NormalTrb::from_trb(trb).interrupter_target(),
        Some(TrbType::EventData) => EventDataTrb::from_trb(trb).interrupter_target(),
        Some(TrbType::NoOp) => NoOpTrb::from_trb(trb).interrupter_target(),
        Some(TrbType::Link) => LinkTrb::from_trb(trb).interrupter_target(),
        _ => InterrupterTarget::default(),
    }
}

/// The TRB Transfer Length of a Normal TRB.
fn length_of(normal: NormalTrb) -> u32 {
    normal.trb_transfer_length().get()
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::{Completion, Event, Source, TD_TRBS, Td, TdError, complete, fail};
    use crate::{
        DmaSpace, Iova,
        iova::TestMemory,
        layout::{
            CompletionCode, EndpointId, EventDataTrb, InterrupterTarget, LinkTrb, NoOpTrb,
            NormalTrb, Ptr16, SetupStageTrb, TransferLength, Trb, TrbView,
        },
        ring::Cursor,
    };

    const RING: u64 = 0x1_0000;
    const BUFFERS: u64 = 0x2_0000;

    fn source() -> Source {
        Source {
            slot: 2,
            dci: EndpointId::new(3).unwrap(),
        }
    }

    fn memory() -> TestMemory {
        let memory = TestMemory::new();
        memory.ram(Iova::new(RING), 0x1000);
        memory.ram(Iova::new(BUFFERS), 0x1000);
        memory
    }

    /// A Normal TRB of `length` bytes into the `index`th buffer.
    fn normal(index: u64, length: u32) -> NormalTrb {
        NormalTrb::typed()
            .with_data_buffer_pointer(BUFFERS + 0x100 * index)
            .with_trb_transfer_length(TransferLength::new(length).unwrap())
            .with_interrupter_target(InterrupterTarget::new(1).unwrap())
    }

    fn event_data(value: u64) -> EventDataTrb {
        EventDataTrb::typed()
            .with_event_data(value)
            .with_interrupt_on_completion(true)
    }

    /// Writes `trbs` from the ring's start, handed over.
    fn ring(memory: &TestMemory, trbs: &[Trb]) {
        for (index, trb) in (0..).zip(trbs) {
            memory
                .publish_trb(Iova::new(at(index)), trb.with_cycle_bit(true))
                .unwrap();
        }
    }

    fn cursor() -> Cursor {
        Cursor::new(Ptr16::new(Iova::new(RING)).unwrap(), true)
    }

    fn read(memory: &TestMemory) -> Td {
        Td::read(memory, cursor()).unwrap().expect("a TD")
    }

    /// What each event says: code, pointer, length, Event Data.
    fn said(completion: &Completion) -> Vec<(CompletionCode, u64, u32, bool)> {
        completion
            .events
            .iter()
            .map(|Event { event, .. }| {
                (
                    event.completion_code().known().unwrap(),
                    event.trb_pointer(),
                    event.trb_transfer_length().get(),
                    event.event_data(),
                )
            })
            .collect()
    }

    /// Where the `index`th TRB of the ring is.
    fn at(index: u64) -> u64 {
        RING + 16 * index
    }

    #[test]
    fn a_report_shorter_than_its_one_trb_td_is_a_short_packet() {
        let memory = memory();
        let trb = normal(0, 8)
            .with_interrupt_on_completion(true)
            .with_interrupt_on_short_packet(true);
        ring(&memory, &[trb.into_trb()]);
        let td = read(&memory);
        assert_eq!(td.length(), 8);
        let done = complete(&td, &[1, 2, 3, 4, 5, 6, 7], 8, false, source());
        assert_eq!(
            said(&done),
            [(CompletionCode::ShortPacket, at(0), 1, false)]
        );
        assert_eq!(done.writes.as_slice(), [(Iova::new(BUFFERS), 0..7)]);
        assert_eq!(done.events[0].interrupter.get(), 1);
        assert_eq!(done.events[0].event.slot_id(), 2);
        assert_eq!(done.events[0].event.endpoint_id().get(), 3);
        assert!(!done.babble);
        // Filled exactly: Success with nothing left over.
        let done = complete(&td, &[0; 8], 8, false, source());
        assert_eq!(said(&done), [(CompletionCode::Success, at(0), 0, false)]);
    }

    #[test]
    fn a_report_of_whole_packets_short_of_its_td_ends_in_a_zero_length_packet() {
        let memory = memory();
        let first = normal(0, 8)
            .with_chain_bit(true)
            .with_interrupt_on_short_packet(true);
        let second = normal(1, 8).with_interrupt_on_completion(true);
        ring(&memory, &[first.into_trb(), second.into_trb()]);
        let td = read(&memory);
        // Eight bytes fill the first TRB; the zero-length packet ends the
        // transfer in the second, which received nothing.
        let done = complete(&td, &[0; 8], 8, false, source());
        assert_eq!(
            said(&done),
            [(CompletionCode::ShortPacket, at(1), 8, false)]
        );
        // A Short Packet in the first TRB, which has only ISP: two events,
        // the second at the TRB with IOC, of the same length.
        let done = complete(&td, &[0; 3], 8, false, source());
        assert_eq!(
            said(&done),
            [
                (CompletionCode::ShortPacket, at(0), 5, false),
                (CompletionCode::ShortPacket, at(1), 5, false),
            ]
        );
        assert_eq!(done.writes.as_slice(), [(Iova::new(BUFFERS), 0..3)]);
    }

    #[test]
    fn bytes_fill_the_trbs_in_order() {
        let memory = memory();
        let first = normal(0, 4).with_chain_bit(true);
        let second = normal(1, 4).with_interrupt_on_completion(true);
        ring(&memory, &[first.into_trb(), second.into_trb()]);
        let td = read(&memory);
        let done = complete(&td, &[9; 6], 8, false, source());
        assert_eq!(
            done.writes.as_slice(),
            [
                (Iova::new(BUFFERS), 0..4),
                (Iova::new(BUFFERS + 0x100), 4..6)
            ]
        );
        assert_eq!(
            said(&done),
            [(CompletionCode::ShortPacket, at(1), 2, false)]
        );
    }

    #[test]
    fn event_data_reports_the_bytes_moved_and_after_a_short_packet_only_the_first() {
        let memory = memory();
        let trbs = [
            normal(0, 4).with_chain_bit(true).into_trb(),
            event_data(0xAA).with_chain_bit(true).into_trb(),
            normal(1, 4).with_chain_bit(true).into_trb(),
            event_data(0xBB).into_trb(),
        ];
        ring(&memory, &trbs);
        let td = read(&memory);
        let done = complete(&td, &[0; 8], 8, false, source());
        assert_eq!(
            said(&done),
            [
                (CompletionCode::Success, 0xAA, 4, true),
                (CompletionCode::Success, 0xBB, 4, true),
            ]
        );
        // Two bytes: the Short Packet in the first TRB raises no event of its
        // own; the first Event Data after it reports the bytes, the second
        // only if every Event Data TRB is parsed.
        let done = complete(&td, &[0; 2], 8, false, source());
        assert_eq!(said(&done), [(CompletionCode::ShortPacket, 0xAA, 2, true)]);
        let done = complete(&td, &[0; 2], 8, true, source());
        assert_eq!(
            said(&done),
            [
                (CompletionCode::ShortPacket, 0xAA, 2, true),
                (CompletionCode::ShortPacket, 0xBB, 0, true),
            ]
        );
        // Five bytes: the first Event Data is before the Short Packet.
        let done = complete(&td, &[0; 5], 8, false, source());
        assert_eq!(
            said(&done),
            [
                (CompletionCode::Success, 0xAA, 4, true),
                (CompletionCode::ShortPacket, 0xBB, 1, true),
            ]
        );
    }

    #[test]
    fn a_report_longer_than_its_td_is_babble() {
        let memory = memory();
        let trb = normal(0, 4).with_interrupt_on_completion(true);
        ring(&memory, &[trb.into_trb()]);
        let td = read(&memory);
        let done = complete(&td, &[0; 7], 8, false, source());
        assert!(done.babble);
        assert_eq!(
            said(&done),
            [(CompletionCode::BabbleDetectedError, at(0), 0, false)]
        );
        assert_eq!(done.writes.as_slice(), [(Iova::new(BUFFERS), 0..4)]);
    }

    #[test]
    fn a_td_spans_a_link_trb_and_the_link_reports_when_it_asks_to() {
        let memory = memory();
        let segment = RING + 0x800;
        let link = LinkTrb::typed()
            .with_ring_segment_pointer(Ptr16::new(Iova::new(segment)).unwrap())
            .with_chain_bit(true)
            .with_interrupt_on_completion(true);
        ring(
            &memory,
            &[
                normal(0, 4).with_chain_bit(true).into_trb(),
                link.into_trb(),
            ],
        );
        let last = normal(1, 4).with_interrupt_on_completion(true).into_trb();
        memory
            .publish_trb(Iova::new(segment), last.with_cycle_bit(true))
            .unwrap();
        let td = read(&memory);
        assert_eq!(td.trbs().len(), 3);
        assert_eq!(td.next().at(), Iova::new(segment + 16));
        let done = complete(&td, &[0; 8], 8, false, source());
        assert_eq!(
            said(&done),
            [
                (CompletionCode::Success, at(1), 0, false),
                (CompletionCode::Success, segment, 0, false),
            ]
        );
        // After a Short Packet the Link TRB still reports Success.
        let done = complete(&td, &[0; 2], 8, false, source());
        assert_eq!(
            said(&done),
            [
                (CompletionCode::Success, at(1), 0, false),
                (CompletionCode::ShortPacket, segment, 2, false),
            ]
        );
    }

    #[test]
    fn a_no_op_td_completes_with_nothing() {
        let memory = memory();
        let trb = NoOpTrb::typed().with_interrupt_on_completion(true);
        ring(&memory, &[trb.into_trb()]);
        let td = read(&memory);
        assert_eq!(td.length(), 0);
        let done = complete(&td, &[], 8, false, source());
        assert_eq!(said(&done), [(CompletionCode::Success, at(0), 0, false)]);
        assert!(done.writes.is_empty());
        assert_eq!(fail(&td, CompletionCode::StallError, source()), None);
    }

    #[test]
    fn an_error_ends_a_td_at_its_first_normal_trb_with_nothing_moved() {
        let memory = memory();
        ring(
            &memory,
            &[
                normal(0, 8).with_chain_bit(true).into_trb(),
                event_data(1).into_trb(),
            ],
        );
        let td = read(&memory);
        let event = fail(&td, CompletionCode::StallError, source()).unwrap();
        assert_eq!(event.event.trb_pointer(), at(0));
        assert_eq!(event.event.trb_transfer_length().get(), 8);
        assert_eq!(
            event.event.completion_code().known(),
            Some(CompletionCode::StallError)
        );
    }

    #[test]
    fn what_is_not_a_whole_td_is_told_apart() {
        let memory = memory();
        assert_eq!(Td::read(&memory, cursor()), Ok(None));
        // The first TRB handed over, the one it chains to not yet.
        ring(&memory, &[normal(0, 4).with_chain_bit(true).into_trb()]);
        assert_eq!(Td::read(&memory, cursor()), Ok(None));
        // A Setup Stage TRB has no place on an interrupt ring.
        ring(&memory, &[SetupStageTrb::typed().into_trb()]);
        let Err(TdError::Invalid { at: bad, stopped }) = Td::read(&memory, cursor()) else {
            panic!("an invalid TD");
        };
        assert_eq!((bad.at, stopped.at()), (Iova::new(RING), Iova::new(RING)));
        // A TD of more TRBs than the layer completes.
        let long: Vec<Trb> = (0..=u64::try_from(TD_TRBS).unwrap())
            .map(|index| normal(index % 4, 1).with_chain_bit(true).into_trb())
            .collect();
        ring(&memory, &long);
        let Err(TdError::Invalid { at: bad, .. }) = Td::read(&memory, cursor()) else {
            panic!("a TD too long");
        };
        assert_eq!(bad.at, Iova::new(at(16)));
    }
}
