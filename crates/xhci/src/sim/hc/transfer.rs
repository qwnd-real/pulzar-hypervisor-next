//! The transfer engine: Transfer Rings, TDs and the transactions that move
//! their data (xHCI §4.9.2, §4.10, §4.11.2, §4.14.3).
//!
//! An endpoint is given the bus one transaction at a time, at its service
//! interval. In between, the engine does the work that needs no transaction:
//! it follows Link TRBs and reports TRBs that complete without moving data.
//! The TRBs of a TD are read when the TD begins, and the TRBs read are the ones
//! executed: software that changes them afterwards without stopping the
//! endpoint first is not seen (xHCI §4.6.9).

use alloc::vec::Vec;

use usb::Direction;

use super::{MICROFRAME, Nanos, State, state::Change};
use crate::{
    DmaSpace, Iova,
    layout::{
        CompletionCode, EndpointId, EndpointType, ResidualLength, TransferEventTrb, TransferType,
        Trb, TrbView,
    },
    ring::Cursor,
    sim::{
        config::{DequeueWrite, RingFull, ShortFill, StopStyle},
        device::Response,
        events::Fault,
        slot::{Endpoint, EpState, Lag},
        td::{self, Buffer, Control, Entry, Flags, Kind, Td},
    },
};

/// Bytes in a TRB.
const TRB: u64 = 16;

/// `SET_ADDRESS` (USB 2.0 §9.4, Table 9-4).
const SET_ADDRESS: u8 = 5;

/// What an endpoint's turn came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drive {
    /// It used the bus: it is next given it a service interval from now.
    Transacted,
    /// There is nothing to do until software rings the doorbell.
    Idle,
    /// A TD ended without a transaction: the endpoint goes on at once.
    Done,
    /// The endpoint halted, or went to the Error state.
    Halted,
}

/// What executing a TRB came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// It took no transaction: on to the next TRB.
    Go,
    /// It took the endpoint's turn on the bus.
    Bus,
    /// The endpoint halted.
    Halt,
}

/// Which endpoint a step is for.
#[derive(Clone, Copy, Debug)]
struct Who {
    /// The slot.
    id: u8,
    /// The Device Context Index.
    dci: u8,
}

/// The event a TRB generates.
#[derive(Clone, Copy, Debug)]
struct Report {
    /// The TRB Pointer: the TRB, or with `data` its Event Data.
    pointer: u64,
    /// The TRB Transfer Length: the residual, or with `data` the bytes moved.
    length: u32,
    /// The Completion Code.
    code: CompletionCode,
    /// Whether it is an Event Data event.
    data: bool,
}

/// Bytes of the data of a TD, in one of its TRBs.
#[derive(Clone, Copy, Debug)]
struct Span {
    /// The TRB, as an index into the TD.
    index: usize,
    /// Where in the TRB's buffer the bytes begin.
    offset: u32,
    /// How many there are.
    length: u32,
}

impl State {
    /// The time between the turns an endpoint gets the bus (xHCI §4.14.3): its
    /// interval for an interrupt endpoint, a microframe for the others.
    fn service_interval(endpoint: &Endpoint) -> Nanos {
        match endpoint.context.dword1.endpoint_type() {
            EndpointType::InterruptIn | EndpointType::InterruptOut => {
                MICROFRAME * 2_u64.pow(u32::from(endpoint.context.dword0.interval().min(15)))
            }
            _ => MICROFRAME,
        }
    }

    /// Gives a running endpoint whose doorbell was rung its turn at once, if it
    /// is not waiting for one.
    pub(super) fn kick(&mut self, id: u8, dci: u8) {
        let now = self.now;
        if let Some(endpoint) = self.slot_mut(id).and_then(|slot| slot.endpoint(dci)) {
            endpoint.next.get_or_insert(now);
        }
    }

    /// The endpoint that is due for the bus now, if any.
    fn next_due(&self) -> Option<Who> {
        if self.status.halted() {
            return None;
        }
        self.slots.iter().enumerate().find_map(|(slot, record)| {
            record
                .endpoints
                .iter()
                .enumerate()
                .find_map(|(index, endpoint)| {
                    let due = endpoint.state == EpState::Running
                        && endpoint.next.is_some_and(|next| next <= self.now)
                        && !self.transfers_blocked(endpoint);
                    due.then(|| Who {
                        id: u8::try_from(slot + 1).expect("a slot number"),
                        dci: u8::try_from(index + 1).expect("a Device Context Index"),
                    })
                })
        })
    }

    /// Whether a full Event Ring stops `endpoint`'s Transfer Ring (xHCI
    /// §4.9.4): a full Primary Event Ring stops them all, and a full
    /// Secondary one all of them or only those that target it, as the
    /// controller's knob says. A ring targets the interrupters its TD in
    /// progress names, or else the TRB it executes next.
    fn transfers_blocked(&self, endpoint: &Endpoint) -> bool {
        let full = |index: u16| {
            self.interrupters
                .get(usize::from(index))
                .is_some_and(|interrupter| interrupter.ring_ref().waiting_for_room())
        };
        if full(0) {
            return true;
        }
        if self.config.knobs.ring_full == RingFull::All {
            return self
                .interrupters
                .iter()
                .any(|interrupter| interrupter.ring_ref().waiting_for_room());
        }
        match endpoint.td.as_ref().filter(|td| !td.entries.is_empty()) {
            Some(td) => td
                .entries
                .iter()
                .any(|entry| full(Flags::of(entry.trb).target)),
            None => self
                .next_trb(endpoint.dequeue, endpoint.cycle)
                .is_some_and(|trb| full(Flags::of(trb).target)),
        }
    }

    /// The TRB a consumer at `at` with Consumer Cycle State `cycle` executes
    /// next, past any Link TRB, if software has handed it over.
    fn next_trb(&self, at: u64, cycle: bool) -> Option<Trb> {
        let at = crate::layout::Ptr16::new(Iova::new(at))?;
        Cursor::new(at, cycle).peek(&*self.memory).ok().flatten()
    }

    /// Whether `endpoint` has work it is to finish before the controller
    /// halts: it runs, and has a TD in progress or one handed over (xHCI
    /// §5.4.1.1).
    pub(super) fn busy(&self, endpoint: &Endpoint) -> bool {
        if endpoint.state != EpState::Running {
            return false;
        }
        let entries = endpoint.td.as_ref().map_or(&[][..], |td| &td.entries[..]);
        if entries
            .iter()
            .any(|entry| Kind::of(entry.trb) != Kind::Link)
        {
            return true;
        }
        let (at, cycle) = entries
            .last()
            .map_or((endpoint.dequeue, endpoint.cycle), |last| {
                (last.next, last.cycle)
            });
        self.next_trb(at, cycle).is_some()
    }

    /// When the first endpoint to be given the bus is.
    pub(super) fn next_service(&self) -> Option<Nanos> {
        self.slots
            .iter()
            .flat_map(|slot| slot.endpoints.iter())
            .filter(|endpoint| endpoint.state == EpState::Running)
            .filter_map(|endpoint| endpoint.next)
            .min()
    }

    /// Gives the bus to the endpoints that are due for it.
    pub(super) fn step_endpoints(&mut self) {
        while let Some(who) = self.next_due() {
            if let Err(Fault(at)) = self.step_endpoint(who) {
                self.fail(at);
                return;
            }
        }
    }

    /// Runs an endpoint until it uses the bus or has nothing to do.
    fn step_endpoint(&mut self, who: Who) -> Result<(), Fault> {
        let slot = usize::from(who.id) - 1;
        let index = usize::from(who.dci) - 1;
        let mut endpoint = self.slots[slot].endpoints[index].clone();
        let mut td = endpoint.td.take().unwrap_or_default();
        endpoint.next = None;
        let outcome = self.drive(who, &mut endpoint, &mut td);
        let now = self.now;
        let drive = match outcome {
            Ok(drive) => drive,
            Err(fault) => {
                endpoint.td = Some(td);
                self.slots[slot].endpoints[index] = endpoint;
                return Err(fault);
            }
        };
        match drive {
            Drive::Transacted => endpoint.next = Some(now + Self::service_interval(&endpoint)),
            Drive::Done => endpoint.next = Some(now),
            Drive::Idle | Drive::Halted => {}
        }
        let finished = td.complete && td.index >= td.entries.len();
        if drive == Drive::Halted {
            endpoint.clear_transfer();
        } else if !finished && !td.entries.is_empty() {
            endpoint.td = Some(td);
        }
        let running = endpoint.state == EpState::Running;
        self.slots[slot].endpoints[index] = endpoint;
        // A controller may keep the Output Endpoint Context's TR Dequeue
        // Pointer current while the endpoint runs, though it is defined only
        // once the endpoint halts or stops (xHCI Table 6-10).
        if finished && running && self.config.knobs.dequeue_write == DequeueWrite::EveryTd {
            self.write_dequeue(who.id, who.dci)?;
        }
        Ok(())
    }

    /// Executes the TRBs of the TD up to the first transaction.
    fn drive(&mut self, who: Who, endpoint: &mut Endpoint, td: &mut Td) -> Result<Drive, Fault> {
        let mut transacted = false;
        loop {
            let Some(entry) = td.entries.get(td.index).copied() else {
                if td.complete {
                    return Ok(if transacted {
                        Drive::Transacted
                    } else {
                        Drive::Done
                    });
                }
                if !self.extend(endpoint, td)? {
                    return Ok(if transacted {
                        Drive::Transacted
                    } else {
                        Drive::Idle
                    });
                }
                continue;
            };
            let kind = Kind::of(entry.trb);
            let moves = kind.moves_data() && !td.short && !td.short_next;
            if (moves || matches!(kind, Kind::Setup | Kind::Status)) && transacted {
                return Ok(Drive::Transacted);
            }
            let step = if td.short {
                self.skip(who, endpoint, td, entry)
            } else {
                match kind {
                    Kind::Link | Kind::NoOp => self.pass(who, endpoint, td, entry),
                    Kind::EventData => self.event_data(who, endpoint, td, entry),
                    Kind::Setup => self.setup_stage(who, endpoint, td, entry),
                    Kind::Normal | Kind::Data => self.data_packet(who, endpoint, td, entry)?,
                    Kind::Status => self.status_stage(who, endpoint, td, entry),
                    Kind::Invalid => self.trb_error(who, endpoint, entry),
                }
            };
            match step {
                Step::Go => {}
                Step::Bus => transacted = true,
                Step::Halt => return Ok(Drive::Halted),
            }
        }
    }

    /// Reads TRBs onto the TD from where it ends, as far as they are valid.
    /// Returns whether it read any.
    fn extend(&mut self, endpoint: &mut Endpoint, td: &mut Td) -> Result<bool, Fault> {
        let (mut at, mut cycle) = td
            .entries
            .last()
            .map_or((endpoint.dequeue, endpoint.cycle), |last| {
                (last.next, last.cycle)
            });
        let before = td.entries.len();
        while !td.complete {
            let Some(trb) = self.fetch(endpoint, at, cycle)? else {
                break;
            };
            let kind = Kind::of(trb);
            let (next, next_cycle) = if kind == Kind::Link {
                let link = td::link(trb);
                (
                    link.ring_segment_pointer().iova().as_u64(),
                    cycle != link.toggle_cycle(),
                )
            } else {
                (at + TRB, cycle)
            };
            td.entries.push(Entry {
                at,
                trb,
                next,
                cycle: next_cycle,
            });
            // Only a Setup Stage TRB has no Chain bit and is still the end of
            // its TD.
            td.complete = kind == Kind::Setup || !Flags::of(trb).chain;
            (at, cycle) = (next, next_cycle);
        }
        Ok(td.entries.len() > before)
    }

    /// Reads the TRB at `at`, from what the endpoint read ahead if it did. It
    /// is `None` if the TRB is not one the producer has written yet: its Cycle
    /// bit is not `cycle`, so the ring is empty or the TD waits for the rest
    /// of its TRBs (xHCI §4.9.2).
    fn fetch(&self, endpoint: &mut Endpoint, at: u64, cycle: bool) -> Result<Option<Trb>, Fault> {
        let cached = endpoint
            .cache
            .iter()
            .position(|(cached, _)| *cached == at)
            .map(|position| endpoint.cache.remove(position).1);
        let trb = match cached {
            Some(trb) => trb,
            None => self.memory.read_trb(Iova::new(at))?,
        };
        if trb.cycle_bit() != cycle {
            return Ok(None);
        }
        if Kind::of(trb) != Kind::Link {
            self.read_ahead(endpoint, at, cycle);
        }
        Ok(Some(trb))
    }

    /// Reads the TRBs after the one at `at` into the cache, for as many as the
    /// controller reads ahead and as long as they are valid TRBs of the same
    /// segment (xHCI §4.6.9: the controller may hold TRBs it has read).
    fn read_ahead(&self, endpoint: &mut Endpoint, at: u64, cycle: bool) {
        for step in 1..=u64::from(self.config.knobs.read_ahead) {
            let ahead = at + step * TRB;
            if endpoint.cache.iter().any(|(cached, _)| *cached == ahead) {
                continue;
            }
            let Ok(trb) = self.memory.read_trb(Iova::new(ahead)) else {
                break;
            };
            if trb.cycle_bit() != cycle || Kind::of(trb) == Kind::Link {
                break;
            }
            endpoint.cache.push((ahead, trb));
        }
    }

    /// Moves the endpoint's Dequeue Pointer past the TRB `entry`, and the TD
    /// with it.
    fn move_on(endpoint: &mut Endpoint, td: &mut Td, entry: Entry) {
        endpoint.dequeue = entry.next;
        endpoint.cycle = entry.cycle;
        td.index += 1;
        td.offset = 0;
    }

    /// Passes the TRB `entry`, which completed: with IOC it reports Success and
    /// no residual.
    fn pass(&mut self, who: Who, endpoint: &mut Endpoint, td: &mut Td, entry: Entry) -> Step {
        let flags = Flags::of(entry.trb);
        if flags.ioc {
            self.report(
                who,
                flags,
                Report {
                    pointer: entry.at,
                    length: 0,
                    code: CompletionCode::Success,
                    data: false,
                },
            );
        }
        Self::move_on(endpoint, td, entry);
        Step::Go
    }

    /// An Event Data TRB reached in the course of a TD (xHCI §4.11.5.2): with
    /// IOC it reports the bytes moved since the last one.
    fn event_data(&mut self, who: Who, endpoint: &mut Endpoint, td: &mut Td, entry: Entry) -> Step {
        let flags = Flags::of(entry.trb);
        if flags.ioc {
            self.report(
                who,
                flags,
                Report {
                    pointer: td::event_data(entry.trb).event_data(),
                    length: td.edtla,
                    code: CompletionCode::Success,
                    data: true,
                },
            );
        }
        td.edtla = 0;
        Self::move_on(endpoint, td, entry);
        Step::Go
    }

    /// Passes a TRB of a TD whose data ended in a Short Packet (xHCI
    /// §4.10.1.1): the TD's other TRBs move no data, and report only what the
    /// specification says is owed. The first Event Data TRB is parsed, the
    /// others only if the controller parses them all (PAE); the last TRB of the
    /// TD reports the Short Packet if the TRB it happened in did not.
    fn skip(&mut self, who: Who, endpoint: &mut Endpoint, td: &mut Td, entry: Entry) -> Step {
        let flags = Flags::of(entry.trb);
        let last = td.complete && td.index + 1 == td.entries.len();
        match Kind::of(entry.trb) {
            Kind::Link | Kind::NoOp => return self.pass(who, endpoint, td, entry),
            Kind::EventData => {
                if flags.ioc && (!td.event_data_seen || self.config.parse_all_event_data) {
                    self.report(
                        who,
                        flags,
                        Report {
                            pointer: td::event_data(entry.trb).event_data(),
                            length: td.edtla,
                            code: CompletionCode::ShortPacket,
                            data: true,
                        },
                    );
                }
                td.edtla = 0;
                td.event_data_seen = true;
            }
            Kind::Normal | Kind::Data if last && flags.ioc && !td.reported => {
                self.report(
                    who,
                    flags,
                    Report {
                        pointer: entry.at,
                        length: Buffer::of(entry.trb).length,
                        code: CompletionCode::ShortPacket,
                        data: false,
                    },
                );
                td.reported = true;
            }
            _ => {}
        }
        Self::move_on(endpoint, td, entry);
        Step::Go
    }

    /// Posts the Transfer Event `report` for a TRB with `flags`.
    fn report(&mut self, who: Who, flags: Flags, report: Report) {
        self.post_transfer(who, flags.target, !flags.bei, report);
    }

    /// Posts the Transfer Event `report` to interrupter `target`, a
    /// non-blocking event if `interrupts`.
    fn post_transfer(&mut self, who: Who, target: u16, interrupts: bool, report: Report) {
        self.post_transfer_explaining(who, target, interrupts, report, false);
    }

    /// Posts the Transfer Event `report` as [`Self::post_transfer`] does, as
    /// the event that explains the endpoint's change of state if `explains`.
    /// An endpoint a doorbell restarted shows Running before it posts any
    /// Transfer Event (xHCI §4.8.3).
    fn post_transfer_explaining(
        &mut self,
        who: Who,
        target: u16,
        interrupts: bool,
        report: Report,
        explains: bool,
    ) {
        if let Err(Fault(at)) = self.before_transfer(who.id, who.dci) {
            self.fail(at);
            return;
        }
        let length = ResidualLength::new(report.length.min(ResidualLength::MAX.get()))
            .expect("a length of 24 bits");
        let event = TransferEventTrb::typed()
            .with_trb_pointer(report.pointer)
            .with_trb_transfer_length(length)
            .with_completion_code(report.code.into())
            .with_event_data(report.data)
            .with_endpoint_id(EndpointId::new(who.dci).expect("a Device Context Index"))
            .with_slot_id(who.id);
        let explains = explains.then_some((who.id, who.dci));
        self.post_explaining(target, event.into_trb(), interrupts, explains);
    }

    /// Halts the endpoint on the error `code` of the TRB `entry`, reporting
    /// `residual` bytes of it not moved (xHCI §4.10.2.1).
    fn halt(
        &mut self,
        who: Who,
        endpoint: &mut Endpoint,
        entry: Entry,
        code: CompletionCode,
        residual: u32,
    ) -> Step {
        self.stop_on_error(who, endpoint, entry, code, residual, EpState::Halted)
    }

    /// Stops the endpoint on a TRB Error at `entry`: it goes to the Error state
    /// (xHCI §4.8.3).
    fn trb_error(&mut self, who: Who, endpoint: &mut Endpoint, entry: Entry) -> Step {
        self.stop_on_error(
            who,
            endpoint,
            entry,
            CompletionCode::TrbError,
            0,
            EpState::Error,
        )
    }

    /// Moves the endpoint to `state` and reports the error, which is never a
    /// blocked event (xHCI §4.17.5). The state reaches the Output Endpoint
    /// Context when the controller's knob says.
    fn stop_on_error(
        &mut self,
        who: Who,
        endpoint: &mut Endpoint,
        entry: Entry,
        code: CompletionCode,
        residual: u32,
        state: EpState,
    ) -> Step {
        endpoint.state = state;
        if let Some(stored) = self
            .slot_mut(who.id)
            .and_then(|slot| slot.endpoint(who.dci))
        {
            stored.state = state;
            // Where the endpoint stopped, which a halt stores (xHCI Table
            // 6-10).
            stored.dequeue = endpoint.dequeue;
            stored.cycle = endpoint.cycle;
        }
        let lag = self.lag_of(Change::Error);
        if let Err(Fault(at)) = self.note_change(who.id, who.dci, lag) {
            self.fail(at);
        }
        let flags = Flags::of(entry.trb);
        let report = Report {
            pointer: entry.at,
            length: residual,
            code,
            data: false,
        };
        let explains = lag == Some(Lag::AfterEvent(None));
        self.post_transfer_explaining(who, flags.target, true, report, explains);
        Step::Halt
    }

    /// The device the endpoint's slot has, if it is still there.
    fn device_of(&mut self, id: u8) -> Option<&mut dyn crate::sim::Device> {
        let slot = self.slot(id)?;
        let (port, route) = (slot.port, slot.route);
        self.device_at(port, route)
    }

    /// Handles a device's answer that was not data: the endpoint halts, or the
    /// transaction is tried again at the next turn.
    fn failed(
        &mut self,
        who: Who,
        endpoint: &mut Endpoint,
        entry: Entry,
        response: &Response,
        residual: u32,
    ) -> Step {
        match response {
            Response::Stall => {
                self.halt(who, endpoint, entry, CompletionCode::StallError, residual)
            }
            Response::Error => {
                // A transaction error is tried again until the Error Count runs
                // out (xHCI §4.10.2.7).
                if endpoint.errors > 1 {
                    endpoint.errors -= 1;
                    Step::Bus
                } else {
                    self.halt(
                        who,
                        endpoint,
                        entry,
                        CompletionCode::UsbTransactionError,
                        residual,
                    )
                }
            }
            // The device is not ready: ask again a service interval later.
            Response::Nak | Response::Data(_) => Step::Bus,
        }
    }

    /// The Setup stage of a control transfer (xHCI §4.11.2.2).
    fn setup_stage(
        &mut self,
        who: Who,
        endpoint: &mut Endpoint,
        td: &mut Td,
        entry: Entry,
    ) -> Step {
        let stage = td::setup(entry.trb);
        let packet = stage.setup_packet();
        // SET_ADDRESS is trapped, never sent (xHCI §4.5.4.1, §4.11.2.2).
        let trapped = packet.bm_request_type.into_bits() == 0 && packet.b_request == SET_ADDRESS;
        let transfer = stage.transfer_type();
        if trapped || transfer == TransferType::Reserved {
            return self.trb_error(who, endpoint, entry);
        }
        let deferred = transfer == TransferType::OutDataStage;
        let mut response = Vec::new();
        if !deferred {
            let answer = self
                .device_of(who.id)
                .map_or(Response::Error, |device| device.control(packet, &[]));
            match answer {
                Response::Data(bytes) => response = bytes,
                other => return self.failed(who, endpoint, entry, &other, 0),
            }
        }
        endpoint.control = Control {
            setup: Some(packet),
            deferred,
            response,
            data: Vec::new(),
        };
        endpoint.errors = endpoint.context.dword1.error_count();
        self.pass(who, endpoint, td, entry);
        Step::Bus
    }

    /// The Status stage of a control transfer: a request that waited for its
    /// data is sent to the device now.
    fn status_stage(
        &mut self,
        who: Who,
        endpoint: &mut Endpoint,
        td: &mut Td,
        entry: Entry,
    ) -> Step {
        if endpoint.control.deferred
            && let Some(packet) = endpoint.control.setup
        {
            let data = endpoint.control.data.clone();
            let answer = self
                .device_of(who.id)
                .map_or(Response::Error, |device| device.control(packet, &data));
            if !matches!(answer, Response::Data(_)) {
                return self.failed(who, endpoint, entry, &answer, 0);
            }
        }
        endpoint.control = Control::default();
        endpoint.errors = endpoint.context.dword1.error_count();
        self.pass(who, endpoint, td, entry);
        Step::Bus
    }

    /// The direction of the data of the TD: the Data Stage TRB's, or the
    /// endpoint's.
    fn direction(endpoint: &Endpoint, td: &Td) -> Direction {
        if let Some(first) = td.entries.first()
            && Kind::of(first.trb) == Kind::Data
        {
            return td::data(first.trb).direction();
        }
        match endpoint.context.dword1.endpoint_type() {
            EndpointType::IsochIn
            | EndpointType::BulkIn
            | EndpointType::InterruptIn
            | EndpointType::Control => Direction::In,
            _ => Direction::Out,
        }
    }

    /// The USB address of the endpoint with Device Context Index `dci`.
    fn address(dci: u8, direction: Direction) -> u8 {
        match direction {
            Direction::In => dci / 2 + 0x80,
            Direction::Out => dci / 2,
        }
    }

    /// One packet of the data of a TD (xHCI §4.10.1.1): the transaction, and
    /// the TRBs it completes.
    fn data_packet(
        &mut self,
        who: Who,
        endpoint: &mut Endpoint,
        td: &mut Td,
        entry: Entry,
    ) -> Result<Step, Fault> {
        let buffer = Buffer::of(entry.trb);
        if td.short_next {
            // The Short Packet ended where the TRB before this one did, and
            // belongs to this one (`ShortFill::Following`): no data moves.
            td.short_next = false;
            self.short_packet(who, endpoint, td, entry, buffer.length);
            return Ok(Step::Go);
        }
        let remaining = td.remaining();
        let packet = u32::from(endpoint.context.dword1.max_packet_size().max(1));
        let expected = remaining.min(packet);
        let direction = Self::direction(endpoint, td);
        let spans = Self::spans(td, expected);
        let answer = match direction {
            Direction::Out => {
                let data = self.read_spans(td, &spans)?;
                self.send(who, endpoint, direction, Some(&data), 0)
            }
            Direction::In => self.send(who, endpoint, direction, None, expected),
        };
        let Response::Data(bytes) = answer else {
            let left = buffer.length - td.offset;
            return Ok(self.failed(who, endpoint, entry, &answer, left));
        };
        endpoint.errors = endpoint.context.dword1.error_count();
        // An acknowledged OUT packet moved all it carried.
        let moved = match direction {
            Direction::In => u32::try_from(bytes.len()).expect("a packet"),
            Direction::Out => expected,
        };
        if direction == Direction::In {
            if moved > expected {
                // The device sent more than the TD can hold (xHCI §4.10.2.4).
                let left = buffer.length - td.offset;
                return Ok(self.halt(
                    who,
                    endpoint,
                    entry,
                    CompletionCode::BabbleDetectedError,
                    left,
                ));
            }
            self.write_spans(td, &Self::spans(td, moved), &bytes)?;
        }
        let short = direction == Direction::In && moved < expected;
        self.advance(who, endpoint, td, moved, short);
        Ok(Step::Bus)
    }

    /// Makes the transaction of a data packet: to the device that is the
    /// control endpoint's, or to its pipe. `data` is what an OUT packet sends,
    /// `most` what an IN packet may carry.
    fn send(
        &mut self,
        who: Who,
        endpoint: &mut Endpoint,
        direction: Direction,
        data: Option<&[u8]>,
        most: u32,
    ) -> Response {
        let control = endpoint.context.dword1.endpoint_type() == EndpointType::Control;
        if control {
            // The data stage of a control transfer is not a pipe of its own:
            // the request was answered, or will be, at the other stages.
            if let Some(data) = data {
                endpoint.control.data.extend_from_slice(data);
                return Response::Data(Vec::new());
            }
            let take = usize::try_from(most)
                .expect("a packet")
                .min(endpoint.control.response.len());
            return Response::Data(endpoint.control.response.drain(..take).collect());
        }
        let address = Self::address(who.dci, direction);
        self.device_of(who.id)
            .map_or(Response::Error, |device| match data {
                Some(data) => device.transfer_out(address, data),
                None => device.transfer_in(address, usize::try_from(most).expect("a packet")),
            })
    }

    /// Where `count` bytes from the current position go: the data-moving TRBs
    /// they span, with the offset and the length in each.
    fn spans(td: &Td, count: u32) -> Vec<Span> {
        let mut spans = Vec::new();
        let mut left = count;
        for (index, entry) in td.entries.iter().enumerate().skip(td.index) {
            if left == 0 {
                break;
            }
            if !Kind::of(entry.trb).moves_data() {
                continue;
            }
            let offset = if index == td.index { td.offset } else { 0 };
            let take = Buffer::of(entry.trb)
                .length
                .saturating_sub(offset)
                .min(left);
            if take > 0 {
                spans.push(Span {
                    index,
                    offset,
                    length: take,
                });
                left -= take;
            }
        }
        spans
    }

    /// Reads the bytes `spans` name from the guest.
    fn read_spans(&self, td: &Td, spans: &[Span]) -> Result<Vec<u8>, Fault> {
        let mut data = Vec::new();
        for span in spans {
            let buffer = Buffer::of(td.entries[span.index].trb);
            let mut piece = alloc::vec![0; usize::try_from(span.length).expect("a length")];
            if buffer.immediate {
                let bytes = buffer.pointer.to_le_bytes();
                let from = usize::try_from(span.offset).expect("an offset");
                let to = from + piece.len();
                piece.copy_from_slice(&bytes[from..to]);
            } else {
                let at = Iova::new(buffer.pointer + u64::from(span.offset));
                self.memory.read(at, &mut piece)?;
            }
            data.extend(piece);
        }
        Ok(data)
    }

    /// Writes `bytes` to the places `spans` name in the guest.
    fn write_spans(&self, td: &Td, spans: &[Span], bytes: &[u8]) -> Result<(), Fault> {
        let mut written = 0;
        for span in spans {
            let buffer = Buffer::of(td.entries[span.index].trb);
            let end = written + usize::try_from(span.length).expect("a length");
            if let Some(piece) = bytes.get(written..end) {
                let at = Iova::new(buffer.pointer + u64::from(span.offset));
                self.memory.write(at, piece)?;
            }
            written = end;
        }
        Ok(())
    }

    /// Moves the position of the TD on by `count` bytes that were moved,
    /// passing the TRBs they filled. `short` if the packet was short.
    fn advance(&mut self, who: Who, endpoint: &mut Endpoint, td: &mut Td, count: u32, short: bool) {
        td.edtla += count;
        td.moved += count;
        let mut left = count;
        while let Some(entry) = td.entries.get(td.index).copied() {
            if !Kind::of(entry.trb).moves_data() {
                return;
            }
            let length = Buffer::of(entry.trb).length;
            let take = (length - td.offset).min(left);
            td.offset += take;
            left -= take;
            if short && left == 0 {
                let follows = td.entries[td.index + 1..]
                    .iter()
                    .any(|other| Kind::of(other.trb).moves_data());
                if td.offset == length
                    && follows
                    && self.config.knobs.short_fill == ShortFill::Following
                {
                    // The data ended where this TRB does: it completes, and
                    // the next one gets the Short Packet.
                    td.short_next = true;
                    self.pass(who, endpoint, td, entry);
                } else {
                    self.short_packet(who, endpoint, td, entry, length - td.offset);
                }
                return;
            }
            if td.offset < length {
                return;
            }
            self.pass(who, endpoint, td, entry);
        }
    }

    /// A Short Packet ended the data of the TD at `entry`, leaving `residual`
    /// bytes of it (xHCI §4.10.1.1).
    fn short_packet(
        &mut self,
        who: Who,
        endpoint: &mut Endpoint,
        td: &mut Td,
        entry: Entry,
        residual: u32,
    ) {
        let flags = Flags::of(entry.trb);
        td.short = true;
        if flags.ioc || flags.isp {
            td.reported = true;
            self.report(
                who,
                flags,
                Report {
                    pointer: entry.at,
                    length: residual,
                    code: CompletionCode::ShortPacket,
                    data: false,
                },
            );
        }
        Self::move_on(endpoint, td, entry);
    }

    /// Stops the transfer of endpoint `dci` of slot `id` for a Stop Endpoint
    /// Command, and posts the Transfer Event that says where it stopped (xHCI
    /// §4.6.9, Table 4-2): the TRB in progress, with the bytes of it not moved;
    /// Stopped - Short Packet if a Short Packet ended the data; and for a ring
    /// stopped between TDs, or a TD that moved nothing and `StopStyle` says
    /// the controller reports that way, Stopped - Length Invalid.
    pub(super) fn stop_transfer(&mut self, id: u8, dci: u8) {
        let style = self.config.knobs.stop_untouched;
        let fallback = self.slot(id).map_or(0, |slot| slot.interrupter);
        let Some(endpoint) = self.slot_mut(id).and_then(|slot| slot.endpoint(dci)) else {
            return;
        };
        let td = endpoint.td.take();
        let dequeue = endpoint.dequeue;
        endpoint.clear_transfer();
        endpoint.next = None;
        let current = td
            .as_ref()
            .and_then(|td| td.entries.get(td.index).map(|entry| (td, *entry)));
        let (target, report) = match current {
            None => (
                fallback,
                Report {
                    pointer: dequeue,
                    length: 0,
                    code: CompletionCode::StoppedLengthInvalid,
                    data: false,
                },
            ),
            Some((td, entry)) => {
                let code = if td.short {
                    CompletionCode::StoppedShortPacket
                } else if td.moved == 0 && style == StopStyle::LengthInvalid {
                    CompletionCode::StoppedLengthInvalid
                } else {
                    CompletionCode::Stopped
                };
                let length = if code == CompletionCode::StoppedLengthInvalid
                    || !Kind::of(entry.trb).moves_data()
                {
                    0
                } else {
                    Buffer::of(entry.trb).length.saturating_sub(td.offset)
                };
                (
                    Flags::of(entry.trb).target,
                    Report {
                        pointer: entry.at,
                        length,
                        code,
                        data: false,
                    },
                )
            }
        };
        self.post_transfer(Who { id, dci }, target, true, report);
    }
}

#[cfg(test)]
mod tests;
