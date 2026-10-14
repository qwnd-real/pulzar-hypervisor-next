//! A controller on a bench, driven through its registers as a driver drives
//! one, for the tests of the simulator.

use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    vec::Vec,
};
use std::{
    cell::RefCell,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use usb::{SetupPacket, Speed};

use super::{
    Device, EventReader, Mmio, SimConfig, Width,
    context::load,
    device::Response,
    guest::{self, Input},
    hc::SimHc,
    producer::Producer,
};
use crate::{
    DmaSpace, Iova,
    iova::TestMemory,
    layout::{
        CommandCompletionEventTrb, CompletionCode, DeviceContext, EndpointContext, EndpointType,
        InterrupterModeration, PortStatusChangeEventTrb, PortStatusControl, SlotContext,
        TransferEventTrb, Trb, TrbType, TrbView, UsbStatus,
    },
};

/// USBCMD.
pub(super) const USBCMD: u64 = 0x00;
/// USBSTS.
pub(super) const USBSTS: u64 = 0x04;
/// CRCR.
pub(super) const CRCR: u64 = 0x18;
/// DCBAAP.
pub(super) const DCBAAP: u64 = 0x30;
/// CONFIG.
pub(super) const CONFIG: u64 = 0x38;
/// PORTSC of port 1.
pub(super) const PORTSC: u64 = 0x400;
/// PORTSC's Port Reset bit.
pub(super) const PR: u32 = 0b1_0000;
/// PORTSC's Connect Status Change bit.
pub(super) const CSC: u32 = 0x2_0000;
/// PORTSC's Port Reset Change bit.
pub(super) const PRC: u32 = 0x20_0000;
/// PORTSC's Port Enabled/Disabled bit.
pub(super) const PED: u32 = 0b10;
/// USBCMD's Run/Stop bit.
pub(super) const RUN: u32 = 1;
/// USBCMD's Interrupter Enable bit.
pub(super) const INTE: u32 = 0b100;
/// IMAN's Interrupt Enable bit.
pub(super) const IE: u32 = 0b10;
/// ERDP's Event Handler Busy bit.
pub(super) const EHB: u64 = 0b1000;
/// USBCMD's Host Controller Reset bit.
pub(super) const HCRST: u32 = 0b10;
/// USBCMD's Light Host Controller Reset bit.
pub(super) const LHCRST: u32 = 0x80;
/// USBCMD's Controller Save State bit.
pub(super) const CSS: u32 = 0x100;
/// USBCMD's Controller Restore State bit.
pub(super) const CRS: u32 = 0x200;

/// An OUT transaction a device got: the endpoint address and the data.
pub(super) type Sent = (u8, Vec<u8>);

/// A device that counts the resets it is given.
pub(super) struct Stub {
    /// Its speed.
    pub(super) speed: Speed,
    /// The resets so far.
    pub(super) resets: Arc<AtomicUsize>,
}

impl Device for Stub {
    fn speed(&self) -> Speed {
        self.speed
    }

    fn reset(&mut self) {
        self.resets.fetch_add(1, Ordering::SeqCst);
    }

    fn control(&mut self, _setup: SetupPacket, _data: &[u8]) -> Response {
        Response::Data(Vec::new())
    }
}

/// What a test sees of a device it hands to the controller.
#[derive(Clone, Default)]
pub(super) struct Probe {
    /// The resets so far.
    pub(super) resets: Arc<AtomicUsize>,
    /// The control requests so far, as bRequest and wValue.
    pub(super) requests: Arc<Mutex<Vec<(u8, u16)>>>,
    /// The answers to the next control requests; once they are spent, every
    /// request succeeds with no data.
    pub(super) script: Arc<Mutex<VecDeque<Response>>>,
    /// The data the control requests carried to the device.
    pub(super) control_data: Arc<Mutex<Vec<Vec<u8>>>>,
    /// The answers to the next IN transactions; once they are spent the device
    /// has nothing to send and NAKs.
    pub(super) inbound: Arc<Mutex<VecDeque<Response>>>,
    /// The IN transactions so far.
    pub(super) polls: Arc<AtomicUsize>,
    /// The OUT transactions so far, as endpoint address and data.
    pub(super) outbound: Arc<Mutex<Vec<Sent>>>,
    /// The answers to the next OUT transactions; once they are spent every one
    /// is acknowledged.
    pub(super) replies: Arc<Mutex<VecDeque<Response>>>,
}

/// A device that records the control requests it gets and answers as a
/// [`Probe`] says.
struct Scripted {
    /// Its speed.
    speed: Speed,
    /// What the test sees.
    probe: Probe,
}

impl Device for Scripted {
    fn speed(&self) -> Speed {
        self.speed
    }

    fn reset(&mut self) {
        self.probe.resets.fetch_add(1, Ordering::SeqCst);
    }

    fn control(&mut self, setup: SetupPacket, data: &[u8]) -> Response {
        let request = (setup.b_request, setup.w_value.get());
        self.probe.requests.lock().expect("the probe").push(request);
        if !data.is_empty() {
            self.probe
                .control_data
                .lock()
                .expect("the probe")
                .push(data.to_vec());
        }
        let answer = self.probe.script.lock().expect("the probe").pop_front();
        answer.unwrap_or(Response::Data(Vec::new()))
    }

    fn transfer_in(&mut self, _endpoint: u8, _max: usize) -> Response {
        self.probe.polls.fetch_add(1, Ordering::SeqCst);
        let answer = self.probe.inbound.lock().expect("the probe").pop_front();
        answer.unwrap_or(Response::Nak)
    }

    fn transfer_out(&mut self, endpoint: u8, data: &[u8]) -> Response {
        self.probe
            .outbound
            .lock()
            .expect("the probe")
            .push((endpoint, data.to_vec()));
        let answer = self.probe.replies.lock().expect("the probe").pop_front();
        answer.unwrap_or(Response::Data(Vec::new()))
    }
}

/// A device of `speed` that answers control requests as its [`Probe`] says.
pub(super) fn scripted(speed: Speed) -> (Box<dyn Device>, Probe) {
    let probe = Probe::default();
    let device = Scripted {
        speed,
        probe: probe.clone(),
    };
    (Box::new(device), probe)
}

/// A TRB of any layout, or a bare one.
pub(super) trait AsTrb {
    /// The TRB.
    fn into_any(self) -> Trb;
}

impl<T: TrbView> AsTrb for T {
    fn into_any(self) -> Trb {
        self.into_trb()
    }
}

impl AsTrb for Trb {
    fn into_any(self) -> Trb {
        self
    }
}

/// A stub of `speed`, and the count of its resets.
pub(super) fn stub(speed: Speed) -> (Box<dyn Device>, Arc<AtomicUsize>) {
    let resets = Arc::new(AtomicUsize::new(0));
    let device = Stub {
        speed,
        resets: Arc::clone(&resets),
    };
    (Box::new(device), resets)
}

/// A controller that is ready, and the offsets of its register sets.
pub(super) struct Bench {
    /// The controller.
    pub(super) hc: SimHc,
    /// Where the operational registers are.
    pub(super) operational: u64,
    /// Where the runtime registers are.
    pub(super) runtime: u64,
    /// Where the doorbells are.
    pub(super) doorbells: u64,
    /// Guest memory.
    pub(super) memory: Arc<TestMemory>,
    /// The Event Rings set up, by interrupter.
    pub(super) readers: RefCell<Vec<Option<EventReader>>>,
    /// The Command Ring, once set up.
    pub(super) commands: RefCell<Option<Producer>>,
    /// The Transfer Rings set up, by slot and Device Context Index.
    pub(super) rings: RefCell<BTreeMap<(u8, u8), Producer>>,
    /// Where the next Input Context goes.
    pub(super) inputs: RefCell<u64>,
    /// Where the next data buffer goes.
    pub(super) buffers: RefCell<u64>,
    /// How the controller lays out its contexts.
    pub(super) stride: crate::layout::ContextStride,
}

/// Where the Device Context Base Address Array is.
const DCBAA: u64 = 0x20_0000;
/// Where the Input Contexts are, a page each.
const INPUTS: u64 = 0x28_0000;
/// Where the data buffers are, a page each.
const BUFFERS: u64 = 0x80_0000;
/// Where the Output Device Contexts are, a page each.
const OUTPUTS: u64 = 0x40_0000;
/// Where the Command Ring is.
const COMMANDS: u64 = 0x50_0000;
/// Where the Transfer Rings are, 128 KiB each.
const RINGS: u64 = 0x100_0000;

impl Bench {
    /// A controller with `config`, advanced until it is ready.
    pub(super) fn new(config: &SimConfig) -> Self {
        let memory = Arc::new(TestMemory::new());
        let bench = Self {
            operational: u64::from(config.capability_length),
            runtime: u64::from(config.runtime_offset),
            doorbells: u64::from(config.doorbell_offset),
            hc: SimHc::new(config.clone(), Arc::clone(&memory)),
            memory,
            readers: RefCell::new(Vec::new()),
            commands: RefCell::new(None),
            rings: RefCell::new(BTreeMap::new()),
            inputs: RefCell::new(INPUTS),
            buffers: RefCell::new(BUFFERS),
            stride: config.context_stride,
        };
        bench.hc.advance(config.power_on);
        bench
    }

    /// A ready controller with an Event Ring of one segment of 16 TRBs on
    /// its Primary Interrupter.
    pub(super) fn with_events() -> Self {
        let bench = Self::standard();
        bench.ring_up(0, &[16]);
        bench
    }

    /// Sets up an Event Ring of segments of `sizes` TRBs for interrupter
    /// `index` as a driver does: ERSTSZ, ERDP, then ERSTBA.
    pub(super) fn ring_up(&self, index: u16, sizes: &[u16]) {
        let base = 0x100_0000 + u64::from(index) * 0x10_0000;
        let reader = EventReader::new(
            &self.memory,
            Iova::new(base),
            Iova::new(base + 0x1000),
            sizes,
        );
        self.set_rt(index, 0x08, u64::from(reader.size()));
        self.set_rt64(index, 0x18, reader.start().as_u64());
        self.set_rt64(index, 0x10, reader.table().as_u64());
        let mut readers = self.readers.borrow_mut();
        let len = readers.len().max(usize::from(index) + 1);
        readers.resize_with(len, || None);
        readers[usize::from(index)] = Some(reader);
    }

    /// Writes the Dword at `offset` of interrupter `index`'s register set.
    pub(super) fn set_rt(&self, index: u16, offset: u64, value: u64) {
        let at = self.runtime + 0x20 + u64::from(index) * 0x20 + offset;
        self.hc.write(at, Width::Dword, value);
    }

    /// Writes the Qword at `offset` of interrupter `index`'s register set.
    pub(super) fn set_rt64(&self, index: u16, offset: u64, value: u64) {
        let at = self.runtime + 0x20 + u64::from(index) * 0x20 + offset;
        self.hc.write(at, Width::Qword, value);
    }

    /// IMODC of interrupter `index`.
    pub(super) fn counter(&self, index: u16) -> u16 {
        InterrupterModeration::from_bits(self.get_rt(index, 0x04)).interrupt_moderation_counter()
    }

    /// Writes IMOD of interrupter `index`.
    pub(super) fn set_moderation(&self, index: u16, interval: u16, counter: u16) {
        let moderation = InterrupterModeration::new()
            .with_interrupt_moderation_interval(interval)
            .with_interrupt_moderation_counter(counter);
        self.set_rt(index, 0x04, u64::from(moderation.into_bits()));
    }

    /// Reads the Dword at `offset` of interrupter `index`'s register set.
    pub(super) fn get_rt(&self, index: u16, offset: u64) -> u32 {
        let at = self.runtime + 0x20 + u64::from(index) * 0x20 + offset;
        u32::try_from(self.hc.read(at, Width::Dword)).expect("a Dword")
    }

    /// Reads at most `most` of the events on interrupter `index`'s ring that
    /// were written and not read yet.
    pub(super) fn read(&self, index: u16, most: usize) -> Vec<Trb> {
        let mut readers = self.readers.borrow_mut();
        let reader = readers[usize::from(index)].as_mut().expect("a ring set up");
        reader.read(&*self.memory, most)
    }

    /// Writes ERDP behind the events read, clearing EHB, as a driver does.
    pub(super) fn acknowledge(&self, index: u16) {
        let readers = self.readers.borrow();
        let reader = readers[usize::from(index)].as_ref().expect("a ring set up");
        // DESI is the low bits of the index of the segment being read.
        let desi = u64::try_from(reader.segment() % 8).expect("three bits");
        self.set_rt64(index, 0x18, reader.dequeue().as_u64() + EHB + desi);
    }

    /// Reads every event on interrupter `index`'s ring that was written and
    /// not read yet, and acknowledges them.
    pub(super) fn drain(&self, index: u16) -> Vec<Trb> {
        let events = self.read(index, usize::MAX);
        if !events.is_empty() {
            self.acknowledge(index);
        }
        events
    }

    /// The first TRB of interrupter `index`'s ring.
    pub(super) fn first_trb(&self, index: u16) -> Trb {
        let start = self.readers.borrow()[usize::from(index)]
            .as_ref()
            .expect("a ring set up")
            .start();
        self.memory.read_trb(start).expect("event ring memory")
    }

    /// Adds a segment of `trbs` TRBs to interrupter `index`'s ring, as
    /// xHCI §4.9.4.1 says, unless the reader may not yet.
    pub(super) fn grow(&self, index: u16, trbs: u16) -> bool {
        let size = {
            let mut readers = self.readers.borrow_mut();
            let reader = readers[usize::from(index)].as_mut().expect("a ring set up");
            reader.grow(&self.memory, trbs)
        };
        size.inspect(|&size| self.set_rt(index, 0x08, u64::from(size)))
            .is_some()
    }

    /// Removes the last segment from interrupter `index`'s ring, as xHCI
    /// §4.9.4.2 says, unless the reader may not yet.
    pub(super) fn shrink(&self, index: u16) -> bool {
        let size = {
            let mut readers = self.readers.borrow_mut();
            let reader = readers[usize::from(index)].as_mut().expect("a ring set up");
            reader.shrink()
        };
        size.inspect(|&size| self.set_rt(index, 0x08, u64::from(size)))
            .is_some()
    }

    /// Sets IE of interrupter `index`.
    pub(super) fn enable_interrupter(&self, index: u16) {
        self.set_rt(index, 0x00, u64::from(IE));
    }

    /// Sets Run/Stop and INTE: the controller runs and may interrupt.
    pub(super) fn run_with_interrupts(&self) {
        self.set_op(USBCMD, RUN + INTE);
    }

    /// Programs the controller for commands as a driver does (xHCI §4.2), and
    /// starts it: an Event Ring of 64 TRBs, the Device Context Base Address
    /// Array, every slot, and a Command Ring of 64 TRBs.
    pub(super) fn start(&self) {
        self.prepare();
        self.run();
    }

    /// Programs the controller as [`Bench::start`] does, without running it.
    pub(super) fn prepare(&self) {
        self.ring_up(0, &[64]);
        self.memory.ram(Iova::new(DCBAA), 0x1000);
        self.hc
            .write(self.operational + DCBAAP, Width::Qword, DCBAA);
        self.set_op(CONFIG, u32::from(self.hc.config().max_slots));
        let ring = Producer::new(&self.memory, Iova::new(COMMANDS), &[64]);
        let (start, cycle) = ring.start();
        self.hc.write(
            self.operational + CRCR,
            Width::Qword,
            start.as_u64() + u64::from(cycle),
        );
        *self.commands.borrow_mut() = Some(ring);
    }

    /// Puts `command` on the Command Ring and rings the doorbell. Returns
    /// where it went.
    pub(super) fn submit(&self, command: Trb) -> Iova {
        let at = self
            .commands
            .borrow_mut()
            .as_mut()
            .expect("a Command Ring")
            .push(&*self.memory, command);
        self.hc.write(self.doorbells, Width::Dword, 0);
        at
    }

    /// Lets 5 ms pass, long enough for any command the bench submits, and
    /// returns the events that arrived.
    pub(super) fn settle(&self) -> Vec<Trb> {
        self.hc.advance(5_000_000);
        self.drain(0)
    }

    /// Runs `command` and returns the one Command Completion Event it
    /// produced, checking that it is for this command.
    pub(super) fn command(&self, command: Trb) -> CommandCompletionEventTrb {
        let at = self.submit(command);
        let events = self.settle();
        let [event] = events.as_slice() else {
            panic!("one event for a command, not {events:?}");
        };
        let event = event
            .view::<CommandCompletionEventTrb>()
            .expect("a Command Completion Event");
        assert_eq!(event.command_trb_pointer().iova(), at);
        event
    }

    /// Where the Output Device Context of slot `slot` is.
    pub(super) fn output(slot: u8) -> Iova {
        Iova::new(OUTPUTS + u64::from(slot) * 0x1000)
    }

    /// Runs an Enable Slot Command, gives the slot an Output Device Context
    /// and returns its number.
    pub(super) fn enable_slot(&self) -> u8 {
        let event = self.command(guest::enable_slot());
        assert_eq!(
            event.completion_code().known(),
            Some(CompletionCode::Success)
        );
        let slot = event.slot_id();
        self.give_output(slot);
        slot
    }

    /// Points the Device Context Base Address Array entry of `slot` at a new
    /// Output Device Context.
    pub(super) fn give_output(&self, slot: u8) {
        let output = Self::output(slot);
        self.memory.ram(output, 32 * self.stride.bytes());
        let entry = Iova::new(DCBAA + 8 * u64::from(slot));
        self.memory
            .write(entry, &output.as_u64().to_le_bytes())
            .expect("test memory");
    }

    /// The transfer ring of `slot`'s endpoint `index`, made when first asked
    /// for, with 64 TRBs.
    pub(super) fn ring(&self, slot: u8, index: u8) -> (Iova, bool) {
        let mut rings = self.rings.borrow_mut();
        let base = RINGS + (u64::from(slot) * 32 + u64::from(index)) * 0x2_0000;
        rings
            .entry((slot, index))
            .or_insert_with(|| Producer::new(&self.memory, Iova::new(base), &[64]))
            .start()
    }

    /// The Output Slot Context of slot `slot`.
    pub(super) fn slot_context(&self, slot: u8) -> SlotContext {
        let output = DeviceContext::new(Self::output(slot), self.stride).expect("a Device Context");
        load(&*self.memory, output.slot()).expect("test memory")
    }

    /// The Output Endpoint Context of slot `slot`'s endpoint `index`.
    pub(super) fn endpoint_context(&self, slot: u8, index: u8) -> EndpointContext {
        let output = DeviceContext::new(Self::output(slot), self.stride).expect("a Device Context");
        load(&*self.memory, output.endpoint(guest::dci(index))).expect("test memory")
    }

    /// Writes an Input Context and returns where.
    pub(super) fn input(&self, input: &Input) -> Iova {
        let at = Iova::new(*self.inputs.borrow());
        *self.inputs.borrow_mut() += 0x1000;
        input.write(&self.memory, self.stride, at);
        at
    }

    /// Runs `command` and returns every event it produced.
    pub(super) fn command_all(&self, command: Trb) -> Vec<Trb> {
        self.submit(command);
        self.settle()
    }

    /// Submits an Address Device Command as [`Bench::address`] does, without
    /// waiting for it.
    pub(super) fn submit_address(&self, slot: u8, port: u8, route: u32, packet: u16, block: bool) {
        let (ring, cycle) = self.ring(slot, 1);
        let input = Input::address(
            guest::slot_context(port, route, 1, 0),
            guest::endpoint_context(EndpointType::Control, ring, cycle, packet, 0),
        );
        let at = self.input(&input);
        self.submit(guest::address_device(slot, at, block));
    }

    /// Addresses slot `slot` as a device on root hub port `port` along
    /// `route`, with a control endpoint of packet size `packet`, and returns
    /// the event.
    pub(super) fn address(
        &self,
        slot: u8,
        port: u8,
        route: u32,
        packet: u16,
        block: bool,
    ) -> CommandCompletionEventTrb {
        let (ring, cycle) = self.ring(slot, 1);
        let input = Input::address(
            guest::slot_context(port, route, 1, 0),
            guest::endpoint_context(EndpointType::Control, ring, cycle, packet, 0),
        );
        let at = self.input(&input);
        self.command(guest::address_device(slot, at, block))
    }

    /// A started controller with a device of `speed` on root hub port `port`.
    pub(super) fn with_device(config: &SimConfig, port: u8, speed: Speed) -> (Self, Probe) {
        let bench = Self::new(config);
        bench.start();
        let (device, probe) = scripted(speed);
        bench.hc.attach(port, device).expect("a free port");
        assert_eq!(bench.ports_reported(), [port]);
        (bench, probe)
    }

    /// Enables a slot and addresses it as the device on port 1 with an eight
    /// byte control endpoint; returns the slot.
    pub(super) fn addressed(&self) -> u8 {
        let slot = self.enable_slot();
        let event = self.address(slot, 1, 0, 8, false);
        assert_eq!(
            event.completion_code().known(),
            Some(CompletionCode::Success)
        );
        slot
    }

    /// Configures slot `slot` with the endpoints `(DCI, type, packet size,
    /// interval)`.
    pub(super) fn configure(&self, slot: u8, endpoints: &[(u8, EndpointType, u16, u8)]) {
        let last = endpoints
            .iter()
            .map(|endpoint| endpoint.0)
            .max()
            .unwrap_or(1);
        let input = Input {
            add: core::iter::once(0)
                .chain(endpoints.iter().map(|endpoint| endpoint.0))
                .collect(),
            drop: Vec::new(),
            slot: guest::slot_context(1, 0, last, 0),
            endpoints: endpoints
                .iter()
                .map(|&(dci, kind, packet, interval)| {
                    let (ring, cycle) = self.ring(slot, dci);
                    (
                        dci,
                        guest::endpoint_context(kind, ring, cycle, packet, interval),
                    )
                })
                .collect(),
        };
        let at = self.input(&input);
        let event = self.command(guest::configure_endpoint(slot, at, false));
        assert_eq!(
            event.completion_code().known(),
            Some(CompletionCode::Success)
        );
    }

    /// Puts `trb` on the Transfer Ring of `slot`'s endpoint `index` and returns
    /// where it went.
    pub(super) fn push(&self, slot: u8, index: u8, trb: impl AsTrb) -> Iova {
        self.ring(slot, index);
        self.rings
            .borrow_mut()
            .get_mut(&(slot, index))
            .expect("a ring")
            .push(&*self.memory, trb.into_any())
    }

    /// Rings the doorbell of `slot` for endpoint `index`.
    pub(super) fn doorbell(&self, slot: u8, index: u8) {
        self.hc.write(
            self.doorbells + 4 * u64::from(slot),
            Width::Dword,
            u64::from(index),
        );
    }

    /// Guest memory holding `bytes`; returns where.
    pub(super) fn buffer(&self, bytes: &[u8]) -> Iova {
        let at = Iova::new(*self.buffers.borrow());
        *self.buffers.borrow_mut() += 0x1000;
        self.memory.ram(at, 0x1000);
        self.memory.write(at, bytes).expect("test memory");
        at
    }

    /// `length` bytes of guest memory at `at`.
    pub(super) fn contents(&self, at: Iova, length: usize) -> Vec<u8> {
        let mut bytes = alloc::vec![0; length];
        self.memory.read(at, &mut bytes).expect("test memory");
        bytes
    }

    /// The Transfer Events that arrived on the Primary Event Ring.
    pub(super) fn transfers(&self) -> Vec<TransferEventTrb> {
        self.drain(0)
            .into_iter()
            .map(|event| event.view::<TransferEventTrb>().expect("a Transfer Event"))
            .collect()
    }

    /// The ports that Port Status Change Events on the Primary Event Ring
    /// named since it was last read.
    pub(super) fn ports_reported(&self) -> Vec<u8> {
        self.drain(0)
            .into_iter()
            .map(|event| {
                assert_eq!(
                    event.trb_type().known(),
                    Some(TrbType::PortStatusChangeEvent)
                );
                PortStatusChangeEventTrb::from_trb(event).port_id()
            })
            .collect()
    }

    /// A ready controller with the default configuration.
    pub(super) fn standard() -> Self {
        Self::new(&SimConfig::default())
    }

    /// The operational register at `offset`.
    pub(super) fn op(&self, offset: u64) -> u32 {
        u32::try_from(self.hc.read(self.operational + offset, Width::Dword)).expect("a Dword")
    }

    /// Writes the operational register at `offset`.
    pub(super) fn set_op(&self, offset: u64, value: u32) {
        self.hc
            .write(self.operational + offset, Width::Dword, u64::from(value));
    }

    /// USBSTS.
    pub(super) fn status(&self) -> UsbStatus {
        UsbStatus::from_bits(self.op(USBSTS))
    }

    /// Sets Run/Stop and waits for nothing: the controller runs at once.
    pub(super) fn run(&self) {
        self.set_op(USBCMD, RUN);
    }

    /// PORTSC of `port`.
    pub(super) fn portsc(&self, port: u64) -> PortStatusControl {
        PortStatusControl::from_bits(self.op(PORTSC + (port - 1) * 0x10))
    }

    /// Writes PORTSC of `port`.
    pub(super) fn set_portsc(&self, port: u64, value: u32) {
        self.set_op(PORTSC + (port - 1) * 0x10, value);
    }

    /// A runtime register.
    pub(super) fn rt(&self, offset: u64) -> u32 {
        u32::try_from(self.hc.read(self.runtime + offset, Width::Dword)).expect("a Dword")
    }
}

/// A Port Status Change Event for `port`, as a test posts one.
pub(super) fn port_event(port: u8) -> Trb {
    PortStatusChangeEventTrb::typed()
        .with_port_id(port)
        .with_completion_code(CompletionCode::Success.into())
        .into_trb()
}
