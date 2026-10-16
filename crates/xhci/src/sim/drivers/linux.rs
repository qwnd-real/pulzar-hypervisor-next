//! A Linux-style driver, from the xHCI driver's documented behaviour:
//!
//! - rings of 256-TRB segments, grown when a transfer ring fills;
//! - the port is reset, a slot enabled, the device addressed with `BSR` set,
//!   its first eight descriptor bytes read for the control packet size, then
//!   addressed for real;
//! - Configure Endpoint comes before `SET_CONFIGURATION`;
//! - the HID report descriptor is read in probe, and the Resolution Multipliers
//!   are written;
//! - interrupt URBs are resubmitted as each completes;
//! - unlinking stops the endpoint, turns the TDs into No-Ops and moves the
//!   Dequeue Pointer back with Set TR Dequeue Pointer;
//! - a halted endpoint is reset with Reset Endpoint, `CLEAR_FEATURE` and Set TR
//!   Dequeue Pointer;
//! - the command ring is stopped or aborted by `CRCR` and left idle, its
//!   pointer rewritten.

use alloc::{collections::VecDeque, vec::Vec};

use usb::Direction;

use super::ring::Ring;
use crate::{
    DmaSpace, Iova,
    layout::{
        CommandCompletionEventTrb, CommandRingControlWrite, CompletionCode, ContextStride,
        DefaultSpeed, EndpointType, PortSpeedId, PortStatusChangeEventTrb, PortStatusControl,
        StructuralParameters1, StructuralParameters2, TransferEventTrb, TransferType, Trb, TrbView,
        UsbCommand, UsbStatus,
    },
    sim::{
        Width,
        bench::{CONFIG, CRCR, CSC, DCBAAP, EHB, IE, INTE, PORTSC, PR, PRC, RUN, USBCMD, USBSTS},
        driver::DriverApi,
        guest::{self, Input},
        reader::EventReader,
    },
};

/// TRBs in a segment of any ring.
const SEGMENT: u16 = 256;

/// The Device Context Index of the interrupt IN endpoint.
pub(crate) const INTERRUPT: u8 = 3;

/// PORTSC's Port Power bit, which a write must keep set.
const PORT_POWER: u32 = 0x200;

/// Waits are made of steps of this many nanoseconds.
const STEP: u64 = 100_000;

/// Steps a wait lasts at most.
const STEPS: usize = 400;

/// Why a step of a driver script failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Error {
    /// Nothing the driver waited for happened.
    Timeout,
    /// A command or transfer ended with a code other than success.
    Code(CompletionCode),
}

/// An interrupt URB in flight: one Normal TRB.
#[derive(Clone, Copy, Debug)]
struct Urb {
    /// Its TRB.
    trb: Iova,
    /// Its buffer.
    buffer: Iova,
    /// Bytes the buffer holds.
    length: u32,
}

/// A device the driver enumerated.
pub(crate) struct Hid {
    /// Its slot.
    pub(crate) slot: u8,
    /// The root hub port it is on.
    pub(crate) port: u8,
    /// The default control pipe.
    control: Ring,
    /// The interrupt IN pipe.
    interrupt: Ring,
    /// A buffer for control transfers.
    buffer: Iova,
    /// The interrupt URBs in flight, oldest first.
    urbs: VecDeque<Urb>,
    /// Bytes of an interrupt IN packet.
    packet: u16,
    /// The report descriptor the probe read.
    pub(crate) report_descriptor: Vec<u8>,
    /// Whether the interrupt endpoint stalled and was not recovered yet.
    pub(crate) halted: bool,
}

impl Hid {
    /// Segments the interrupt ring has.
    pub(crate) fn interrupt_segments(&self) -> usize {
        self.interrupt.segments()
    }

    /// Interrupt URBs in flight.
    pub(crate) fn in_flight(&self) -> usize {
        self.urbs.len()
    }
}

/// The driver.
pub(crate) struct Linux<A> {
    /// What it reaches the controller by.
    api: A,
    /// How far apart contexts are laid.
    stride: ContextStride,
    /// The Command Ring.
    commands: Ring,
    /// The Event Ring of the Primary Interrupter.
    events: EventReader,
    /// Events taken off the ring that nothing has consumed yet.
    inbox: Vec<Trb>,
    /// The Device Context Base Address Array.
    dcbaa: Iova,
}

impl<A: DriverApi> Linux<A> {
    /// Initializes and starts the controller (xHCI §4.2).
    pub(crate) fn new(mut api: A) -> Result<Self, Error> {
        let layout = api.layout();
        let command = |api: &mut A, value: UsbCommand| {
            api.write(
                layout.operational + USBCMD,
                Width::Dword,
                u64::from(value.into_bits()),
            );
        };
        command(&mut api, UsbCommand::new().with_host_controller_reset(true));
        let mut steps = 0;
        loop {
            let reset = UsbCommand::from_bits(read32(&mut api, layout.operational + USBCMD));
            let status = UsbStatus::from_bits(read32(&mut api, layout.operational + USBSTS));
            if !reset.host_controller_reset() && !status.controller_not_ready() {
                break;
            }
            steps += 1;
            if steps > STEPS {
                return Err(Error::Timeout);
            }
            api.wait(STEP);
        }
        // The capability registers begin the BAR.
        let capability = 0;
        let parameters1 = StructuralParameters1::from_bits(read32(&mut api, capability + 0x04));
        let parameters2 = StructuralParameters2::from_bits(read32(&mut api, capability + 0x08));
        let hcc =
            crate::layout::CapabilityParameters1::from_bits(read32(&mut api, capability + 0x10));
        let stride = if hcc.context_size() {
            ContextStride::Bytes64
        } else {
            ContextStride::Bytes32
        };
        let slots = parameters1.max_device_slots();
        api.write(layout.operational + CONFIG, Width::Dword, u64::from(slots));
        // The Device Context Base Address Array, with the scratchpad buffers
        // in entry 0.
        let dcbaa = api.allocate(8 * (u64::from(slots) + 1), 64);
        let scratchpads = u64::from(parameters2.max_scratchpad_buffers_hi()) * 32
            + u64::from(parameters2.max_scratchpad_buffers_lo());
        if scratchpads > 0 {
            let array = api.allocate(8 * scratchpads, 64);
            for index in 0..scratchpads {
                let page = api.allocate(0x1000, 0x1000);
                api.memory()
                    .write(
                        Iova::new(array.as_u64() + 8 * index),
                        &page.as_u64().to_le_bytes(),
                    )
                    .expect("guest memory");
            }
            api.memory()
                .write(dcbaa, &array.as_u64().to_le_bytes())
                .expect("guest memory");
        }
        api.write(layout.operational + DCBAAP, Width::Qword, dcbaa.as_u64());
        let commands = Ring::new(&mut api, SEGMENT);
        let (start, cycle) = commands.start();
        api.write(
            layout.operational + CRCR,
            Width::Qword,
            start.as_u64() + u64::from(cycle),
        );
        // The Event Ring: ERSTSZ, then ERDP, then ERSTBA, which starts it.
        let table = api.allocate(0x1000, 0x1000);
        let pages = api.allocate(0x4000, 0x1000);
        let events = EventReader::new(api.memory(), table, pages, &[SEGMENT]);
        let interrupter = layout.runtime + 0x20;
        api.write(interrupter + 0x08, Width::Dword, u64::from(events.size()));
        api.write(interrupter + 0x18, Width::Qword, events.start().as_u64());
        api.write(interrupter + 0x10, Width::Qword, events.table().as_u64());
        api.write(interrupter + 0x04, Width::Dword, 160);
        api.write(interrupter, Width::Dword, u64::from(IE));
        api.write(
            layout.operational + USBCMD,
            Width::Dword,
            u64::from(RUN + INTE),
        );
        let mut driver = Self {
            api,
            stride,
            commands,
            events,
            inbox: Vec::new(),
            dcbaa,
        };
        driver.wait_until(|driver| !driver.status().hc_halted())?;
        Ok(driver)
    }

    /// The host the driver reaches the controller by.
    pub(crate) fn api(&self) -> &A {
        &self.api
    }

    /// The host the driver reaches the controller by.
    pub(crate) fn api_mut(&mut self) -> &mut A {
        &mut self.api
    }

    /// USBSTS.
    pub(crate) fn status(&mut self) -> UsbStatus {
        let at = self.api.layout().operational + USBSTS;
        UsbStatus::from_bits(read32(&mut self.api, at))
    }

    /// Waits, a step at a time, until `done`.
    fn wait_until(&mut self, mut done: impl FnMut(&mut Self) -> bool) -> Result<(), Error> {
        for _ in 0..STEPS {
            if done(self) {
                return Ok(());
            }
            self.api.wait(STEP);
        }
        done(self).then_some(()).ok_or(Error::Timeout)
    }

    /// Takes the events that were written off the Event Ring and
    /// acknowledges them (xHCI §4.9.4, §5.5.2.3.3).
    pub(crate) fn poll(&mut self) {
        let events = self.events.read(self.api.memory(), usize::MAX);
        let _ = self.api.interrupts();
        if events.is_empty() {
            return;
        }
        for event in events {
            self.api.took_event(0, event);
            self.inbox.push(event);
        }
        let layout = self.api.layout();
        let desi = u64::try_from(self.events.segment() % 8).expect("three bits");
        self.api.write(
            layout.runtime + 0x20 + 0x18,
            Width::Qword,
            self.events.dequeue().as_u64() + EHB + desi,
        );
    }

    /// Rings the doorbell of `slot` for endpoint `target`.
    fn doorbell(&mut self, slot: u8, target: u8) {
        let at = self.api.layout().doorbells + 4 * u64::from(slot);
        self.api.write(at, Width::Dword, u64::from(target));
    }

    /// Queues `command`, rings the Host Controller doorbell and waits for the
    /// event that completes it.
    pub(crate) fn command(&mut self, command: Trb) -> Result<CommandCompletionEventTrb, Error> {
        let at = self.queue_command(command);
        self.await_command(at)
    }

    /// Queues `command` and rings the doorbell.
    fn queue_command(&mut self, command: Trb) -> Iova {
        self.commands.reserve(&mut self.api, 1);
        let at = self.commands.push(&mut self.api, command);
        self.doorbell(0, 0);
        at
    }

    /// Waits for the Command Completion Event of the command at `at`. The
    /// Command Ring Stopped event is not one: it names where the ring rests,
    /// which is where the next command goes.
    fn await_command(&mut self, at: Iova) -> Result<CommandCompletionEventTrb, Error> {
        let mut found = None;
        self.wait_until(|driver| {
            driver.poll();
            let position = driver.inbox.iter().position(|event| {
                event
                    .view::<CommandCompletionEventTrb>()
                    .is_some_and(|event| {
                        event.completion_code().known() != Some(CompletionCode::CommandRingStopped)
                            && event.command_trb_pointer().iova() == at
                    })
            });
            found = position.map(|position| driver.inbox.remove(position));
            found.is_some()
        })?;
        self.commands.complete(at);
        let event = found
            .and_then(Trb::view::<CommandCompletionEventTrb>)
            .expect("a completion");
        Ok(event)
    }

    /// Runs `command` and requires success.
    fn succeed(&mut self, command: Trb) -> Result<CommandCompletionEventTrb, Error> {
        let event = self.command(command)?;
        match event.completion_code().known() {
            Some(CompletionCode::Success) => Ok(event),
            other => Err(Error::Code(other.unwrap_or(CompletionCode::TrbError))),
        }
    }

    /// Writes PORTSC of `port` with change bits to clear.
    fn port_control(&mut self, port: u8, value: u32) {
        let at = self.api.layout().operational + PORTSC + 0x10 * (u64::from(port) - 1);
        self.api.write(at, Width::Dword, u64::from(value));
    }

    /// PORTSC of `port`.
    fn port_status(&mut self, port: u8) -> PortStatusControl {
        let at = self.api.layout().operational + PORTSC + 0x10 * (u64::from(port) - 1);
        PortStatusControl::from_bits(read32(&mut self.api, at))
    }

    /// Brings up the device on `port`: reset, address, read its descriptors,
    /// configure it and learn how it reports (probe).
    pub(crate) fn enumerate(&mut self, port: u8) -> Result<Hid, Error> {
        self.wait_until(|driver| {
            driver.poll();
            driver.inbox.iter().any(|event| {
                event
                    .view::<PortStatusChangeEventTrb>()
                    .is_some_and(|event| event.port_id() == port)
            })
        })?;
        self.inbox
            .retain(|event| event.view::<PortStatusChangeEventTrb>().is_none());
        self.port_control(port, PORT_POWER + CSC);
        if !self.port_status(port).port_enabled() {
            self.port_control(port, PORT_POWER + PR);
            self.wait_until(|driver| driver.port_status(port).port_reset_change())?;
            self.port_control(port, PORT_POWER + PRC);
        }
        let speed = self.port_status(port).port_speed();
        let slot = self.succeed(guest::enable_slot())?.slot_id();
        let output = self.api.allocate(32 * self.stride.bytes(), 64);
        self.api
            .memory()
            .write(
                Iova::new(self.dcbaa.as_u64() + 8 * u64::from(slot)),
                &output.as_u64().to_le_bytes(),
            )
            .expect("guest memory");
        let control = Ring::new(&mut self.api, SEGMENT);
        let buffer = self.api.allocate(0x1000, 0x1000);
        let mut hid = Hid {
            slot,
            port,
            control,
            interrupt: Ring::new(&mut self.api, SEGMENT),
            buffer,
            urbs: VecDeque::new(),
            packet: 0,
            report_descriptor: Vec::new(),
            halted: false,
        };
        // Full and low speed devices start with eight bytes, high speed with
        // 64 and SuperSpeed with 512; the first eight bytes of the device
        // descriptor say what the packet size is.
        let initial = match speed.default_speed() {
            Some(DefaultSpeed::HighSpeed) => 64,
            Some(
                DefaultSpeed::SuperSpeedGen1x1
                | DefaultSpeed::SuperSpeedPlusGen2x1
                | DefaultSpeed::SuperSpeedPlusGen1x2
                | DefaultSpeed::SuperSpeedPlusGen2x2,
            ) => 512,
            _ => 8,
        };
        let input = self.address_input(&hid, speed, initial);
        self.succeed(guest::address_device(slot, input, true))?;
        let head = self.control(&mut hid, 0x80, 6, 0x0100, 0, 8, &[])?;
        let packet = u16::from(head.get(7).copied().unwrap_or(8));
        if packet != initial {
            let input = self.address_input(&hid, speed, packet);
            self.succeed(guest::evaluate_context(slot, input))?;
        }
        let input = self.address_input(&hid, speed, packet);
        self.succeed(guest::address_device(slot, input, false))?;
        self.control(&mut hid, 0x80, 6, 0x0100, 0, 18, &[])?;
        let header = self.control(&mut hid, 0x80, 6, 0x0200, 0, 9, &[])?;
        let total = u16::from_le_bytes([header[2], header[3]]);
        let configuration = self.control(&mut hid, 0x80, 6, 0x0200, 0, total, &[])?;
        let endpoint = Self::interrupt_endpoint(&configuration).ok_or(Error::Timeout)?;
        hid.packet = endpoint.0;
        self.configure(&mut hid, speed, endpoint)?;
        self.control(&mut hid, 0x00, 9, 1, 0, 0, &[])?;
        // Probe: the report descriptor, an idle rate of zero, and the
        // Resolution Multipliers, which are written to their maximum.
        let report = Self::report_length(&configuration).ok_or(Error::Timeout)?;
        hid.report_descriptor = self.control(&mut hid, 0x81, 6, 0x2200, 0, report, &[])?;
        self.control(&mut hid, 0x21, 0x0A, 0, 0, 0, &[])?;
        let multipliers = self.control(&mut hid, 0xA1, 1, 0x0300, 0, 2, &[])?;
        let wanted: Vec<u8> = multipliers.iter().map(|_| 1).collect();
        self.control(&mut hid, 0x21, 9, 0x0300, 0, 2, &wanted)?;
        Ok(hid)
    }

    /// An Input Context that adds the slot and the default control endpoint.
    fn address_input(&mut self, hid: &Hid, speed: PortSpeedId, packet: u16) -> Iova {
        // The ring starts where the driver has got to: the first transfer may
        // have run before the device is addressed for real.
        let (ring, cycle) = hid.control.enqueue();
        let mut slot = guest::slot_context(hid.port, 0, 1, 0);
        slot.dword0 = slot.dword0.with_speed(speed);
        let input = Input::address(
            slot,
            guest::endpoint_context(EndpointType::Control, ring, cycle, packet, 0),
        );
        let at = self.api.allocate(0x1000, 0x1000);
        input.write(self.api.memory(), self.stride, at);
        at
    }

    /// The packet size, address and interval of the first interrupt IN
    /// endpoint a configuration descriptor holds.
    fn interrupt_endpoint(configuration: &[u8]) -> Option<(u16, u8, u8)> {
        let mut rest = configuration;
        while let [length, kind, ..] = rest {
            let length = usize::from(*length);
            if length < 2 || length > rest.len() {
                return None;
            }
            if *kind == 5 && length >= 7 && rest[3] == 3 && rest[2] >= 0x80 {
                return Some((u16::from_le_bytes([rest[4], rest[5]]), rest[2], rest[6]));
            }
            rest = &rest[length..];
        }
        None
    }

    /// The length of the report descriptor a configuration's HID descriptor
    /// names.
    fn report_length(configuration: &[u8]) -> Option<u16> {
        let mut rest = configuration;
        while let [length, kind, ..] = rest {
            let length = usize::from(*length);
            if length < 2 || length > rest.len() {
                return None;
            }
            if *kind == 0x21 && length >= 9 {
                return Some(u16::from_le_bytes([rest[7], rest[8]]));
            }
            rest = &rest[length..];
        }
        None
    }

    /// Adds the interrupt IN endpoint with Configure Endpoint, before the
    /// device is set to its configuration.
    fn configure(
        &mut self,
        hid: &mut Hid,
        speed: PortSpeedId,
        endpoint: (u16, u8, u8),
    ) -> Result<(), Error> {
        let (packet, _address, b_interval) = endpoint;
        // A full or low speed interval is in frames: eight microframes each,
        // as a power of two between 2^3 and 2^10 (xHCI §6.2.3.6).
        let interval = match speed.default_speed() {
            Some(DefaultSpeed::FullSpeed | DefaultSpeed::LowSpeed) => {
                let microframes = u32::from(b_interval.max(1)) * 8;
                u8::try_from(microframes.ilog2())
                    .expect("a small exponent")
                    .clamp(3, 10)
            }
            _ => b_interval.saturating_sub(1),
        };
        let (ring, cycle) = hid.interrupt.start();
        let mut slot = guest::slot_context(hid.port, 0, INTERRUPT, 0);
        slot.dword0 = slot.dword0.with_speed(speed);
        let input = Input {
            add: alloc::vec![0, INTERRUPT],
            drop: Vec::new(),
            slot,
            endpoints: alloc::vec![(
                INTERRUPT,
                guest::endpoint_context(EndpointType::InterruptIn, ring, cycle, packet, interval)
            )],
        };
        let at = self.api.allocate(0x1000, 0x1000);
        input.write(self.api.memory(), self.stride, at);
        self.succeed(guest::configure_endpoint(hid.slot, at, false))?;
        Ok(())
    }

    /// Takes the Transfer Events of endpoint `target` of `slot` out of the
    /// inbox.
    fn take_transfers(&mut self, slot: u8, target: u8) -> Vec<TransferEventTrb> {
        let mut taken = Vec::new();
        self.inbox.retain(|event| {
            let transfer = event
                .view::<TransferEventTrb>()
                .filter(|event| event.slot_id() == slot && event.endpoint_id().get() == target);
            taken.extend(transfer);
            transfer.is_none()
        });
        taken
    }

    /// A control transfer on the default pipe of `hid` (xHCI §4.11.2.2):
    /// `out` is the data an OUT request sends; the result is the data an IN
    /// request got.
    #[expect(clippy::too_many_arguments, reason = "the fields of a setup packet")]
    pub(crate) fn control(
        &mut self,
        hid: &mut Hid,
        kind: u8,
        request: u8,
        value: u16,
        index: u16,
        length: u16,
        out: &[u8],
    ) -> Result<Vec<u8>, Error> {
        let reads = kind >= 0x80;
        let transfer = match (length, reads) {
            (0, _) => TransferType::NoDataStage,
            (_, true) => TransferType::InDataStage,
            (_, false) => TransferType::OutDataStage,
        };
        if !reads && !out.is_empty() {
            self.api
                .memory()
                .write(hid.buffer, out)
                .expect("guest memory");
        }
        hid.control.reserve(&mut self.api, 3);
        let api = &mut self.api;
        hid.control.push(
            api,
            guest::setup(kind, request, value, index, length, transfer).into_trb(),
        );
        let data = (length > 0).then(|| {
            let direction = if reads { Direction::In } else { Direction::Out };
            let stage = guest::data(hid.buffer.as_u64(), u32::from(length), direction)
                .with_interrupt_on_short_packet(true);
            hid.control.push(api, stage.into_trb())
        });
        let direction = if length > 0 && reads {
            Direction::Out
        } else {
            Direction::In
        };
        let status = hid.control.push(
            api,
            guest::status(direction)
                .with_interrupt_on_completion(true)
                .into_trb(),
        );
        self.doorbell(hid.slot, 1);
        let mut seen = Vec::new();
        self.wait_until(|driver| {
            driver.poll();
            seen.extend(driver.take_transfers(hid.slot, 1));
            seen.iter().any(|event| {
                let code = event.completion_code().known();
                (event.trb_pointer() == status.as_u64() && code == Some(CompletionCode::Success))
                    || !matches!(
                        code,
                        Some(CompletionCode::Success | CompletionCode::ShortPacket)
                    )
            })
        })?;
        hid.control.complete(status);
        if let Some(bad) = seen
            .iter()
            .find_map(|event| match event.completion_code().known() {
                Some(CompletionCode::Success | CompletionCode::ShortPacket) => None,
                other => Some(other.unwrap_or(CompletionCode::TrbError)),
            })
        {
            return Err(Error::Code(bad));
        }
        if !reads || length == 0 {
            return Ok(Vec::new());
        }
        // A short data stage says how much was left (ISP).
        let residual = seen
            .iter()
            .find(|event| Some(event.trb_pointer()) == data.map(Iova::as_u64))
            .map_or(0, |event| event.trb_transfer_length().get());
        let actual = usize::from(length) - usize::try_from(residual).expect("a length");
        let mut bytes = alloc::vec![0; actual];
        self.api
            .memory()
            .read(hid.buffer, &mut bytes)
            .expect("guest memory");
        self.api.read_buffer(hid.buffer, &bytes);
        Ok(bytes)
    }

    /// Submits an interrupt URB: one Normal TRB with IOC and ISP.
    pub(crate) fn submit(&mut self, hid: &mut Hid) {
        let buffer = self.api.allocate(u64::from(hid.packet), 64);
        let length = u32::from(hid.packet);
        hid.interrupt.reserve(&mut self.api, 1);
        let trb = hid.interrupt.push(
            &mut self.api,
            guest::normal(buffer.as_u64(), length)
                .with_interrupt_on_completion(true)
                .with_interrupt_on_short_packet(true)
                .into_trb(),
        );
        hid.urbs.push_back(Urb {
            trb,
            buffer,
            length,
        });
        self.doorbell(hid.slot, INTERRUPT);
    }

    /// Takes the interrupt reports that arrived, resubmitting each URB that
    /// completed. A stall is noted in [`Hid::halted`].
    pub(crate) fn reports(&mut self, hid: &mut Hid) -> Vec<Vec<u8>> {
        self.poll();
        let mut reports = Vec::new();
        for event in self.take_transfers(hid.slot, INTERRUPT) {
            let Some(urb) = hid.urbs.front().copied() else {
                continue;
            };
            if event.trb_pointer() != urb.trb.as_u64() {
                continue;
            }
            match event.completion_code().known() {
                Some(CompletionCode::Success | CompletionCode::ShortPacket) => {
                    let actual = urb.length - event.trb_transfer_length().get();
                    let mut bytes = alloc::vec![0; usize::try_from(actual).expect("a length")];
                    self.api
                        .memory()
                        .read(urb.buffer, &mut bytes)
                        .expect("guest memory");
                    self.api.read_buffer(urb.buffer, &bytes);
                    reports.push(bytes);
                    hid.urbs.pop_front();
                    hid.interrupt.complete(urb.trb);
                    self.submit(hid);
                }
                Some(CompletionCode::StallError) => hid.halted = true,
                _ => {}
            }
        }
        reports
    }

    /// Unlinks every interrupt URB in flight (xHCI §4.6.9, §4.6.10): stops
    /// the endpoint, turns the TDs into No-Ops and moves the Dequeue Pointer
    /// back to the first of them. Returns how many were unlinked.
    pub(crate) fn unlink_all(&mut self, hid: &mut Hid) -> Result<usize, Error> {
        let stopped = self.command(guest::stop_endpoint(hid.slot, INTERRUPT))?;
        // TDs that completed before the endpoint stopped are given back first.
        let _ = self.reports(hid);
        if stopped.completion_code().known() != Some(CompletionCode::Success) {
            return Err(Error::Code(
                stopped
                    .completion_code()
                    .known()
                    .unwrap_or(CompletionCode::TrbError),
            ));
        }
        let urbs: Vec<Urb> = hid.urbs.drain(..).collect();
        let Some(first) = urbs.first().copied() else {
            self.doorbell(hid.slot, INTERRUPT);
            return Ok(0);
        };
        let cycle = self
            .api
            .memory()
            .read_trb(first.trb)
            .expect("ring memory")
            .cycle_bit();
        for urb in &urbs {
            let original = self.api.memory().read_trb(urb.trb).expect("ring memory");
            self.api
                .memory()
                .publish_trb(
                    urb.trb,
                    guest::transfer_no_op()
                        .into_trb()
                        .with_cycle_bit(original.cycle_bit()),
                )
                .expect("ring memory");
        }
        self.succeed(guest::set_tr_dequeue_pointer(
            hid.slot, INTERRUPT, first.trb, cycle,
        ))?;
        self.doorbell(hid.slot, INTERRUPT);
        Ok(urbs.len())
    }

    /// Recovers a stalled interrupt endpoint: Reset Endpoint, `CLEAR_FEATURE`
    /// of the halt, and Set TR Dequeue Pointer past the TD that stalled.
    pub(crate) fn recover(&mut self, hid: &mut Hid) -> Result<(), Error> {
        self.succeed(guest::reset_endpoint(hid.slot, INTERRUPT, false))?;
        self.control(hid, 0x02, 1, 0, 0x81, 0, &[])?;
        let stalled = hid.urbs.pop_front().ok_or(Error::Timeout)?;
        let (next, cycle) = match hid.urbs.front() {
            Some(urb) => (
                urb.trb,
                self.api
                    .memory()
                    .read_trb(urb.trb)
                    .expect("ring memory")
                    .cycle_bit(),
            ),
            None => hid.interrupt.enqueue(),
        };
        self.succeed(guest::set_tr_dequeue_pointer(
            hid.slot, INTERRUPT, next, cycle,
        ))?;
        hid.interrupt.complete(stalled.trb);
        hid.halted = false;
        self.submit(hid);
        Ok(())
    }

    /// Stops (`CS`) or aborts (`CA`) the command ring while a No-Op command is
    /// in execution, waits for it to stop and rewrites `CRCR` with where it
    /// stopped, leaving the ring idle. Returns the codes of the events the
    /// command ring produced.
    pub(crate) fn stop_commands(&mut self, abort: bool) -> Result<Vec<CompletionCode>, Error> {
        let command = self.queue_command(guest::no_op());
        let layout = self.api.layout();
        let request = CommandRingControlWrite::new();
        let request = if abort {
            request.with_command_abort(true)
        } else {
            request.with_command_stop(true)
        };
        self.api
            .write(layout.operational + CRCR, Width::Qword, request.into_bits());
        let mut codes = Vec::new();
        let mut stopped = None;
        self.wait_until(|driver| {
            driver.poll();
            let mut events = Vec::new();
            driver.inbox.retain(|event| {
                let completion = event.view::<CommandCompletionEventTrb>();
                events.extend(completion);
                completion.is_none()
            });
            for event in events {
                let code = event
                    .completion_code()
                    .known()
                    .unwrap_or(CompletionCode::TrbError);
                codes.push(code);
                if code == CompletionCode::CommandRingStopped {
                    stopped = Some(event.command_trb_pointer().iova());
                }
            }
            stopped.is_some()
        })?;
        let stopped = stopped.expect("the ring stopped");
        self.commands.complete(command);
        // CRCR is written again with where the ring stopped and the cycle
        // state there, and the ring is left idle until the next command.
        let (enqueue, producer) = self.commands.enqueue();
        let cycle = if stopped == enqueue {
            producer
        } else {
            self.api
                .memory()
                .read_trb(stopped)
                .expect("ring memory")
                .cycle_bit()
        };
        self.api.write(
            layout.operational + CRCR,
            Width::Qword,
            stopped.as_u64() + u64::from(cycle),
        );
        Ok(codes)
    }

    /// Stops the controller and resets it (xHCI §4.2): the driver is left to be
    /// started again.
    pub(crate) fn shutdown(mut self) -> Result<A, Error> {
        let layout = self.api.layout();
        self.api.write(layout.operational + USBCMD, Width::Dword, 0);
        self.wait_until(|driver| driver.status().hc_halted())?;
        Ok(self.api)
    }
}

/// Reads a Dword.
fn read32(api: &mut impl DriverApi, offset: u64) -> u32 {
    u32::try_from(api.read(offset, Width::Dword)).expect("a Dword")
}
