//! The machine's controllers: found among the PCI functions, taken over when
//! the guest's firmware ends its boot services, and reached from then on by
//! the guest's accesses to their pages, by their interrupts and by the passing
//! of time.
//!
//! # Invariants
//!
//! - A controller's pages are answered by the layer only once all of them are
//!   intercepted: until then, and for good if that fails, every access reaches
//!   the controller as it is, and nothing else of the layer reaches it either.
//! - The interrupt path waits for nothing: the controllers' state is taken only
//!   if it is free, and the guest's memory is reached without the address
//!   space's lock.

mod function;
mod pages;
mod time;

use alloc::{boxed::Box, sync::Arc, vec::Vec};
use core::{
    fmt::Write as _,
    ops::Range,
    sync::atomic::{AtomicBool, Ordering},
};

use emulate::Region;
use log::{info, warn};
use partition::Partition;
use spin::Once;

pub use self::function::{Function, Messages};
use self::{
    pages::Pages,
    time::{Processors, Ticker, Time},
};
use crate::{
    Identity,
    arena::DmaArena,
    controller::{Bound, Controller, Nanos},
    hc::{self, Hc},
    interrupt::{self, Candidate, Controllers, Roster, Routes, Verdict},
    mmio::Width,
    mouse::registry,
    plan::{self, Trap},
    takeover::{self, Refusal},
    tick::{Scheduler, probe},
};

/// A controller of the machine, as the layer runs it.
pub type Taken = Controller<Hc, DmaArena, Function, Messages>;

/// Controllers the layer takes over at most.
pub const CONTROLLERS: usize = 8;

/// Bytes of the text that says why a controller was not taken over.
pub const REASON_BYTES: usize = 64;

/// A controller taken over.
pub struct Adopted {
    /// The controller.
    controller: Taken,
    /// The number its routes and mice name it by.
    number: u16,
    /// The guest whose controller it is.
    partition: &'static Partition,
    /// Whether the layer answers the guest's accesses to its pages: once all
    /// of them are intercepted.
    answering: AtomicBool,
}

impl Adopted {
    /// The controller.
    #[must_use]
    pub const fn controller(&self) -> &Taken {
        &self.controller
    }

    /// The number its routes and mice name it by.
    #[must_use]
    pub const fn number(&self) -> u16 {
        self.number
    }

    /// Whether the layer answers the guest's accesses to its pages.
    fn answering(&self) -> bool {
        self.answering.load(Ordering::Acquire) && !self.controller.detached()
    }
}

/// The step of a takeover that failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Finding the registers: BAR0 places none in memory.
    Registers,
    /// Asking BAR0 how far it decodes.
    Size,
    /// Mapping the registers.
    Map,
    /// Setting the layer's memory aside.
    Arena,
    /// Taking the controller from its firmware: required deadlines were
    /// unavailable, it was not ready, had failed, or would not halt.
    Halt,
    /// Intercepting the controller's pages.
    Interpose,
}

/// What became of a controller found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Taken over, under this number.
    Taken(u16),
    /// Left to the guest: this step failed, for this reason.
    Left {
        /// The step.
        stage: Stage,
        /// Why, as text cut to fit.
        reason: heapless::String<REASON_BYTES>,
    },
}

/// A controller found, and what became of it.
#[derive(Clone, Debug)]
pub struct Record {
    /// The function.
    pub function: &'static pci::Function,
    /// What became of it.
    pub outcome: Outcome,
}

/// Everything the layer keeps of the machine's controllers.
struct Machine {
    /// The guest.
    partition: &'static Partition,
    /// The controllers taken over.
    controllers: Vec<&'static Adopted>,
    /// The controllers found and what became of each.
    records: Vec<Record>,
    /// Every route of every controller's messages.
    routes: Arc<Routes>,
    /// The controllers' tick.
    scheduler: Scheduler<Processors, Ticker>,
    /// Whether work was done on the controllers that may have changed what
    /// they need of time, and the scheduler was not told yet.
    stirred: AtomicBool,
}

/// The machine's controllers, once they were looked for.
static MACHINE: Once<Machine> = Once::new();

/// The clock the controllers keep time by, from the moment they are looked
/// for.
static TIME: Once<Time> = Once::new();

/// The time on the controllers' clock.
fn now() -> Nanos {
    TIME.get().copied().map_or(0, Time::now)
}

/// The calling processor's position in the roster.
fn here() -> usize {
    // SAFETY: the layer is reached only from a processor running its guest,
    // or taking the controllers over on the way to doing so, and every
    // processor attaches before either — so its `GS` base points at its own
    // block.
    unsafe { cpu::current() }.index().get()
}

/// Notes that the controllers' work may have changed what they need of time:
/// the next safe point tells the scheduler.
fn stir() {
    if let Some(machine) = MACHINE.get() {
        machine.stirred.store(true, Ordering::Release);
    }
}

/// The machine's processors, by the identifier a message names them with.
struct Apics(&'static cpu::Roster);

impl Roster for Apics {
    fn cpu_of(&self, destination: u8) -> Option<u16> {
        self.0
            .find(cpu::ApicId::new(u32::from(destination)))
            .and_then(|entry| u16::try_from(entry.index().get()).ok())
    }
}

/// Takes over every xHCI controller of the machine for the guest of
/// `partition`.
///
/// Once, when the guest's firmware ends its boot services, on the one
/// processor running: nothing of the guest's drives a controller yet, and
/// changing what the guest's pages are costs nothing. Every controller that
/// cannot be taken over is left to the guest as it is, and why is logged and
/// recorded.
pub fn take_over(partition: &'static Partition) {
    let time = *TIME.call_once(Time::new);
    let machine = MACHINE.try_call_once(|| {
        let topology = pci::topology().map_err(|error| warn!("xhci: no PCI survey: {error}"))?;
        let roster = cpu::roster().map_err(|error| warn!("xhci: no processor roster: {error}"))?;
        let processors = Processors::new(time, roster)
            .map_err(|error| warn!("xhci: no interrupt to hand the tick over with: {error}"))?;
        // The clock, this processor's calibrated virtual controller and the
        // host timer vector are live before the first guest entry. Firmware's
        // ExitBootServices handoff reaches this later, with the guest parked.
        // Probe before adoption, including BAR sizing, can touch a controller.
        let deadline = probe(&processors);
        let routes = Arc::new(Routes::new(Box::new(Apics(roster))));
        let mut controllers = Vec::new();
        let mut records = Vec::new();
        let mut owed = npt::Change::None;
        for function in topology
            .functions()
            .iter()
            .filter(|function| function.class().is_xhci())
        {
            let number = u16::try_from(controllers.len()).unwrap_or(u16::MAX);
            let outcome = if let Err(reason) = deadline {
                left(Stage::Halt, refusal(reason))
            } else if controllers.len() >= CONTROLLERS {
                left(Stage::Registers, "more controllers than the layer takes")
            } else {
                match adopt(partition, function, number, &routes) {
                    Ok((adopted, change)) => {
                        owed = owed.and(change);
                        controllers.push(adopted);
                        Outcome::Taken(number)
                    }
                    Err(left) => left,
                }
            };
            match &outcome {
                Outcome::Taken(number) => {
                    info!(
                        "xhci: controller {number} at {} taken over",
                        function.address()
                    );
                }
                Outcome::Left { stage, reason } => warn!(
                    "xhci: the controller at {} is left to the guest ({stage:?}): {reason}",
                    function.address()
                ),
            }
            records.push(Record { function, outcome });
        }
        if let Err(error) = partition.barrier(owed) {
            warn!("xhci: the controllers' pages were not made current everywhere: {error}");
        }
        let scheduler = Scheduler::new(processors, roster.count());
        Ok::<_, ()>(Machine {
            partition,
            controllers,
            records,
            routes,
            scheduler,
            stirred: AtomicBool::new(false),
        })
    });
    // The controllers' time is kept from now on.
    if let Ok(machine) = machine {
        for adopted in &machine.controllers {
            machine.scheduler.add(Ticker(adopted));
        }
    }
}

/// A controller left for `reason` at `stage`.
fn left(stage: Stage, reason: impl core::fmt::Display) -> Outcome {
    let mut text = heapless::String::new();
    // Text that does not fit is cut short, which is all a write to it comes to.
    let _ = write!(Cut(&mut text), "{reason}");
    Outcome::Left {
        stage,
        reason: text,
    }
}

/// Text written into a string of fixed capacity, cut short where it does not
/// fit.
struct Cut<'a>(&'a mut heapless::String<REASON_BYTES>);

impl core::fmt::Write for Cut<'_> {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        for character in text.chars() {
            if self.0.push(character).is_err() {
                break;
            }
        }
        Ok(())
    }
}

/// Takes the controller of `function` over as controller `number`, its
/// messages entered in `routes`. Answers it and what intercepting its pages
/// owes.
fn adopt(
    partition: &'static Partition,
    function: &'static pci::Function,
    number: u16,
    routes: &Arc<Routes>,
) -> Result<(&'static Adopted, npt::Change), Outcome> {
    let base = function
        .bars()
        .first()
        .and_then(|bar| bar.memory_base())
        .ok_or_else(|| left(Stage::Registers, "BAR0 places no registers in memory"))?;
    // SAFETY: the guest's firmware has ended its boot services and nothing of
    // the guest's drives a device yet: the function is the hypervisor's for
    // this moment.
    let bytes = unsafe { pci::size(function, 0) }
        .map_err(|error| left(Stage::Size, error))?
        .ok_or_else(|| left(Stage::Size, "BAR0 decodes nothing"))?;
    // SAFETY: the range is the function's register BAR, as the survey and the
    // size just asked say, and nothing else maps it for a purpose of its own.
    let registers = unsafe { Hc::map(base, bytes) }.map_err(|error| left(Stage::Map, error))?;
    let arena = paging::with(|space| {
        let window = space.window();
        DmaArena::carve(space.frames(), window, registers.geometry())
    })
    .map_err(|error| left(Stage::Arena, error))?
    .map_err(|error| left(Stage::Arena, error))?;
    // Nothing in the machine's description says whether an IOMMU translates
    // the controller's accesses, so none is assumed.
    let controller = takeover::take_over(
        registers,
        arena,
        Function::new(function),
        Messages,
        false,
        |nanos| {
            let _ = clock::sleep_micros(nanos.div_ceil(1000));
        },
    )
    .map_err(|refused| left(Stage::Halt, refusal(refused.reason)))?;
    let adopted: &'static Adopted = Box::leak(Box::new(Adopted {
        controller,
        number,
        partition,
        answering: AtomicBool::new(false),
    }));
    let table = function.msi_x().and_then(|msi_x| msi_x.table());
    if let Some(table) = table {
        seed(adopted, table);
    }
    let mut regions = Vec::new();
    let in_bar = table
        .filter(|table| table.bar() == 0)
        .map(|table| offset(base, table.phys(), table.bytes()));
    let geometry = *adopted.controller.registers().geometry();
    for region in plan::plan(&geometry, bytes, in_bar.clone()).regions {
        regions.push(Region {
            gpa: base + region.offset,
            bytes: region.bytes,
            trap: Some(match region.trap {
                Trap::Writes => emulate::Trap::Writes,
                Trap::Everything => emulate::Trap::Everything,
            }),
            device: Box::new(Pages::bar(adopted, region.offset, in_bar.clone())),
        });
    }
    if let Some(table) = table.filter(|table| table.bar() != 0) {
        let first = table.first_page();
        regions.push(Region {
            gpa: first,
            bytes: table.pages() * pci::msi::PAGE_BYTES,
            trap: Some(emulate::Trap::Writes),
            device: Box::new(Pages::table(
                adopted,
                offset(first, table.phys(), table.bytes()),
            )),
        });
    }
    let change = paging::with(|space| partition.interpose(space, regions))
        .map_err(|error| left(Stage::Interpose, error))?
        .map_err(|error| left(Stage::Interpose, error))?;
    adopted.answering.store(true, Ordering::Release);
    adopted
        .controller
        .bind_mice(registry::shared().clone(), number);
    adopted.controller.bind_routes(routes.clone(), number);
    Ok((adopted, change))
}

/// Why a takeover was refused, as text.
const fn refusal(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::Deadline => "the host cannot keep the controller's deadlines",
        Refusal::NotReady => "the controller is not ready",
        Refusal::Failed => "the controller reports an internal error",
        Refusal::Running => "the controller did not halt within 16 ms",
    }
}

/// Where `bytes` bytes at `at` lie, counted from `from`.
fn offset(from: x86_64::PhysAddr, at: x86_64::PhysAddr, bytes: u64) -> Range<u64> {
    let start = at.as_u64() - from.as_u64();
    start..start + bytes
}

/// Enters what the guest's MSI-X table of `adopted` holds now in the layer's
/// copy of it: firmware may have programmed it.
fn seed(adopted: &Adopted, table: pci::msi::Region) {
    let now = now();
    // SAFETY: the region is the function's MSI-X table, as its capability
    // says, whose reads have no side effects.
    let read = unsafe {
        hc::read_msix(table.phys(), table.bytes(), |offset, value| {
            let _ = adopted
                .controller
                .msix_write(offset, Width::Dword, u64::from(value), now);
        })
    };
    if let Err(error) = read {
        warn!(
            "xhci: controller {}'s MSI-X table could not be read; its entries start masked: \
             {error}",
            adopted.number
        );
    }
}

/// A controller as an arrival asks about it, its events in the guest's
/// memory.
type Asked<'a> = Bound<'a, Hc, DmaArena, Function, Messages, Identity<'a>>;

/// The controllers as an arrival asks about them, by number.
struct Arrivals<'a>(heapless::Vec<(u16, Asked<'a>), CONTROLLERS>);

impl Controllers for Arrivals<'_> {
    fn controller(&self, id: u16) -> Option<&dyn Candidate> {
        self.0
            .iter()
            .find(|(number, _)| *number == id)
            .map(|(_, bound)| bound as &dyn Candidate)
    }
}

/// What becomes of an interrupt that arrived on `vector`: the events of every
/// interrupter of a controller that can have raised it are moved first.
///
/// From the interrupt handler, before the guest is given the interrupt. Waits
/// for nothing.
#[must_use]
pub fn classify(vector: u8) -> Verdict {
    let Some(machine) = MACHINE.get() else {
        return Verdict::NotOurs;
    };
    let Ok(cpu) = u16::try_from(here()) else {
        return Verdict::NotOurs;
    };
    let matches = machine.routes.matching(cpu, vector);
    if matches.routes.is_empty() && !matches.unknown {
        return Verdict::NotOurs;
    }
    let now = now();
    let verdict = machine.partition.with_physical(|physical| {
        let guest = Identity::new(physical);
        let mut bound = heapless::Vec::new();
        for adopted in &machine.controllers {
            let _ = bound.push((adopted.number, adopted.controller.bound(&guest)));
        }
        interrupt::classify(&machine.routes, &Arrivals(bound), cpu, vector, now)
    });
    machine.stirred.store(true, Ordering::Release);
    verdict
}

/// Serves the controllers' tick if the calling processor carries it and it
/// fell due, and tells the scheduler of work done since it was last told. At
/// the end of answering an exit that resumes the guest: one load and one
/// branch when there is nothing.
#[inline]
pub fn safe_point() {
    let Some(machine) = MACHINE.get() else {
        return;
    };
    if machine.stirred.load(Ordering::Acquire) && machine.stirred.swap(false, Ordering::AcqRel) {
        machine.scheduler.activity();
    }
    machine.scheduler.safe_point();
}

/// Whether the controllers' tick the calling processor carries fell due since
/// this was last asked, forgetting that it did: for a halted guest's wait,
/// which then serves it with [`tick`].
#[must_use]
pub fn due() -> bool {
    MACHINE.get().is_some_and(|machine| machine.scheduler.due())
}

/// Serves the controllers' tick on the calling processor.
pub fn tick() {
    if let Some(machine) = MACHINE.get() {
        machine.scheduler.tick();
    }
}

/// Says whether the calling processor is running its guest: one that is not
/// cannot carry the tick, and hands it on. A resumed processor picks up any
/// duty left unowned while none could run the guest.
pub fn present(running: bool) {
    if let Some(machine) = MACHINE.get() {
        let changed = machine.scheduler.host().set_present(running);
        if !running {
            machine.scheduler.release();
        } else if changed {
            machine.scheduler.activity();
        }
    }
}

/// Tells the tick that the controllers have work: a mouse was given something
/// to report. The reports were queued in the mice's registry, where no
/// controller's state was worked on, so each controller publishes what it
/// stands in need of again before the tick is told.
pub fn activity() {
    if let Some(machine) = MACHINE.get() {
        let now = now();
        for adopted in &machine.controllers {
            adopted.controller.republish_standing(now);
        }
        machine.scheduler.activity();
    }
}

/// The controllers taken over.
#[must_use]
pub fn controllers() -> &'static [&'static Adopted] {
    MACHINE
        .get()
        .map_or(&[], |machine| machine.controllers.as_slice())
}

/// The controllers found, and what became of each.
#[must_use]
pub fn records() -> &'static [Record] {
    MACHINE
        .get()
        .map_or(&[], |machine| machine.records.as_slice())
}
