//! The endpoint the guest sees in place of a mouse's interrupt IN endpoint:
//! its state as Figure 4-5 of xHCI has it, the guest's TDs on its own ring,
//! and the commands that change them, answered as the controller would
//! (xHCI §4.6.8 to §4.6.10, §4.8.3).
//!
//! The controller never runs the guest's ring of an emulated endpoint. The
//! layer reads the guest's TDs where the endpoint would, and completes each
//! with a report: the device's own, built anew by the layer, or one of the
//! device's that is no mouse's, passed on as it came.
//!
//! # Invariants
//!
//! - TDs are completed in ring order, only while the endpoint is Running, and
//!   each is completed once.
//! - Every event of a TD is made, or none is: a TD whose events have no room
//!   waits, its report kept for it.
//! - An error that halts the endpoint is the last thing it reports until the
//!   guest resets it.

use alloc::{boxed::Box, collections::VecDeque};

use heapless::Vec;

use super::complete::{self, Event, Source, Td, TdError, TdTrb};
use crate::{
    DmaSpace,
    layout::{
        CompletionCode, EndpointState, InterrupterTarget, NormalTrb, Ptr16, ResidualLength,
        TransferEventTrb, TrbView,
    },
    ring::{Cursor, RingError},
};

/// Reports that are no mouse's an endpoint keeps for the guest at most.
pub const FORWARDED: usize = 16;

/// TDs one serving of an endpoint completes at most, so that the time it
/// takes is bounded.
const SERVE_BUDGET: usize = 8;

/// Bytes a private interrupt TD can receive and retain for the guest.
pub const REPORT_BYTES: u16 = 1024;

/// A complete report received by a private interrupt TD, or synthesized.
pub type Report = Vec<u8, { REPORT_BYTES as usize }>;

/// Preallocated report storage, kept off the stack when an endpoint moves.
#[derive(Debug)]
pub struct ReportStorage {
    /// Reports belonging to other collections, oldest first.
    forwarded: VecDeque<Report>,
    /// A report waiting for its TD's events to have room.
    stash: Option<Report>,
}

impl Default for ReportStorage {
    fn default() -> Self {
        Self {
            forwarded: VecDeque::with_capacity(FORWARDED),
            stash: None,
        }
    }
}

/// An endpoint's state as the guest sees it (xHCI Figure 4-5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Virtual {
    /// Running: it completes the guest's TDs.
    Running,
    /// Stopped by the guest.
    Stopped,
    /// Halted by an error of the device's.
    Halted,
    /// Stopped by a TRB it could not execute.
    Error,
}

impl Virtual {
    /// The EP State an Endpoint Context shows for it.
    #[must_use]
    pub const fn state(self) -> EndpointState {
        match self {
            Self::Running => EndpointState::Running,
            Self::Stopped => EndpointState::Stopped,
            Self::Halted => EndpointState::Halted,
            Self::Error => EndpointState::Error,
        }
    }
}

/// How a controller reports stopping an endpoint at a TD it had fetched and
/// moved no data of: both are outcomes xHCI Table 4-2 allows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StopStyle {
    /// Stopped, with the whole length of the TRB left.
    Residual,
    /// Stopped - Length Invalid, as between TDs.
    #[default]
    LengthInvalid,
}

/// What an emulated endpoint does through the rest of the layer.
pub trait Side {
    /// Whether `events` more events can be made now, each into the guest's
    /// ring its interrupter names, without waiting for the guest.
    fn room(&self, events: &[Event]) -> bool;

    /// Makes `event`, after every event made before it.
    fn event(&mut self, event: Event);

    /// The next report the endpoint's mice have to send, if any has one.
    fn report(&mut self) -> Option<Report>;
}

/// What serving an endpoint did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[must_use]
pub struct Served {
    /// TDs it completed.
    pub completed: usize,
    /// Whether it left Running: its context is to show it, and its device
    /// to be stopped.
    pub stopped: bool,
}

/// An endpoint the guest sees in place of a mouse's.
#[derive(Debug)]
pub struct Emulated {
    /// The endpoint, as its events name it.
    source: Source,
    /// Its state.
    virt: Virtual,
    /// Where the guest's next TD is: the endpoint's TR Dequeue Pointer.
    cursor: Cursor,
    /// An error the device answered with while no TD was there to take it:
    /// the next TD ends with it.
    pending: Option<CompletionCode>,
    /// Report backing allocated during controller setup, so endpoint moves
    /// copy neither the forwarding queue nor a stashed large report.
    storage: Box<ReportStorage>,
    /// The endpoint's Max Packet Size.
    max_packet: u16,
    /// Whether the controller parses every Event Data TRB (PAE).
    parse_all: bool,
    /// Whether the guest may have queued a TD since one was last looked for.
    ready: bool,
}

impl Emulated {
    /// An endpoint `source` the guest sees Running, its next TD at
    /// `cursor`, of packets of `max_packet` bytes, on a controller that parses
    /// all Event Data TRBs if `parse_all`. `storage` is empty report storage
    /// reserved during controller setup for up to [`FORWARDED`] reports.
    #[must_use]
    pub const fn new(
        source: Source,
        cursor: Cursor,
        max_packet: u16,
        parse_all: bool,
        storage: Box<ReportStorage>,
    ) -> Self {
        Self {
            source,
            virt: Virtual::Running,
            cursor,
            pending: None,
            storage,
            max_packet,
            parse_all,
            ready: true,
        }
    }

    /// Empties and returns the retained-report storage for another endpoint.
    #[must_use]
    pub fn into_storage(mut self) -> Box<ReportStorage> {
        self.storage.forwarded.clear();
        self.storage.stash = None;
        self.storage
    }

    /// Its state.
    #[must_use]
    pub const fn state(&self) -> Virtual {
        self.virt
    }

    /// Where the guest's next TD is: what its context shows as TR Dequeue
    /// Pointer and Dequeue Cycle State.
    #[must_use]
    pub const fn cursor(&self) -> Cursor {
        self.cursor
    }

    /// Whether it may have something to do: it is Running, the guest may
    /// have a TD queued, and a report waits or a mouse may have one.
    #[must_use]
    pub const fn ready(&self) -> bool {
        matches!(self.virt, Virtual::Running) && self.ready
    }

    /// Whether a report waits that is no mouse's.
    #[must_use]
    pub fn holds_reports(&self) -> bool {
        self.storage.stash.is_some() || !self.storage.forwarded.is_empty()
    }

    /// Whether the device is to be polled for the endpoint: it runs, and no
    /// error the device answered waits for a TD, which the device would only
    /// answer again.
    #[must_use]
    pub const fn wants_device(&self) -> bool {
        matches!(self.virt, Virtual::Running) && self.pending.is_none()
    }

    /// Whether the guest has a whole TD queued at the endpoint's dequeue
    /// pointer.
    pub fn has_td(&self, guest: &impl DmaSpace) -> bool {
        let mut cursor = self.cursor;
        cursor.peek(guest).is_ok()
            && Td::read(guest, cursor).is_ok_and(|td| td.is_some_and(|td| td.length() > 0))
    }

    /// How many more reports that are no mouse's it takes.
    #[must_use]
    pub fn room(&self) -> usize {
        FORWARDED
            .min(self.storage.forwarded.capacity())
            .saturating_sub(self.storage.forwarded.len())
    }

    /// Keeps `report`, which is no mouse's, for the guest's next TD; `false`
    /// if it has no room left for it.
    pub fn forward(&mut self, report: &[u8]) -> bool {
        // Never grow the backing storage while handling device input.
        if self.room() == 0 {
            return false;
        }
        let Ok(report) = Report::from_slice(report) else {
            return false;
        };
        self.storage.forwarded.push_back(report);
        true
    }

    /// The device answered with `code` while no TD of the guest's took it:
    /// the next TD ends with it, as the device would answer it the same way.
    pub fn charge(&mut self, code: CompletionCode) {
        self.pending = Some(code);
    }

    /// The device answered with data: whatever it answered before is over.
    pub const fn recovered(&mut self) {
        self.pending = None;
    }

    /// The guest rang the endpoint's doorbell (xHCI §4.7): a Stopped
    /// endpoint runs again, which its context shows before any event.
    /// Returns whether it was Stopped.
    pub const fn doorbell(&mut self) -> bool {
        match self.virt {
            Virtual::Running => {
                self.ready = true;
                false
            }
            Virtual::Stopped => {
                // The guest may have rearranged its TDs while the endpoint
                // was stopped (xHCI §4.6.9): they are read anew from here.
                self.virt = Virtual::Running;
                self.ready = true;
                true
            }
            // A halted endpoint ignores its doorbell (xHCI §4.8.3).
            Virtual::Halted | Virtual::Error => false,
        }
    }

    /// The guest's Stop Endpoint Command (xHCI §4.6.9): the completion code,
    /// and the Transfer Event the stop generates before the command's
    /// completion. An endpoint with no TD reports Stopped - Length Invalid
    /// at its dequeue pointer, to `fallback`, the slot's interrupter; one
    /// with a TD reports the stop at its first TRB, as `style` says.
    ///
    /// # Errors
    ///
    /// [`TdError::Dma`] or [`TdError::LinkLoop`] if the guest's ring could
    /// not be read.
    pub fn stop(
        &mut self,
        guest: &impl DmaSpace,
        style: StopStyle,
        fallback: InterrupterTarget,
    ) -> Result<(CompletionCode, Option<Event>), TdError> {
        if self.virt != Virtual::Running {
            return Ok((CompletionCode::ContextStateError, None));
        }
        self.settle(guest)?;
        let head = match Td::read(guest, self.cursor) {
            Ok(td) => td.and_then(|td| td.first()),
            Err(TdError::Invalid { .. }) => None,
            Err(error) => return Err(error),
        };
        let event = match head {
            None => Event {
                interrupter: fallback,
                event: self.event(
                    self.cursor.at().as_u64(),
                    0,
                    CompletionCode::StoppedLengthInvalid,
                ),
            },
            Some((TdTrb { at, trb }, interrupter)) => {
                let length = trb
                    .view::<NormalTrb>()
                    .map_or(0, |normal| normal.trb_transfer_length().get());
                let (code, length) = match style {
                    StopStyle::Residual => (CompletionCode::Stopped, length),
                    StopStyle::LengthInvalid => (CompletionCode::StoppedLengthInvalid, 0),
                };
                Event {
                    interrupter,
                    event: self.event(at.as_u64(), length, code),
                }
            }
        };
        self.virt = Virtual::Stopped;
        Ok((CompletionCode::Success, Some(event)))
    }

    /// The guest's Set TR Dequeue Pointer Command (xHCI §4.6.10), for
    /// `stream`: the endpoint goes on from `pointer` with Dequeue Cycle State
    /// `dcs`, and the TDs before are forgotten. Only a Stopped endpoint, or one
    /// in the Error state, takes it; an interrupt endpoint has no streams.
    pub fn set_dequeue(&mut self, pointer: Ptr16, dcs: bool, stream: u16) -> CompletionCode {
        match self.virt {
            Virtual::Stopped | Virtual::Error if stream != 0 => CompletionCode::TrbError,
            Virtual::Stopped | Virtual::Error => {
                self.cursor = Cursor::new(pointer, dcs);
                self.virt = Virtual::Stopped;
                self.storage.stash = None;
                CompletionCode::Success
            }
            Virtual::Running | Virtual::Halted => CompletionCode::ContextStateError,
        }
    }

    /// The guest's Reset Endpoint Command (xHCI §4.6.8): a Halted endpoint
    /// is Stopped.
    pub const fn reset(&mut self) -> CompletionCode {
        if let Virtual::Halted = self.virt {
            self.virt = Virtual::Stopped;
            CompletionCode::Success
        } else {
            CompletionCode::ContextStateError
        }
    }

    /// Ends the guest's next TD with `code`, an error the device answered,
    /// if there is one and its event has room; else the next TD found ends
    /// with it. A Running endpoint halts on it.
    ///
    /// # Errors
    ///
    /// [`TdError::Dma`] or [`TdError::LinkLoop`] if the guest's ring could
    /// not be read.
    pub fn fail(
        &mut self,
        guest: &impl DmaSpace,
        side: &mut impl Side,
        code: CompletionCode,
    ) -> Result<Served, TdError> {
        self.charge(code);
        self.serve(guest, side)
    }

    /// Completes the guest's TDs with the reports there are, for as long as
    /// the endpoint runs, a TD is queued, a report waits, and the events
    /// have room.
    ///
    /// # Errors
    ///
    /// [`TdError::Dma`] or [`TdError::LinkLoop`] if the guest's ring could
    /// not be read.
    pub fn serve(
        &mut self,
        guest: &impl DmaSpace,
        side: &mut impl Side,
    ) -> Result<Served, TdError> {
        let mut served = Served::default();
        for _ in 0..SERVE_BUDGET {
            if self.virt != Virtual::Running {
                break;
            }
            self.settle(guest)?;
            let td = match Td::read(guest, self.cursor) {
                Ok(Some(td)) => td,
                Ok(None) => {
                    self.ready = false;
                    break;
                }
                Err(TdError::Invalid { at, stopped }) => {
                    let event = complete::trb_error(at, self.source);
                    if !side.room(&[event]) {
                        break;
                    }
                    side.event(event);
                    self.cursor = stopped;
                    self.virt = Virtual::Error;
                    served.stopped = true;
                    break;
                }
                Err(error) => return Err(error),
            };
            if td.length() == 0 {
                // A TD that moves no data is done as soon as it is reached.
                if !self.finish(guest, side, &td, &[]) {
                    break;
                }
                served.completed += 1;
                continue;
            }
            if let Some(code) = self.pending {
                let Some(event) = complete::fail(&td, code, self.source) else {
                    break;
                };
                if !side.room(&[event]) {
                    break;
                }
                side.event(event);
                self.pending = None;
                // The endpoint stops at the TD, which the guest moves past.
                self.virt = if code == CompletionCode::TrbError {
                    Virtual::Error
                } else {
                    Virtual::Halted
                };
                served.stopped = true;
                served.completed += 1;
                break;
            }
            let Some(report) = self
                .storage
                .stash
                .take()
                .or_else(|| self.storage.forwarded.pop_front())
                .or_else(|| side.report())
            else {
                break;
            };
            if !self.finish(guest, side, &td, &report) {
                self.storage.stash = Some(report);
                break;
            }
            served.completed += 1;
            if self.virt != Virtual::Running {
                served.stopped = true;
            }
        }
        Ok(served)
    }

    /// Completes `td` with `report` if its events have room, writing the
    /// report into its buffers first; returns whether it did.
    fn finish(
        &mut self,
        guest: &impl DmaSpace,
        side: &mut impl Side,
        td: &Td,
        report: &[u8],
    ) -> bool {
        let completion =
            complete::complete(td, report, self.max_packet, self.parse_all, self.source);
        if !side.room(&completion.events) {
            return false;
        }
        for (at, bytes) in &completion.writes {
            // A guest that gave no memory for its buffer loses the data, as
            // it would lose the controller's write.
            if let Some(bytes) = report.get(bytes.clone()) {
                let _ = guest.write(*at, bytes);
            }
        }
        for event in completion.events {
            side.event(event);
        }
        if completion.babble {
            self.virt = Virtual::Halted;
        } else {
            self.cursor = td.next();
        }
        true
    }

    /// Moves the cursor past the Link TRBs handed over at it, as a
    /// controller's dequeue pointer moves past them (xHCI §4.9.2.2).
    fn settle(&mut self, guest: &impl DmaSpace) -> Result<(), TdError> {
        self.cursor
            .peek(guest)
            .map(|_| ())
            .map_err(|error| match error {
                RingError::Dma(error) => TdError::Dma(error),
                RingError::LinkLoop { at } => TdError::LinkLoop { at },
            })
    }

    /// A Transfer Event of the endpoint.
    fn event(&self, pointer: u64, length: u32, code: CompletionCode) -> TransferEventTrb {
        TransferEventTrb::typed()
            .with_trb_pointer(pointer)
            .with_trb_transfer_length(ResidualLength::from_bits(length))
            .with_completion_code(code.into())
            .with_endpoint_id(self.source.dci)
            .with_slot_id(self.source.slot)
    }
}

#[cfg(test)]
mod tests {
    use alloc::{boxed::Box, collections::VecDeque, vec::Vec};

    use super::{Emulated, FORWARDED, Report, Side, StopStyle, Virtual};
    use crate::{
        DmaSpace, Iova,
        iova::TestMemory,
        layout::{
            CompletionCode, EndpointId, InterrupterTarget, NoOpTrb, NormalTrb, Ptr16,
            SetupStageTrb, TransferLength, Trb, TrbView,
        },
        mouse::complete::{Event, Source},
        ring::Cursor,
    };

    const RING: u64 = 0x1_0000;
    const BUFFERS: u64 = 0x2_0000;

    /// The rest of the layer, as far as an endpoint sees it.
    #[derive(Default)]
    struct Fake {
        /// Events that fit before the guest has to make room.
        room: usize,
        /// The events made.
        events: Vec<Event>,
        /// Reports the mice have.
        reports: VecDeque<Report>,
    }

    impl Side for Fake {
        fn room(&self, events: &[Event]) -> bool {
            events.len() <= self.room
        }

        fn event(&mut self, event: Event) {
            self.room -= 1;
            self.events.push(event);
        }

        fn report(&mut self) -> Option<Report> {
            self.reports.pop_front()
        }
    }

    fn fake(reports: &[&[u8]]) -> Fake {
        Fake {
            room: 64,
            reports: reports
                .iter()
                .map(|report| Report::from_slice(report).unwrap())
                .collect(),
            ..Fake::default()
        }
    }

    fn memory() -> TestMemory {
        let memory = TestMemory::new();
        memory.ram(Iova::new(RING), 0x1000);
        memory.ram(Iova::new(BUFFERS), 0x1000);
        memory
    }

    fn at(index: u64) -> Iova {
        Iova::new(RING + 16 * index)
    }

    /// An interrupt URB: a Normal TRB of eight bytes with IOC and ISP, into
    /// the `index`th buffer, its events to interrupter 1.
    fn urb(index: u64) -> Trb {
        NormalTrb::typed()
            .with_data_buffer_pointer(BUFFERS + 0x40 * index)
            .with_trb_transfer_length(TransferLength::new(8).unwrap())
            .with_interrupter_target(InterrupterTarget::new(1).unwrap())
            .with_interrupt_on_completion(true)
            .with_interrupt_on_short_packet(true)
            .into_trb()
    }

    /// Hands `trb` over at the `index`th place of the ring.
    fn queue(memory: &TestMemory, index: u64, trb: Trb) {
        memory
            .publish_trb(at(index), trb.with_cycle_bit(true))
            .unwrap();
    }

    fn endpoint() -> Emulated {
        let source = Source {
            slot: 1,
            dci: EndpointId::new(3).unwrap(),
        };
        let cursor = Cursor::new(Ptr16::new(at(0)).unwrap(), true);
        Emulated::new(source, cursor, 8, false, Box::default())
    }

    fn fallback() -> InterrupterTarget {
        InterrupterTarget::new(2).unwrap()
    }

    /// The code, pointer and length of an event.
    fn said(event: &Event) -> (CompletionCode, u64, u32) {
        (
            event.event.completion_code().known().unwrap(),
            event.event.trb_pointer(),
            event.event.trb_transfer_length().get(),
        )
    }

    #[test]
    fn reports_complete_the_guests_tds_in_order() {
        let memory = memory();
        let mut endpoint = endpoint();
        let mut side = fake(&[&[1, 2, 3], &[4, 5, 6, 7, 8, 9, 10]]);
        queue(&memory, 0, urb(0));
        queue(&memory, 1, urb(1));
        let served = endpoint.serve(&memory, &mut side).unwrap();
        assert_eq!(served.completed, 2);
        assert!(!served.stopped);
        let seen: Vec<_> = side.events.iter().map(said).collect();
        assert_eq!(
            seen,
            [
                (CompletionCode::ShortPacket, at(0).as_u64(), 5),
                (CompletionCode::ShortPacket, at(1).as_u64(), 1),
            ]
        );
        assert_eq!(side.events[0].interrupter.get(), 1);
        let mut first = [0; 3];
        memory.read(Iova::new(BUFFERS), &mut first).unwrap();
        assert_eq!(first, [1, 2, 3]);
        assert_eq!(endpoint.cursor().at(), at(2));
        // No TD left: nothing to do until the guest rings again.
        assert!(!endpoint.ready());
        side.reports.push_back(Report::from_slice(&[9]).unwrap());
        assert_eq!(endpoint.serve(&memory, &mut side).unwrap().completed, 0);
        assert!(!endpoint.doorbell());
        assert!(endpoint.ready());
        queue(&memory, 2, urb(2));
        assert_eq!(endpoint.serve(&memory, &mut side).unwrap().completed, 1);
    }

    #[test]
    fn a_td_whose_events_have_no_room_waits_with_its_report() {
        let memory = memory();
        let mut endpoint = endpoint();
        let mut side = fake(&[&[1], &[2]]);
        side.room = 0;
        queue(&memory, 0, urb(0));
        queue(&memory, 1, urb(1));
        assert_eq!(endpoint.serve(&memory, &mut side).unwrap().completed, 0);
        assert!(side.events.is_empty());
        side.room = 64;
        assert_eq!(endpoint.serve(&memory, &mut side).unwrap().completed, 2);
        let mut bytes = [0; 1];
        memory.read(Iova::new(BUFFERS), &mut bytes).unwrap();
        assert_eq!(bytes, [1]);
        memory.read(Iova::new(BUFFERS + 0x40), &mut bytes).unwrap();
        assert_eq!(bytes, [2]);
    }

    #[test]
    fn a_large_forwarded_report_waits_intact_for_event_space() {
        let memory = memory();
        let mut endpoint = endpoint();
        let report: Vec<_> = (0_u16..1024).map(|byte| byte.to_le_bytes()[0]).collect();
        assert!(endpoint.forward(&report));
        let trb = urb(0)
            .view::<NormalTrb>()
            .unwrap()
            .with_trb_transfer_length(TransferLength::new(1024).unwrap());
        queue(&memory, 0, trb.into_trb());
        let mut side = fake(&[]);
        side.room = 0;
        assert_eq!(endpoint.serve(&memory, &mut side).unwrap().completed, 0);
        assert!(endpoint.storage.forwarded.is_empty());
        assert!(endpoint.holds_reports());
        assert_eq!(endpoint.cursor().at(), at(0));
        side.room = 1;
        assert_eq!(endpoint.serve(&memory, &mut side).unwrap().completed, 1);
        let mut received = [0; 1024];
        memory.read(Iova::new(BUFFERS), &mut received).unwrap();
        assert_eq!(received.as_slice(), report);
        assert_eq!(
            said(&side.events[0]),
            (CompletionCode::Success, at(0).as_u64(), 0)
        );
        assert!(!endpoint.holds_reports());
        assert_eq!(endpoint.serve(&memory, &mut side).unwrap().completed, 0);
    }

    #[test]
    fn recycled_forwarding_storage_retains_no_previous_endpoint_reports() {
        let memory = memory();
        let mut endpoint = endpoint();
        assert!(endpoint.forward(&[1; 1024]));
        assert!(endpoint.forward(&[2; 1024]));
        queue(&memory, 0, urb(0));
        let mut side = fake(&[]);
        side.room = 0;
        assert_eq!(endpoint.serve(&memory, &mut side).unwrap().completed, 0);
        assert!(endpoint.storage.stash.is_some());
        assert_eq!(endpoint.storage.forwarded.len(), 1);
        let capacity = endpoint.storage.forwarded.capacity();
        let storage = endpoint.into_storage();
        assert_eq!(storage.forwarded.capacity(), capacity);
        assert!(storage.forwarded.is_empty());
        let mut next = self::endpoint();
        next.storage = storage;
        assert!(!next.holds_reports());
        side.room = 1;
        assert_eq!(next.serve(&memory, &mut side).unwrap().completed, 0);
    }

    #[test]
    fn forwarding_never_grows_its_reserved_storage_or_exceeds_the_report_limit() {
        for capacity in [0, 4, FORWARDED, FORWARDED * 2] {
            let mut endpoint = endpoint();
            endpoint.storage.forwarded = VecDeque::with_capacity(capacity);
            let allocated = endpoint.storage.forwarded.capacity();
            let limit = allocated.min(FORWARDED);
            for _ in 0..3 {
                for index in 0..limit {
                    assert_eq!(endpoint.room(), limit - index);
                    assert!(endpoint.forward(&[1; 1024]));
                }
                assert_eq!(endpoint.room(), 0);
                assert!(!endpoint.forward(&[2; 1024]));
                assert_eq!(endpoint.storage.forwarded.len(), limit);
                endpoint.storage.forwarded.clear();
                assert!(!endpoint.forward(&[3; 1025]));
                assert!(endpoint.storage.forwarded.is_empty());
                assert_eq!(endpoint.storage.forwarded.capacity(), allocated);
            }
        }
    }

    #[test]
    fn reports_of_other_collections_go_first_and_unchanged() {
        let memory = memory();
        let mut endpoint = endpoint();
        let mut side = fake(&[&[1, 0, 0, 0]]);
        assert!(endpoint.forward(&[2, 4, 0, 0, 0, 0, 0, 0]));
        queue(&memory, 0, urb(0));
        queue(&memory, 1, urb(1));
        assert_eq!(endpoint.serve(&memory, &mut side).unwrap().completed, 2);
        let mut bytes = [0; 8];
        memory.read(Iova::new(BUFFERS), &mut bytes).unwrap();
        assert_eq!(bytes, [2, 4, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            said(&side.events[0]),
            (CompletionCode::Success, at(0).as_u64(), 0)
        );
        assert_eq!(
            said(&side.events[1]),
            (CompletionCode::ShortPacket, at(1).as_u64(), 4)
        );
    }

    #[test]
    fn a_stop_reports_where_the_endpoint_stopped() {
        let memory = memory();
        // Nothing queued: Length Invalid at the dequeue pointer, to the
        // slot's interrupter.
        let mut endpoint = endpoint();
        let (code, event) = endpoint
            .stop(&memory, StopStyle::Residual, fallback())
            .unwrap();
        let event = event.unwrap();
        assert_eq!(code, CompletionCode::Success);
        assert_eq!(
            said(&event),
            (CompletionCode::StoppedLengthInvalid, at(0).as_u64(), 0)
        );
        assert_eq!(event.interrupter, fallback());
        assert_eq!(endpoint.state(), Virtual::Stopped);
        // Only a Running endpoint stops.
        let (code, event) = endpoint
            .stop(&memory, StopStyle::Residual, fallback())
            .unwrap();
        assert_eq!((code, event), (CompletionCode::ContextStateError, None));
        // A TD queued: at its first TRB, in the controller's style.
        queue(&memory, 0, urb(0));
        for (style, expected) in [
            (
                StopStyle::Residual,
                (CompletionCode::Stopped, at(0).as_u64(), 8),
            ),
            (
                StopStyle::LengthInvalid,
                (CompletionCode::StoppedLengthInvalid, at(0).as_u64(), 0),
            ),
        ] {
            let mut endpoint = self::endpoint();
            let (_, event) = endpoint.stop(&memory, style, fallback()).unwrap();
            let event = event.unwrap();
            assert_eq!(said(&event), expected);
            assert_eq!(event.interrupter.get(), 1);
            // The TD was not completed and is there after the restart.
            assert!(endpoint.doorbell());
            assert_eq!(endpoint.cursor().at(), at(0));
        }
    }

    #[test]
    fn commands_are_taken_only_in_the_states_that_take_them() {
        let mut endpoint = endpoint();
        let pointer = Ptr16::new(at(5)).unwrap();
        // Running: neither Set TR Dequeue Pointer nor Reset Endpoint.
        assert_eq!(
            endpoint.set_dequeue(pointer, false, 0),
            CompletionCode::ContextStateError
        );
        assert_eq!(endpoint.reset(), CompletionCode::ContextStateError);
        let memory = memory();
        let _ = endpoint
            .stop(&memory, StopStyle::Residual, fallback())
            .unwrap();
        assert_eq!(
            endpoint.set_dequeue(pointer, false, 3),
            CompletionCode::TrbError
        );
        assert_eq!(
            endpoint.set_dequeue(pointer, false, 0),
            CompletionCode::Success
        );
        assert_eq!(endpoint.cursor().at(), at(5));
        assert!(!endpoint.cursor().ccs());
        assert_eq!(endpoint.reset(), CompletionCode::ContextStateError);
    }

    #[test]
    fn an_error_the_device_answered_ends_the_next_td_and_halts() {
        let memory = memory();
        let mut endpoint = endpoint();
        let mut side = fake(&[&[1]]);
        // No TD yet: the stall waits for one.
        let served = endpoint
            .fail(&memory, &mut side, CompletionCode::StallError)
            .unwrap();
        assert_eq!(served.completed, 0);
        assert!(side.events.is_empty());
        queue(&memory, 0, urb(0));
        assert!(!endpoint.doorbell());
        let served = endpoint.serve(&memory, &mut side).unwrap();
        assert!(served.stopped);
        assert_eq!(
            side.events.iter().map(said).collect::<Vec<_>>(),
            [(CompletionCode::StallError, at(0).as_u64(), 8)]
        );
        assert_eq!(endpoint.state(), Virtual::Halted);
        // Halted: the doorbell is ignored, the report stays the mice's.
        assert!(!endpoint.doorbell());
        assert_eq!(endpoint.serve(&memory, &mut side).unwrap().completed, 0);
        assert_eq!(side.reports.len(), 1);
        // Reset Endpoint, then Set TR Dequeue Pointer past the TD.
        assert_eq!(endpoint.reset(), CompletionCode::Success);
        assert_eq!(endpoint.state(), Virtual::Stopped);
        let next = Ptr16::new(at(1)).unwrap();
        assert_eq!(endpoint.set_dequeue(next, true, 0), CompletionCode::Success);
        queue(&memory, 1, urb(1));
        assert!(endpoint.doorbell());
        assert_eq!(endpoint.serve(&memory, &mut side).unwrap().completed, 1);
    }

    #[test]
    fn a_report_longer_than_the_td_halts_on_babble() {
        let memory = memory();
        let mut endpoint = endpoint();
        let mut side = fake(&[&[0; 9]]);
        queue(&memory, 0, urb(0));
        let served = endpoint.serve(&memory, &mut side).unwrap();
        assert!(served.stopped);
        assert_eq!(endpoint.state(), Virtual::Halted);
        assert_eq!(said(&side.events[0]).0, CompletionCode::BabbleDetectedError);
        assert_eq!(endpoint.cursor().at(), at(0));
    }

    #[test]
    fn a_trb_that_has_no_place_on_the_ring_is_a_trb_error() {
        let memory = memory();
        let mut endpoint = endpoint();
        let mut side = fake(&[&[1]]);
        queue(&memory, 0, SetupStageTrb::typed().into_trb());
        let served = endpoint.serve(&memory, &mut side).unwrap();
        assert!(served.stopped);
        assert_eq!(endpoint.state(), Virtual::Error);
        assert_eq!(said(&side.events[0]).0, CompletionCode::TrbError);
        // The Error state takes Set TR Dequeue Pointer, and is Stopped then.
        let pointer = Ptr16::new(at(1)).unwrap();
        assert_eq!(
            endpoint.set_dequeue(pointer, true, 0),
            CompletionCode::Success
        );
        assert_eq!(endpoint.state(), Virtual::Stopped);
    }

    #[test]
    fn tds_that_move_no_data_complete_without_a_report() {
        let memory = memory();
        let mut endpoint = endpoint();
        let mut side = fake(&[]);
        let no_op = NoOpTrb::typed().with_interrupt_on_completion(true);
        queue(&memory, 0, no_op.into_trb());
        queue(&memory, 1, no_op.into_trb());
        queue(&memory, 2, urb(0));
        let served = endpoint.serve(&memory, &mut side).unwrap();
        assert_eq!(served.completed, 2);
        assert_eq!(endpoint.cursor().at(), at(2));
        assert_eq!(
            side.events
                .iter()
                .map(|event| said(event).0)
                .collect::<Vec<_>>(),
            [CompletionCode::Success, CompletionCode::Success]
        );
    }
}
