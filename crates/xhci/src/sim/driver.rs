//! What a driver model reaches a controller by: its registers, guest memory,
//! time and the interrupts that arrive.
//!
//! A driver model is a script over [`DriverApi`] and nothing else, so that the
//! same script runs against the bare simulator ([`Bare`]) and, later, against
//! the shadow layer in front of the simulator, and what it observed can be
//! compared.

use alloc::{boxed::Box, vec::Vec};
use std::sync::Arc;

use super::{
    Device, Mmio, Nanos, SimConfig, Width, hc::SimHc, port::AttachError, signal::Delivery,
};
use crate::{Iova, iova::TestMemory, layout::Trb};

/// Where the register sets are in the controller's BAR.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Layout {
    /// The operational registers.
    pub(crate) operational: u64,
    /// The runtime registers.
    pub(crate) runtime: u64,
    /// The doorbell array.
    pub(crate) doorbells: u64,
}

/// The MSI-X message a [`Bare`] controller writes for vector 0.
pub(crate) const MESSAGE: (u64, u32) = (0xFEE0_0000, 0x40);

/// Everything a driver model may do.
pub(crate) trait DriverApi {
    /// Where the register sets are.
    fn layout(&self) -> Layout;

    /// Reads `width` bytes of the BAR at `offset`.
    fn read(&mut self, offset: u64, width: Width) -> u64;

    /// Writes `width` bytes of the BAR at `offset`.
    fn write(&mut self, offset: u64, width: Width, value: u64);

    /// Guest memory.
    fn memory(&self) -> &TestMemory;

    /// Zeroed guest memory of `bytes` bytes aligned to `align`.
    fn allocate(&mut self, bytes: u64, align: u64) -> Iova;

    /// Lets `nanos` nanoseconds pass.
    fn wait(&mut self, nanos: Nanos);

    /// The time, which passes only as the driver waits.
    fn now(&self) -> Nanos;

    /// The interrupts that reached the guest since the last call.
    fn interrupts(&mut self) -> Vec<Delivery>;

    /// The driver took `event` off the Event Ring of interrupter
    /// `interrupter`. A recording host notes it.
    fn took_event(&mut self, interrupter: u16, event: Trb) {
        let _ = (interrupter, event);
    }

    /// The driver read `bytes` of a buffer it submitted at `at`. A recording
    /// host notes it.
    fn read_buffer(&mut self, at: Iova, bytes: &[u8]) {
        let _ = (at, bytes);
    }
}

/// The simulated controller on its own, with a guest that allocates memory
/// from a bump pointer.
pub(crate) struct Bare {
    /// The controller.
    hc: SimHc,
    /// Guest memory.
    memory: Arc<TestMemory>,
    /// Where the register sets are.
    layout: Layout,
    /// Where the next allocation goes.
    next: u64,
}

/// Where a [`Bare`] guest's allocations begin.
const HEAP: u64 = 0x1000_0000;

impl Bare {
    /// A controller of `config`, powered up, signalling by MSI-X.
    pub(crate) fn new(config: &SimConfig) -> Self {
        let memory = Arc::new(TestMemory::new());
        let hc = SimHc::new(config.clone(), Arc::clone(&memory));
        hc.use_msix();
        hc.set_msix_entry(0, MESSAGE.0, MESSAGE.1);
        hc.mask_msix_entry(0, false);
        hc.advance(config.power_on);
        Self {
            hc,
            memory,
            layout: Layout {
                operational: u64::from(config.capability_length),
                runtime: u64::from(config.runtime_offset),
                doorbells: u64::from(config.doorbell_offset),
            },
            next: HEAP,
        }
    }

    /// Plugs `device` into root hub port `port`.
    pub(crate) fn attach(&self, port: u8, device: Box<dyn Device>) -> Result<(), AttachError> {
        self.hc.attach(port, device)
    }

    /// The controller, for what no driver can see: its violation log.
    pub(crate) fn hc(&self) -> &SimHc {
        &self.hc
    }
}

impl DriverApi for Bare {
    fn layout(&self) -> Layout {
        self.layout
    }

    fn read(&mut self, offset: u64, width: Width) -> u64 {
        self.hc.read(offset, width)
    }

    fn write(&mut self, offset: u64, width: Width, value: u64) {
        self.hc.write(offset, width, value);
    }

    fn memory(&self) -> &TestMemory {
        &self.memory
    }

    fn allocate(&mut self, bytes: u64, align: u64) -> Iova {
        let at = self.next.next_multiple_of(align.max(0x40));
        self.next = at + bytes.next_multiple_of(0x40);
        self.memory.ram(Iova::new(at), bytes);
        let zeroes = alloc::vec![0; usize::try_from(bytes).expect("a small allocation")];
        crate::DmaSpace::write(&*self.memory, Iova::new(at), &zeroes).expect("fresh memory");
        Iova::new(at)
    }

    fn wait(&mut self, nanos: Nanos) {
        self.hc.advance(nanos);
    }

    fn now(&self) -> Nanos {
        self.hc.now()
    }

    fn interrupts(&mut self) -> Vec<Delivery> {
        self.hc.take_deliveries()
    }
}
