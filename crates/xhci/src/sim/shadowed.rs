//! The simulated controller behind the layer, as a driver model reaches it.
//!
//! [`Shadowed`] takes a simulated controller over as the layer takes a
//! machine's over, and is a [`DriverApi`] like [`Bare`](super::driver::Bare):
//! a driver's accesses go to the layer, and on to the controller where the
//! layer forwards them. The layer's memory is carved from the simulator's own,
//! so the controller reaches it as it reaches guest memory.
//!
//! The guest is interrupted exactly when the layer decides: the layer's
//! deliveries are what the driver sees, and the controller's own interrupts
//! only make the layer look at its rings. Time advances one thing the
//! controller does at a time, and the layer looks after each, so that it
//! moves events as soon as the controller writes them.

use alloc::{boxed::Box, rc::Rc, vec::Vec};
use core::{
    cell::{Cell, RefCell},
    ops::Range,
};
use std::sync::Arc;

use super::{
    Device, Mmio, Nanos, SimConfig, Width,
    driver::{DriverApi, Layout, MESSAGE},
    hc::{SimHc, Violation},
    port::AttachError,
    scheduled::{Clock, Scheduled},
    signal::{Delivery, Signal},
};
use crate::{
    DmaError, DmaSpace, Iova,
    arena::{ArenaError, Class, Quiescence},
    backend::{Arena, Registers},
    config::{ConfigAccess, ConfigSnapshot, Signalling},
    controller::{Bound, Controller, Deliver},
    hc::{Capabilities, Geometry, HcError},
    interrupt::{Candidate, Controllers, Message, Reach, Roster, Routes, Verdict, classify},
    iova::TestMemory,
    layout::{
        CapabilityLength, CapabilityParameters1, CapabilityParameters2, CommandRingControl,
        CommandRingControlWrite, Config, DeviceContextBaseAddressArrayPointer, Doorbell,
        DoorbellOffset, EventRingDequeuePointer, EventRingDequeuePointerWrite,
        EventRingSegmentTableBaseAddress, EventRingSegmentTableSize, InterrupterManagement,
        InterrupterManagementWrite, InterrupterModeration, InterrupterTarget, PortStatusControl,
        RuntimeRegisterSpaceOffset, StructuralParameters1, StructuralParameters2,
        StructuralParameters3, UsbCommand, UsbStatus, UsbStatusClear,
    },
    mmio::{Commit, join, low},
    mouse::registry::Registry,
    ring::RingMemory,
    takeover::take_over,
    tick::Duties,
};

/// The simulated controller's registers, reached by name as the layer
/// reaches a machine's.
pub(crate) struct SimRegisters {
    /// The controller.
    hc: SimHc,
    /// Its capability registers.
    capabilities: Capabilities,
    /// Where its register sets lie.
    geometry: Geometry,
}

impl SimRegisters {
    /// The registers of `hc`.
    fn new(hc: SimHc) -> Self {
        let dword = |offset| u32::try_from(hc.read(offset, Width::Dword)).unwrap_or(0);
        let capabilities = Capabilities {
            length: CapabilityLength::from_bits(dword(0x00)),
            structural1: StructuralParameters1::from_bits(dword(0x04)),
            structural2: StructuralParameters2::from_bits(dword(0x08)),
            structural3: StructuralParameters3::from_bits(dword(0x0C)),
            parameters1: CapabilityParameters1::from_bits(dword(0x10)),
            doorbell_offset: DoorbellOffset::from_bits(dword(0x14)),
            runtime_offset: RuntimeRegisterSpaceOffset::from_bits(dword(0x18)),
            parameters2: CapabilityParameters2::from_bits(dword(0x1C)),
        };
        let geometry = Geometry::new(&capabilities, hc.config().bar_bytes()).expect("a geometry");
        Self {
            hc,
            capabilities,
            geometry,
        }
    }

    /// The controller.
    pub(crate) const fn hc(&self) -> &SimHc {
        &self.hc
    }

    /// The Dword at `offset`.
    fn dword(&self, offset: u64) -> u32 {
        u32::try_from(self.hc.read(offset, Width::Dword)).unwrap_or(0)
    }

    /// The 64-bit register at `offset`, read as the layer reads one: in one
    /// access if the controller addresses 64 bits, its low half otherwise.
    fn qword(&self, offset: u64) -> u64 {
        if self.geometry.addressing_64 {
            self.hc.read(offset, Width::Qword)
        } else {
            join(self.dword(offset), 0)
        }
    }

    /// Writes the 64-bit register at `offset` as the layer writes one.
    fn set_qword(&self, offset: u64, value: u64) {
        if self.geometry.addressing_64 {
            self.hc.write(offset, Width::Qword, value);
        } else {
            self.hc.write(offset, Width::Dword, u64::from(low(value)));
        }
    }

    /// Where interrupter `index`'s register set is.
    fn interrupter(&self, index: InterrupterTarget) -> Result<u64, HcError> {
        if index.get() >= self.geometry.max_interrupters {
            return Err(HcError::NoSuchInterrupter(index.get()));
        }
        Ok(self.geometry.runtime + 0x20 + u64::from(index.get()) * 0x20)
    }
}

impl Registers for SimRegisters {
    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn geometry(&self) -> &Geometry {
        &self.geometry
    }

    fn usbcmd(&self) -> UsbCommand {
        UsbCommand::from_bits(self.dword(self.geometry.operational))
    }

    fn set_usbcmd(&self, value: UsbCommand) {
        self.hc.write(
            self.geometry.operational,
            Width::Dword,
            u64::from(value.into_bits()),
        );
    }

    fn usbsts(&self) -> UsbStatus {
        UsbStatus::from_bits(self.dword(self.geometry.operational + 0x04))
    }

    fn clear_usbsts(&self, value: UsbStatusClear) {
        self.hc.write(
            self.geometry.operational + 0x04,
            Width::Dword,
            u64::from(value.into_bits()),
        );
    }

    fn crcr(&self) -> CommandRingControl {
        CommandRingControl::from_bits(self.qword(self.geometry.operational + 0x18))
    }

    fn set_crcr(&self, value: CommandRingControlWrite) {
        self.set_qword(self.geometry.operational + 0x18, value.into_bits());
    }

    fn dcbaap(&self) -> DeviceContextBaseAddressArrayPointer {
        DeviceContextBaseAddressArrayPointer::from_bits(
            self.qword(self.geometry.operational + 0x30),
        )
    }

    fn set_dcbaap(&self, value: DeviceContextBaseAddressArrayPointer) {
        self.set_qword(self.geometry.operational + 0x30, value.into_bits());
    }

    fn config(&self) -> Config {
        Config::from_bits(self.dword(self.geometry.operational + 0x38))
    }

    fn portsc(&self, port: u8) -> Result<PortStatusControl, HcError> {
        if port == 0 || port > self.geometry.max_ports {
            return Err(HcError::NoSuchPort(port));
        }
        let offset = self.geometry.operational + 0x400 + u64::from(port - 1) * 0x10;
        Ok(PortStatusControl::from_bits(self.dword(offset)))
    }

    fn iman(&self, index: InterrupterTarget) -> Result<InterrupterManagement, HcError> {
        Ok(InterrupterManagement::from_bits(
            self.dword(self.interrupter(index)?),
        ))
    }

    fn set_iman(
        &self,
        index: InterrupterTarget,
        value: InterrupterManagementWrite,
    ) -> Result<(), HcError> {
        let at = self.interrupter(index)?;
        self.hc
            .write(at, Width::Dword, u64::from(value.into_bits()));
        Ok(())
    }

    fn imod(&self, index: InterrupterTarget) -> Result<InterrupterModeration, HcError> {
        Ok(InterrupterModeration::from_bits(
            self.dword(self.interrupter(index)? + 0x04),
        ))
    }

    fn set_imod(
        &self,
        index: InterrupterTarget,
        value: InterrupterModeration,
    ) -> Result<(), HcError> {
        let at = self.interrupter(index)? + 0x04;
        self.hc
            .write(at, Width::Dword, u64::from(value.into_bits()));
        Ok(())
    }

    fn erstsz(&self, index: InterrupterTarget) -> Result<EventRingSegmentTableSize, HcError> {
        Ok(EventRingSegmentTableSize::from_bits(
            self.dword(self.interrupter(index)? + 0x08),
        ))
    }

    fn set_erstsz(
        &self,
        index: InterrupterTarget,
        value: EventRingSegmentTableSize,
    ) -> Result<(), HcError> {
        let at = self.interrupter(index)? + 0x08;
        self.hc
            .write(at, Width::Dword, u64::from(value.into_bits()));
        Ok(())
    }

    fn erstba(
        &self,
        index: InterrupterTarget,
    ) -> Result<EventRingSegmentTableBaseAddress, HcError> {
        let at = self.interrupter(index)? + 0x10;
        Ok(EventRingSegmentTableBaseAddress::from_bits(self.qword(at)))
    }

    fn set_erstba(
        &self,
        index: InterrupterTarget,
        value: EventRingSegmentTableBaseAddress,
    ) -> Result<(), HcError> {
        let at = self.interrupter(index)? + 0x10;
        self.set_qword(at, value.into_bits());
        Ok(())
    }

    fn erdp(&self, index: InterrupterTarget) -> Result<EventRingDequeuePointer, HcError> {
        let at = self.interrupter(index)? + 0x18;
        Ok(EventRingDequeuePointer::from_bits(self.qword(at)))
    }

    fn set_erdp(
        &self,
        index: InterrupterTarget,
        value: EventRingDequeuePointerWrite,
    ) -> Result<(), HcError> {
        let at = self.interrupter(index)? + 0x18;
        self.set_qword(at, value.into_bits());
        Ok(())
    }

    fn ring(&self, index: u8, doorbell: Doorbell) -> Result<(), HcError> {
        if index > self.geometry.max_slots {
            return Err(HcError::NoSuchDoorbell(index));
        }
        let at = self.geometry.doorbells + u64::from(index) * 4;
        self.hc
            .write(at, Width::Dword, u64::from(doorbell.into_bits()));
        Ok(())
    }
}

/// A run of the simulator's memory the layer was given.
pub(crate) struct SimRun {
    /// The memory it is in.
    memory: Arc<TestMemory>,
    /// Where it begins.
    at: Iova,
    /// How long it is.
    bytes: u64,
}

impl SimRun {
    /// Whether `bytes` at `at` lie in the run.
    fn holds(&self, at: Iova, bytes: usize) -> Result<(), DmaError> {
        let length = bytes as u64;
        let inside = at.as_u64() >= self.at.as_u64()
            && at.as_u64() + length <= self.at.as_u64() + self.bytes;
        if inside {
            Ok(())
        } else {
            Err(DmaError::Range {
                iova: at,
                bytes: length,
            })
        }
    }
}

impl DmaSpace for SimRun {
    fn read(&self, at: Iova, into: &mut [u8]) -> Result<(), DmaError> {
        self.holds(at, into.len())?;
        self.memory.read(at, into)
    }

    fn write(&self, at: Iova, from: &[u8]) -> Result<(), DmaError> {
        self.holds(at, from.len())?;
        self.memory.write(at, from)
    }
}

impl RingMemory for SimRun {
    fn iova(&self) -> Iova {
        self.at
    }

    fn bytes(&self) -> u64 {
        self.bytes
    }
}

/// Where the layer's memory is carved from in the simulator's.
pub(crate) const ARENA_BASE: u64 = 0x8000_0000;

/// The largest run handed out (xHCI Table 6-1: no ring segment crosses
/// 64 KiB).
const MAX_RUN: u64 = 64 * 1024;

/// The layer's memory in the simulator's: runs naturally aligned to their
/// size, a power of two, handed out again once their quiescence is seen.
pub(crate) struct TestArena {
    /// The simulator's memory.
    memory: Arc<TestMemory>,
    /// Where the next new run goes.
    next: u64,
    /// Runs free again, as address and size.
    free: Vec<(u64, u64)>,
    /// Runs handed out and not reclaimed.
    handed: usize,
    /// Runs retired, waiting for their quiescence.
    retired: Vec<(SimRun, Quiescence)>,
}

impl TestArena {
    /// An arena of `memory`'s.
    fn new(memory: Arc<TestMemory>) -> Self {
        Self {
            memory,
            next: ARENA_BASE,
            free: Vec::new(),
            handed: 0,
            retired: Vec::new(),
        }
    }

    /// Where the runs ever handed out lie.
    pub(crate) fn span(&self) -> Range<u64> {
        ARENA_BASE..self.next
    }

    /// Runs still owned or retired, which hardware may still reach.
    pub(crate) const fn outstanding(&self) -> usize {
        self.handed
    }
}

impl Arena for TestArena {
    type Memory = SimRun;

    fn alloc(&mut self, class: Class, bytes: u64) -> Result<SimRun, ArenaError> {
        if bytes == 0 || bytes > MAX_RUN {
            return Err(ArenaError::Size { class, bytes });
        }
        let size = bytes.next_power_of_two().max(64);
        let at = if let Some(index) = self.free.iter().position(|(_, free)| *free == size) {
            self.free.swap_remove(index).0
        } else {
            let at = self.next.next_multiple_of(size);
            self.next = at + size;
            self.memory.ram(Iova::new(at), size);
            at
        };
        let zeroes = alloc::vec![0; usize::try_from(size).expect("a run")];
        self.memory
            .write(Iova::new(at), &zeroes)
            .map_err(ArenaError::Zeroing)?;
        self.handed += 1;
        Ok(SimRun {
            memory: Arc::clone(&self.memory),
            at: Iova::new(at),
            bytes: size,
        })
    }

    fn retire(&mut self, memory: SimRun, until: Quiescence) {
        self.retired.push((memory, until));
    }

    fn reclaim(&mut self, observed: Quiescence) {
        let (free, kept): (Vec<_>, Vec<_>) = core::mem::take(&mut self.retired)
            .into_iter()
            .partition(|(_, until)| until.satisfied_by(observed));
        self.retired = kept;
        for (run, _) in free {
            self.free.push((run.at.as_u64(), run.bytes));
            self.handed -= 1;
        }
    }

    fn is_idle(&self) -> bool {
        self.handed == 0 && self.retired.is_empty()
    }
}

/// A function's configuration space as the simulator has it: it signals by
/// MSI-X, and the guest can mask the function or change how it signals.
#[derive(Clone)]
pub(crate) struct Space {
    /// The MSI-X Function Mask.
    masked: Rc<Cell<bool>>,
    /// How the function signals.
    signalling: Rc<Cell<Signalling>>,
}

impl Space {
    /// A function that signals by MSI-X, unmasked.
    fn new() -> Self {
        Self {
            masked: Rc::new(Cell::new(false)),
            signalling: Rc::new(Cell::new(Signalling::MsiX)),
        }
    }
}

impl ConfigAccess for Space {
    fn snapshot(&self) -> ConfigSnapshot {
        ConfigSnapshot {
            bar: 0,
            memory_space: true,
            bus_master: true,
            powered: true,
            signalling: self.signalling.get(),
            function_masked: self.masked.get(),
        }
    }
}

/// The machine's processors: identifier `n` is processor `n`, for four of them.
pub(crate) struct Processors;

impl Roster for Processors {
    fn cpu_of(&self, destination: u8) -> Option<u16> {
        (destination < 4).then_some(u16::from(destination))
    }
}

/// The one controller, as an interrupt that arrived asks about it.
struct One<'a>(Bound<'a, SimRegisters, TestArena, Space, Sink, TestMemory>);

impl Controllers for One<'_> {
    fn controller(&self, id: u16) -> Option<&dyn Candidate> {
        (id == 0).then_some(&self.0 as &dyn Candidate)
    }
}

/// Where the layer's interrupts go: to the driver, as the messages the
/// controller would write for them.
pub(crate) struct Sink(Rc<RefCell<Vec<Delivery>>>);

impl Deliver for Sink {
    fn message(&self, interrupter: InterrupterTarget, message: Message, now: Nanos) {
        self.0.borrow_mut().push(Delivery {
            at: now,
            signal: Signal::Message {
                interrupter: interrupter.get(),
                vector: interrupter.get(),
                address: message.address,
                data: message.data,
            },
        });
    }
}

/// The layer in front of a simulated controller.
pub(crate) type Layered = Controller<SimRegisters, TestArena, Space, Sink>;

/// Commands of the layer's own a [`Shadowed`] host places among the guest's
/// as it goes, to show that they stay out of sight.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Injection {
    /// The state of the generator choosing when.
    seed: u64,
}

impl Injection {
    /// Injection chosen by a generator started at `seed`.
    pub(crate) const fn new(seed: u64) -> Self {
        Self { seed: seed | 1 }
    }

    /// The next choice: a number below 8.
    fn next(&mut self) -> u64 {
        // xorshift64.
        let mut x = self.seed;
        x ^= x.wrapping_shl(13);
        x ^= x.wrapping_shr(7);
        x ^= x.wrapping_shl(17);
        self.seed = x;
        x % 8
    }
}

/// A simulated controller behind the layer, for a driver model.
pub(crate) struct Shadowed {
    /// The layer, and the controller behind it.
    layer: Rc<Layered>,
    /// Guest memory, which the controller reaches too.
    memory: Arc<TestMemory>,
    /// Where the register sets are.
    layout: Layout,
    /// Where the guest's next allocation goes.
    next: u64,
    /// The interrupts the layer delivered and the driver has not seen.
    deliveries: Rc<RefCell<Vec<Delivery>>>,
    /// Commands of the layer's own to place, if any.
    injection: Option<Injection>,
    /// The function's configuration space, which the guest can change.
    space: Space,
    /// The routes, if the controller's own interrupts are classified; else
    /// they only make the layer look at its rings.
    routes: Option<Arc<Routes>>,
    /// Interrupts of the controller that were consumed.
    suppressed: Cell<usize>,
    /// The scheduler that keeps the layer's time, if it is not an ideal
    /// clock.
    scheduled: Option<Scheduled>,
    /// The registry the layer keeps the controller's mice in, if it takes
    /// them over.
    mice: Option<Arc<Registry>>,
}

/// Where the guest's allocations begin, as a [`Bare`](super::driver::Bare)
/// guest's do.
const HEAP: u64 = 0x1000_0000;

impl Shadowed {
    /// A controller of `config`, powered up and taken over by the layer.
    pub(crate) fn new(config: &SimConfig) -> Self {
        let memory = Arc::new(TestMemory::new());
        let hc = SimHc::new(config.clone(), Arc::clone(&memory));
        hc.use_msix();
        hc.set_msix_entry(0, MESSAGE.0, MESSAGE.1);
        hc.mask_msix_entry(0, false);
        hc.advance(config.power_on);
        let registers = SimRegisters::new(hc);
        let layout = Layout {
            operational: registers.geometry.operational,
            runtime: registers.geometry.runtime,
            doorbells: registers.geometry.doorbells,
        };
        let deliveries = Rc::new(RefCell::new(Vec::new()));
        let arena = TestArena::new(Arc::clone(&memory));
        let space = Space::new();
        let layer = take_over(
            registers,
            arena,
            space.clone(),
            Sink(Rc::clone(&deliveries)),
            false,
            |_| {},
        )
        .unwrap_or_else(|refused| panic!("a controller left alone: {}", refused.reason));
        // The guest's driver programs entry 0 of the table and unmasks it.
        for (offset, value) in [(0, MESSAGE.0), (8, u64::from(MESSAGE.1)), (12, 0)] {
            let _ = layer.msix_write(offset, Width::Dword, value, 0);
        }
        Self {
            layer: Rc::new(layer),
            memory,
            layout,
            next: HEAP,
            deliveries,
            injection: None,
            space,
            routes: None,
            suppressed: Cell::new(0),
            scheduled: None,
            mice: None,
        }
    }

    /// The same, the layer taking the endpoints of mice over.
    pub(crate) fn with_mice(config: &SimConfig) -> Self {
        let mut host = Self::new(config);
        let registry = Arc::new(Registry::new());
        host.layer.bind_mice(Arc::clone(&registry), 0);
        host.mice = Some(registry);
        host
    }

    /// The registry of the mice the layer took over, if it takes them over.
    pub(crate) fn mice(&self) -> Option<&Arc<Registry>> {
        self.mice.as_ref()
    }

    /// The same, the controller's own interrupts classified as they arrive:
    /// the guest is given those it is due, and the rest are consumed.
    pub(crate) fn classified(config: &SimConfig) -> Self {
        let mut host = Self::new(config);
        let routes = Arc::new(Routes::new(Box::new(Processors)));
        host.layer.bind_routes(Arc::clone(&routes), 0);
        host.routes = Some(routes);
        host
    }

    /// The same, the layer's time kept as the hypervisor keeps it: one
    /// deadline, served when the guest touches the controller or the time
    /// comes, instead of a clock that looks after every step.
    pub(crate) fn scheduled(config: &SimConfig) -> Self {
        let mut host = Self::classified(config);
        host.scheduled = Some(Scheduled::new(
            Rc::clone(&host.layer),
            Arc::clone(&host.memory),
        ));
        host
    }

    /// The scheduler's timer, if the time is scheduled.
    pub(crate) fn clock(&self) -> Option<&Rc<Clock>> {
        self.scheduled.as_ref().map(|scheduled| &scheduled.clock)
    }

    /// The same, placing commands of the layer's own among the guest's as
    /// `injection` chooses.
    pub(crate) fn with_injection(self, injection: Injection) -> Self {
        Self {
            injection: Some(injection),
            ..self
        }
    }

    /// The routes, if the controller's interrupts are classified.
    pub(crate) fn routes(&self) -> Option<&Arc<Routes>> {
        self.routes.as_ref()
    }

    /// Interrupts of the controller that were consumed.
    pub(crate) fn suppressed(&self) -> usize {
        self.suppressed.get()
    }

    /// The guest writes the Mask Bit of MSI-X entry `index`, to the layer's
    /// table and the function's.
    pub(crate) fn mask_entry(&self, index: u16, masked: bool) {
        let now = self.hc().now();
        let offset = u64::from(index) * 16 + 12;
        let _ = self
            .layer
            .msix_write(offset, Width::Dword, u64::from(masked), now);
        self.hc().mask_msix_entry(index, masked);
        self.settle();
    }

    /// The guest writes the MSI-X Function Mask.
    pub(crate) fn mask_function(&self, masked: bool) {
        self.space.masked.set(masked);
        self.hc().mask_msix_function(masked);
        self.settle();
    }

    /// The MSI-X Function Mask is set in configuration space alone, and the
    /// function goes on writing messages: the guest has handed the vector
    /// to something else.
    pub(crate) fn mask_function_in_config(&self, masked: bool) {
        self.space.masked.set(masked);
    }

    /// The guest changes how the function signals.
    pub(crate) fn signal_by(&self, signalling: Signalling) {
        self.space.signalling.set(signalling);
    }

    /// The same, placing commands of the layer's own among the guest's as
    /// `injection` chooses.
    pub(crate) fn injecting(config: &SimConfig, injection: Injection) -> Self {
        Self {
            injection: Some(injection),
            ..Self::new(config)
        }
    }

    /// The layer.
    pub(crate) fn layer(&self) -> &Layered {
        &self.layer
    }

    /// Where the layer's memory lies.
    pub(crate) fn arena_span(&self) -> Range<u64> {
        self.layer.with_arena(TestArena::span)
    }

    /// The controller.
    pub(crate) fn hc(&self) -> &SimHc {
        self.layer.registers().hc()
    }

    /// Plugs `device` into root hub port `port`.
    pub(crate) fn attach(&self, port: u8, device: Box<dyn Device>) -> Result<(), AttachError> {
        self.hc().attach(port, device)
    }

    /// The rules the layer, as the controller's driver, broke.
    pub(crate) fn violations(&self) -> Vec<Violation> {
        self.hc().violations()
    }

    /// Lets the layer look at what the controller did; the controller's own
    /// interrupts mean nothing more than that.
    fn settle(&self) {
        let now = self.hc().now();
        let Some(routes) = &self.routes else {
            self.layer.tick(&*self.memory, now, Duties::all());
            let _ = self.hc().take_deliveries();
            return;
        };
        // The controller's interrupts are the layer's to classify, and time
        // is the layer's to keep as it falls due.
        let machine = One(self.layer.bound(&*self.memory));
        for arrival in self.hc().take_deliveries() {
            let verdict = match arrival.signal {
                Signal::Message { address, data, .. } => {
                    let target = Message { address, data }.target(&Processors);
                    let cpu = target.map_or(0, |target| match target.reach {
                        Reach::Cpu(cpu) => cpu,
                        Reach::Anywhere => 0,
                    });
                    let vector = target.map_or(0, |target| target.vector);
                    classify(routes, &machine, cpu, vector, now)
                }
                Signal::Pin { .. } => Verdict::Forward,
            };
            if verdict == Verdict::Suppress {
                self.suppressed.set(self.suppressed.get() + 1);
            } else {
                self.deliveries.borrow_mut().push(arrival);
            }
        }
        self.keep_time(now);
    }

    /// Time reaches the layer: as it falls due on an ideal clock, or as the
    /// scheduler serves it.
    pub(crate) fn keep_time(&self, now: Nanos) {
        match &self.scheduled {
            Some(scheduled) => {
                scheduled.scheduler.activity();
                scheduled.scheduler.safe_point();
            }
            None => {
                self.layer.tick(&*self.memory, now, Duties::all());
            }
        }
    }

    /// When the layer next wants the time.
    fn wake(&self, now: Nanos) -> Option<Nanos> {
        match &self.scheduled {
            Some(scheduled) => scheduled.clock.deadline(),
            None => self.layer.next_deadline(now),
        }
    }
}

impl DriverApi for Shadowed {
    fn layout(&self) -> Layout {
        self.layout
    }

    fn read(&mut self, offset: u64, width: Width) -> u64 {
        let now = self.hc().now();
        let value = self
            .layer
            .read(&*self.memory, offset, width, now)
            .unwrap_or_else(|| self.hc().read(offset, width));
        self.settle();
        value
    }

    fn write(&mut self, offset: u64, width: Width, value: u64) {
        let now = self.hc().now();
        if self.layer.write(&*self.memory, offset, width, value, now) == Commit::Hardware {
            self.hc().write(offset, width, value);
        }
        if offset == self.layout.doorbells
            && let Some(injection) = &mut self.injection
        {
            let choice = injection.next();
            let probes = usize::try_from(choice % 4).unwrap_or(0);
            self.layer.inject(&*self.memory, now, probes);
        }
        self.settle();
    }

    fn memory(&self) -> &TestMemory {
        &self.memory
    }

    fn allocate(&mut self, bytes: u64, align: u64) -> Iova {
        let at = self.next.next_multiple_of(align.max(0x40));
        self.next = at + bytes.next_multiple_of(0x40);
        self.memory.ram(Iova::new(at), bytes);
        let zeroes = alloc::vec![0; usize::try_from(bytes).expect("a small allocation")];
        self.memory
            .write(Iova::new(at), &zeroes)
            .expect("fresh memory");
        Iova::new(at)
    }

    fn wait(&mut self, nanos: Nanos) {
        let end = self.hc().now() + nanos;
        loop {
            let now = self.hc().now();
            if now >= end {
                break;
            }
            let until = self
                .wake(now)
                .filter(|due| *due > now)
                .map_or(end, |due| due.min(end));
            self.hc().step(until - now);
            self.settle();
        }
    }

    fn now(&self) -> Nanos {
        self.hc().now()
    }

    fn interrupts(&mut self) -> Vec<Delivery> {
        core::mem::take(&mut *self.deliveries.borrow_mut())
    }
}
