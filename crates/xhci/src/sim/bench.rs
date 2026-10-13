//! A controller on a bench, driven through its registers as a driver drives
//! one, for the tests of the simulator.

use alloc::{boxed::Box, vec::Vec};
use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use usb::Speed;

use super::{Device, EventReader, Mmio, SimConfig, Width, hc::SimHc};
use crate::{
    DmaSpace, Iova,
    iova::TestMemory,
    layout::{
        CompletionCode, InterrupterModeration, PortStatusChangeEventTrb, PortStatusControl, Trb,
        TrbType, TrbView, UsbStatus,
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
}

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
