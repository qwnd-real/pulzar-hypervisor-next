//! Memory of the hypervisor's own that a controller reads and writes.
//!
//! The rings, tables and contexts a controller is given in place of the
//! guest's are carved, once, from the reserved chunk when the controller is
//! taken over, and handed out from there as [`HostDma`]: no allocation is
//! needed later, when the layer may be running with interrupts disabled.
//!
//! Each [`Class`] of memory has a pool of its own, sized from the controller's
//! geometry, so that running out of one never takes memory from another.
//!
//! # Invariants
//!
//! - A [`HostDma`] is naturally aligned to its size, a power of two no larger
//!   than 64 KiB, so it is at least 64-byte aligned and never crosses a 64 KiB
//!   boundary — every alignment and boundary xHCI Table 6-1 asks of a data
//!   structure.
//! - A [`HostDma`] starts zeroed.
//! - Memory a controller may still use is not handed out again: a [`HostDma`]
//!   is returned by [`DmaArena::retire`] together with the event after which
//!   the controller provably no longer reaches it, and is reused only once
//!   [`DmaArena::reclaim`] is told that event happened.
//! - The arena's frames are never given back to the chunk, so a [`HostDma`]
//!   remains memory nothing else uses for as long as it exists.

use alloc::{boxed::Box, vec, vec::Vec};

use memory::MemoryError;
use paging::{DirectMap, Frames, PagingError, as_usize};
use thiserror::Error;
use x86_64::{
    PhysAddr,
    structures::paging::{PageSize, PhysFrame, Size4KiB},
};

use crate::{
    DmaError, DmaSpace, Iova,
    hc::Geometry,
    layout::{DeviceContext, InterrupterTarget},
};

/// Bytes in a page.
const PAGE: u64 = Size4KiB::SIZE;

/// The largest run handed out: the largest TRB ring segment (xHCI §6.5:
/// 4096 TRBs), and the boundary no ring segment may cross (Table 6-1).
const MAX_RUN: u64 = 64 * 1024;

/// Bytes of a Device Context Base Address Array with every entry a
/// controller can have: the scratchpad pointer and 255 slots (xHCI §6.1).
const DEVICE_CONTEXT_ARRAY: u64 = 256 * 8;

/// Event ring pages for the first interrupter.
const EVENT_PAGES_FIRST: u64 = 16;

/// Event ring pages for each further interrupter.
const EVENT_PAGES_EACH: u64 = 4;

/// Event ring pages any interrupter may take beyond its share.
const EVENT_PAGES_SPARE: u64 = 32;

/// Control ring pages for each device slot.
const CONTROL_PAGES_EACH: u64 = 2;

/// Control ring pages any slot may take beyond its share.
const CONTROL_PAGES_SPARE: u64 = 32;

/// Input contexts copied for commands in flight at once.
const INPUT_COPIES: u64 = 4;

/// Endpoints the hypervisor can run on its own at once, and the pages each
/// takes: one for its ring, one for its buffers.
const PRIVATE_ENDPOINTS: u64 = 8;

/// Pages each endpoint the hypervisor runs on its own takes.
const PRIVATE_PAGES_EACH: u64 = 2;

/// Bytes zeroed at a time.
static ZEROES: [u8; as_usize(PAGE)] = [0; as_usize(PAGE)];

/// What a run of arena memory is for. Each class has a pool of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// The command ring a controller is given in place of the guest's: one
    /// page, 255 TRBs and a Link TRB.
    CommandRing,
    /// The Device Context Base Address Array a controller is given in place
    /// of the guest's (xHCI §6.1).
    DeviceContextArray,
    /// The output Device Context of one slot, which a controller writes in
    /// place of the guest's (xHCI §6.2.1).
    OutputContext,
    /// Event Ring segments and Event Ring Segment Tables a controller is
    /// given in place of the guest's (xHCI §6.5).
    EventRing,
    /// Segments of the rings that stand in for the guest's Default Control
    /// Endpoint rings.
    ControlRing,
    /// Input Contexts a command is given in place of the guest's (xHCI
    /// §6.2.5).
    InputCopy,
    /// Rings and buffers of endpoints the hypervisor runs on its own.
    PrivateRing,
    /// The data of a control transfer the layer reads for itself.
    Scratch,
}

impl Class {
    /// Every class, in the order of the arena's pools.
    const ALL: [Self; 8] = [
        Self::CommandRing,
        Self::DeviceContextArray,
        Self::OutputContext,
        Self::EventRing,
        Self::ControlRing,
        Self::InputCopy,
        Self::PrivateRing,
        Self::Scratch,
    ];

    /// The size of the unit this class is handed out in, and how many units
    /// its pool holds at least, for a controller of `geometry`.
    fn budget(self, geometry: &Geometry) -> (u64, u64) {
        let slots = u64::from(geometry.max_slots);
        match self {
            Self::CommandRing | Self::Scratch => (PAGE, 1),
            // Room for a second array while the first is retired.
            Self::DeviceContextArray => (DEVICE_CONTEXT_ARRAY, 2),
            Self::OutputContext => (
                DeviceContext::ENTRIES * geometry.context_stride.bytes(),
                slots,
            ),
            Self::EventRing => (
                PAGE,
                EVENT_PAGES_FIRST
                    + EVENT_PAGES_EACH * u64::from(geometry.max_interrupters.saturating_sub(1))
                    + EVENT_PAGES_SPARE,
            ),
            Self::ControlRing => (PAGE, CONTROL_PAGES_EACH * slots + CONTROL_PAGES_SPARE),
            Self::InputCopy => (PAGE, INPUT_COPIES),
            Self::PrivateRing => (PAGE, PRIVATE_ENDPOINTS * PRIVATE_PAGES_EACH),
        }
    }

    /// Where this class's pool is among the arena's.
    const fn index(self) -> usize {
        self as usize
    }
}

/// An event after which a controller provably no longer reaches memory it
/// was given: what [`DmaArena::retire`] waits for, and what
/// [`DmaArena::reclaim`] is told of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quiescence {
    /// A Host Controller Reset or Light Host Controller Reset completed: the
    /// controller holds no pointer at all (xHCI §4.2).
    Reset,
    /// The controller halted (`USBSTS.HCH`): it reaches no memory until it is
    /// run again, by which time every Event Ring it uses is the one its
    /// registers name.
    Halted,
    /// The command that released the memory completed.
    Completed(CommandId),
    /// The controller wrote its first event to the Event Ring that replaced
    /// the one this interrupter used before.
    Switched(InterrupterTarget),
}

impl Quiescence {
    /// Whether `observed` having happened means that this has.
    fn satisfied_by(self, observed: Self) -> bool {
        match (self, observed) {
            (_, Self::Reset) | (Self::Halted | Self::Switched(_), Self::Halted) => true,
            (Self::Completed(waited), Self::Completed(seen)) => waited == seen,
            (Self::Switched(waited), Self::Switched(seen)) => waited == seen,
            _ => false,
        }
    }
}

/// A command the layer placed on a controller's command ring, by the number
/// it was given there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandId(u64);

impl CommandId {
    /// The command numbered `number`.
    #[must_use]
    pub const fn new(number: u64) -> Self {
        Self(number)
    }
}

/// Why arena memory could not be had.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum ArenaError {
    /// The chunk could not supply the arena's memory.
    #[error("the arena's memory could not be taken: {0}")]
    Frames(#[from] PagingError),
    /// A controller without 64-bit addressing could not reach the arena's
    /// memory.
    #[error("arena memory ends at {0:#x}, beyond what a controller with 32-bit addresses reaches")]
    Unreachable(Iova),
    /// The class's pool has no run of that size left.
    #[error("no {0:?} memory is left")]
    Exhausted(Class),
    /// The run could not be zeroed.
    #[error("arena memory could not be zeroed: {0}")]
    Zeroing(DmaError),
    /// No run of the class is that size.
    #[error("{bytes:#x} bytes is no size of {class:?} memory")]
    Size {
        /// The class asked for.
        class: Class,
        /// The size asked for.
        bytes: u64,
    },
}

/// The memory of a controller's shadow structures, carved once from the
/// chunk.
#[derive(Debug)]
pub struct DmaArena {
    /// Where the arena's memory is reached.
    window: DirectMap,
    /// One pool per class, in the order of [`Class::ALL`].
    pools: [Pool; Class::ALL.len()],
    /// Memory waiting for a controller to be done with it.
    ///
    /// Reserved for as many entries as the pools have units, which no number
    /// of retired runs can exceed, so retiring never allocates.
    retired: Vec<(HostDma, Quiescence)>,
}

impl DmaArena {
    /// Carves the memory a controller of `geometry` needs from `frames`,
    /// which `window` reaches.
    ///
    /// # Errors
    ///
    /// [`ArenaError::Frames`] if the chunk has too little memory left, or
    /// [`ArenaError::Unreachable`] if the controller cannot address 64 bits
    /// and the memory lies above 4 GiB. Whatever was taken is given back.
    pub fn carve(
        frames: &mut Frames,
        window: DirectMap,
        geometry: &Geometry,
    ) -> Result<Self, ArenaError> {
        let mut pools: [Pool; Class::ALL.len()] = Default::default();
        for class in Class::ALL {
            let (unit, units) = class.budget(geometry);
            let pool = &mut pools[class.index()];
            if let Err(error) = pool.carve(frames, unit, units, geometry.addressing_64) {
                for pool in pools {
                    pool.give_back(frames);
                }
                return Err(error);
            }
        }
        let units = pools.iter().map(|pool| pool.used.len()).sum();
        Ok(Self {
            window,
            pools,
            retired: Vec::with_capacity(units),
        })
    }

    /// A zeroed run of `class` memory of at least `bytes` bytes.
    ///
    /// # Errors
    ///
    /// [`ArenaError::Size`] for no bytes or more than 64 KiB, or
    /// [`ArenaError::Exhausted`] if the class's pool has no run that large
    /// left.
    pub fn alloc(&mut self, class: Class, bytes: u64) -> Result<HostDma, ArenaError> {
        let pool = &mut self.pools[class.index()];
        let units = bytes
            .div_ceil(pool.unit)
            .checked_next_power_of_two()
            .filter(|&units| bytes != 0 && units <= MAX_RUN / pool.unit)
            .ok_or(ArenaError::Size { class, bytes })?;
        let (first, phys) = pool
            .take(as_usize(units))
            .ok_or(ArenaError::Exhausted(class))?;
        let dma = HostDma {
            class,
            first,
            units: as_usize(units),
            iova: bus_address(phys),
            phys,
            bytes: units * pool.unit,
            window: self.window,
        };
        if let Err(error) = dma.zero() {
            pool.put(dma.first, dma.units);
            return Err(ArenaError::Zeroing(error));
        }
        Ok(dma)
    }

    /// Takes back `dma`, to be handed out again once `until` has happened.
    pub fn retire(&mut self, dma: HostDma, until: Quiescence) {
        self.retired.push((dma, until));
    }

    /// Hands out again every run retired until something `observed` having
    /// happened implies.
    pub fn reclaim(&mut self, observed: Quiescence) {
        let pools = &mut self.pools;
        self.retired.retain(|(dma, until)| {
            let reclaimed = until.satisfied_by(observed);
            if reclaimed {
                pools[dma.class.index()].put(dma.first, dma.units);
            }
            !reclaimed
        });
    }

    /// How many runs are waiting for a controller to be done with them.
    #[cfg(test)]
    fn retired(&self) -> usize {
        self.retired.len()
    }

    /// Whether every run has been retired and reclaimed, so that the arena is
    /// as it was carved.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.retired.is_empty()
            && self
                .pools
                .iter()
                .all(|pool| pool.used.iter().all(|used| !used))
    }
}

/// The memory of one class.
#[derive(Debug, Default)]
struct Pool {
    /// Bytes in each unit, a power of two no larger than a page.
    unit: u64,
    /// Runs of frames, each naturally aligned and a power of two pages long,
    /// largest first.
    blocks: Vec<Block>,
    /// Which units are handed out or retired, numbered through the blocks in
    /// order.
    used: Box<[bool]>,
}

/// A run of frames a pool holds.
#[derive(Clone, Copy, Debug)]
struct Block {
    /// The first frame.
    frame: PhysFrame,
    /// The run is `2^order` frames long.
    order: u32,
}

impl Pool {
    /// Takes enough frames for `units` units of `unit` bytes from `frames`,
    /// as runs of distinct powers of two, largest first.
    fn carve(
        &mut self,
        frames: &mut Frames,
        unit: u64,
        units: u64,
        addressing_64: bool,
    ) -> Result<(), ArenaError> {
        self.unit = unit;
        let mut left = (unit * units).div_ceil(PAGE);
        while left != 0 {
            let order = left.ilog2();
            let frame = frames.allocate(as_usize(u64::from(order)))?;
            self.blocks.push(Block { frame, order });
            let pages = 2_u64.pow(order);
            left -= pages;
            let end = bus_address(frame.start_address() + pages * PAGE);
            if !addressing_64 && !below_4_gib(end) {
                return Err(ArenaError::Unreachable(end));
            }
        }
        let pages: u64 = self.blocks.iter().map(|block| 2_u64.pow(block.order)).sum();
        self.used = vec![false; as_usize(pages * (PAGE / unit))].into_boxed_slice();
        Ok(())
    }

    /// Gives every block back to `frames`.
    fn give_back(self, frames: &mut Frames) {
        for block in self.blocks {
            if let Err(error) = frames.release(block.frame, as_usize(u64::from(block.order))) {
                log::error!("xhci: arena memory could not be given back: {error}");
            }
        }
    }

    /// Marks the first free, naturally aligned run of `units` units used, and
    /// returns its first unit and where it lies.
    fn take(&mut self, units: usize) -> Option<(usize, PhysAddr)> {
        let mut first = 0;
        for block in &self.blocks {
            let size = as_usize(2_u64.pow(block.order) * (PAGE / self.unit));
            // Blocks are largest first, so none after this one holds the run.
            if size < units {
                return None;
            }
            for offset in (0..size).step_by(units) {
                let run = &mut self.used[first + offset..first + offset + units];
                if run.iter().all(|used| !used) {
                    run.fill(true);
                    let phys = block.frame.start_address() + offset as u64 * self.unit;
                    return Some((first + offset, phys));
                }
            }
            first += size;
        }
        None
    }

    /// Marks the run of `units` units from `first` free.
    fn put(&mut self, first: usize, units: usize) {
        self.used[first..first + units].fill(false);
    }
}

/// A run of arena memory: memory of the hypervisor's own that a controller
/// is given to read or write.
///
/// It is returned to its arena with [`DmaArena::retire`]; dropping it instead
/// leaves its run used.
#[derive(Debug)]
#[must_use = "a run is returned to its arena with `DmaArena::retire`"]
pub struct HostDma {
    /// What it is for.
    class: Class,
    /// Its first unit in its class's pool.
    first: usize,
    /// How many units it is.
    units: usize,
    /// Where a controller reaches it.
    iova: Iova,
    /// Where it is in physical memory.
    phys: PhysAddr,
    /// How long it is.
    bytes: u64,
    /// Where the hypervisor reaches it.
    window: DirectMap,
}

impl HostDma {
    /// Where a controller reaches the run.
    #[must_use]
    pub const fn iova(&self) -> Iova {
        self.iova
    }

    /// How long the run is.
    #[must_use]
    pub const fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Where in physical memory an access of `bytes` from `at` lies, if all
    /// of it is in the run.
    fn locate(&self, at: Iova, bytes: usize) -> Result<PhysAddr, DmaError> {
        let outside = DmaError::Range {
            iova: at,
            bytes: bytes as u64,
        };
        let offset = at.as_u64().checked_sub(self.iova.as_u64()).ok_or(outside)?;
        let end = offset.checked_add(bytes as u64).ok_or(outside)?;
        if end > self.bytes {
            return Err(outside);
        }
        PhysAddr::try_new(self.phys.as_u64() + offset).map_err(|_| outside)
    }

    /// Zeroes the run.
    fn zero(&self) -> Result<(), DmaError> {
        let mut at = self.iova;
        let end = self.iova.as_u64() + self.bytes;
        while at.as_u64() < end {
            let piece = (end - at.as_u64()).min(PAGE);
            self.write(at, &ZEROES[..as_usize(piece)])?;
            at = Iova::new(at.as_u64() + piece);
        }
        Ok(())
    }
}

impl DmaSpace for HostDma {
    fn read(&self, at: Iova, into: &mut [u8]) -> Result<(), DmaError> {
        let phys = self.locate(at, into.len())?;
        // SAFETY: the range lies in frames the chunk's allocator handed to
        // this run's arena alone and never takes back, so it is RAM no Rust
        // reference covers and no other allocation reaches. A controller may
        // write it meanwhile, which the window's accesses to memory outside
        // Rust allocations allow.
        unsafe { self.window.read(phys, into) }.map_err(|error| unreachable(at, error))
    }

    fn write(&self, at: Iova, from: &[u8]) -> Result<(), DmaError> {
        let phys = self.locate(at, from.len())?;
        // SAFETY: as for `read`; the run is this handle's alone to write, and
        // what a controller reads of it meanwhile is its own affair.
        unsafe { self.window.write(phys, from) }.map_err(|error| unreachable(at, error))
    }
}

/// The address a controller reaches the physical address `phys` at.
///
/// With nothing between a controller and memory, the two have the same value.
fn bus_address(phys: PhysAddr) -> Iova {
    Iova::new(phys.as_u64())
}

/// Whether memory ending just before `end` is reachable with 32-bit
/// addresses.
fn below_4_gib(end: Iova) -> bool {
    end.as_u64() <= 1 + u64::from(u32::MAX)
}

/// What a window that does not reach a run means to an access at `at`.
fn unreachable(at: Iova, error: PagingError) -> DmaError {
    DmaError::Unreachable {
        iova: at,
        error: MemoryError::Paging(error),
    }
}

#[cfg(test)]
mod tests {
    //! The arena, carved from host memory standing in for the chunk.

    extern crate std;

    use alloc::{
        alloc::{Layout, alloc_zeroed, dealloc},
        vec::Vec,
    };

    use paging::{DirectMap, Frames, chunk};
    use proptest::{prelude::*, sample::Index};
    use x86_64::{PhysAddr, VirtAddr};

    use super::{
        ArenaError, Class, CommandId, DmaArena, HostDma, MAX_RUN, Quiescence, below_4_gib,
    };
    use crate::{
        DmaError, DmaSpace, Iova,
        hc::Geometry,
        iova::assert_batches_are_whole,
        layout::{ContextStride, InterrupterTarget},
    };

    /// Host memory standing in for the reserved chunk, given back when
    /// dropped — after every arena and run carved from it, which each test
    /// declares after it.
    struct Chunk {
        /// Where it begins.
        base: *mut u8,
        /// How it was allocated.
        layout: Layout,
        /// Its frames.
        frames: Frames,
        /// The window onto it, at physical address 0.
        window: DirectMap,
    }

    impl Chunk {
        /// A zeroed chunk.
        fn new() -> Self {
            let size = usize::try_from(chunk::CHUNK_SIZE).expect("a chunk fits a host pointer");
            let align = usize::try_from(chunk::CHUNK_ALIGN).expect("an alignment fits");
            let layout = Layout::from_size_align(size, align).expect("a chunk layout");
            // SAFETY: the layout is of a non-zero size.
            let base = unsafe { alloc_zeroed(layout) };
            assert!(!base.is_null(), "the test chunk could not be allocated");
            let window =
                DirectMap::new(VirtAddr::from_ptr(base), chunk::CHUNK_SIZE).expect("a window");
            // SAFETY: the run was just allocated, is a whole chunk long and
            // chunk aligned, is reached through a window that begins at its
            // first byte, and is freed only when this is dropped, after
            // everything carved from it.
            let frames = unsafe { Frames::create(PhysAddr::new(0), window) }.expect("an allocator");
            Self {
                base,
                layout,
                frames,
                window,
            }
        }

        /// An arena for a controller of `geometry`.
        fn arena(&mut self, geometry: &Geometry) -> DmaArena {
            DmaArena::carve(&mut self.frames, self.window, geometry).expect("an arena")
        }
    }

    impl Drop for Chunk {
        fn drop(&mut self) {
            // SAFETY: allocated in `new` with this layout, and nothing carved
            // from it outlives this.
            unsafe { dealloc(self.base, self.layout) };
        }
    }

    /// A controller with `slots` slots and `interrupters` interrupters.
    fn geometry(slots: u8, interrupters: u16, stride: ContextStride) -> Geometry {
        Geometry {
            operational: 0x20,
            runtime: 0x600,
            doorbells: 0x800,
            max_slots: slots,
            max_interrupters: interrupters,
            max_ports: 4,
            addressing_64: true,
            context_stride: stride,
        }
    }

    /// Runs of `bytes` of `class` taken until none is left.
    fn drain(arena: &mut DmaArena, class: Class, bytes: u64) -> Vec<HostDma> {
        let mut taken = Vec::new();
        loop {
            match arena.alloc(class, bytes) {
                Ok(dma) => taken.push(dma),
                Err(error) => {
                    assert_eq!(error, ArenaError::Exhausted(class));
                    return taken;
                }
            }
        }
    }

    #[test]
    fn every_class_holds_its_budget() {
        let mut chunk = Chunk::new();
        let mut arena = chunk.arena(&geometry(64, 8, ContextStride::Bytes64));
        let page = 4096;
        for (class, bytes, at_least) in [
            (Class::CommandRing, page, 1),
            (Class::DeviceContextArray, 2048, 2),
            (Class::OutputContext, 2048, 64),
            (Class::EventRing, page, 16 + 4 * 7 + 32),
            (Class::ControlRing, page, 2 * 64 + 32),
            (Class::InputCopy, page, 4),
            (Class::PrivateRing, page, 16),
            (Class::Scratch, page, 1),
        ] {
            let taken = drain(&mut arena, class, bytes);
            assert!(taken.len() >= at_least, "{class:?}: {} runs", taken.len());
            for dma in taken {
                arena.retire(dma, Quiescence::Reset);
            }
        }
        arena.reclaim(Quiescence::Reset);
        assert!(arena.is_idle());
    }

    #[test]
    fn output_contexts_follow_the_context_size() {
        let mut chunk = Chunk::new();
        let mut arena = chunk.arena(&geometry(4, 1, ContextStride::Bytes32));
        let dma = arena.alloc(Class::OutputContext, 1024).expect("a context");
        assert_eq!(dma.bytes(), 1024);
        let rest = drain(&mut arena, Class::OutputContext, 1024);
        assert_eq!(rest.len(), 3);
    }

    #[test]
    fn a_run_is_zeroed_however_it_was_left() {
        let mut chunk = Chunk::new();
        let mut arena = chunk.arena(&geometry(4, 1, ContextStride::Bytes32));
        let dma = arena.alloc(Class::Scratch, 4096).expect("scratch");
        let at = dma.iova();
        dma.write(at, &[0xA5; 4096]).expect("write");
        arena.retire(dma, Quiescence::Halted);
        arena.reclaim(Quiescence::Halted);
        let dma = arena.alloc(Class::Scratch, 4096).expect("scratch again");
        assert_eq!(dma.iova(), at);
        let mut bytes = [0xFF; 4096];
        dma.read(at, &mut bytes).expect("read");
        assert!(bytes.iter().all(|&byte| byte == 0));
        arena.retire(dma, Quiescence::Reset);
    }

    #[test]
    fn no_run_is_empty_or_longer_than_a_ring_segment() {
        let mut chunk = Chunk::new();
        let mut arena = chunk.arena(&geometry(4, 1, ContextStride::Bytes32));
        for bytes in [0, MAX_RUN + 1, u64::MAX] {
            assert_eq!(
                arena.alloc(Class::EventRing, bytes).map(|dma| dma.bytes()),
                Err(ArenaError::Size {
                    class: Class::EventRing,
                    bytes
                })
            );
        }
        let dma = arena
            .alloc(Class::EventRing, MAX_RUN)
            .expect("a whole segment");
        assert_eq!(dma.bytes(), MAX_RUN);
        arena.retire(dma, Quiescence::Reset);
    }

    #[test]
    fn a_run_refuses_an_access_outside_it() {
        let mut chunk = Chunk::new();
        let mut arena = chunk.arena(&geometry(4, 1, ContextStride::Bytes32));
        let dma = arena.alloc(Class::Scratch, 4096).expect("scratch");
        let start = dma.iova();
        let outside = |iova, bytes| Err(DmaError::Range { iova, bytes });
        let end = start.checked_add(4096).expect("an end");
        assert_eq!(dma.read_u64(end), outside(end, 8));
        let before = Iova::new(start.as_u64() - 8);
        assert_eq!(dma.read_u64(before), outside(before, 8));
        let last = Iova::new(end.as_u64() - 8);
        assert_eq!(
            dma.write(last, &[0; 16]),
            outside(last, 16).map(|_: u64| ())
        );
        assert_eq!(dma.read_u64(last), Ok(0));
        arena.retire(dma, Quiescence::Reset);
    }

    #[test]
    fn a_reader_never_sees_part_of_a_batch_published_to_a_run() {
        let mut chunk = Chunk::new();
        let mut arena = chunk.arena(&geometry(4, 1, ContextStride::Bytes32));
        let dma = arena.alloc(Class::EventRing, 4096).expect("a ring");
        assert_batches_are_whole(&dma, dma.iova());
        arena.retire(dma, Quiescence::Reset);
    }

    #[test]
    fn only_controllers_with_64_bit_addresses_reach_past_4_gib() {
        assert!(below_4_gib(Iova::new(0x1_0000_0000)));
        assert!(!below_4_gib(Iova::new(0x1_0000_1000)));
    }

    /// What an arena is asked to do.
    #[derive(Clone, Debug)]
    enum Op {
        /// Hand out a run of a class, by its index in `Class::ALL`.
        Alloc(usize, u64),
        /// Retire one of the runs handed out.
        Retire(Index, Quiescence),
        /// Tell the arena something happened.
        Reclaim(Quiescence),
    }

    /// Any event an arena waits for, among a few commands and interrupters.
    fn quiescence() -> impl Strategy<Value = Quiescence> {
        prop_oneof![
            1 => Just(Quiescence::Reset),
            3 => Just(Quiescence::Halted),
            4 => (0..4_u64).prop_map(|number| Quiescence::Completed(CommandId::new(number))),
            4 => (0..3_u16).prop_map(|index| {
                Quiescence::Switched(InterrupterTarget::new(index).expect("an interrupter"))
            }),
        ]
    }

    /// Any request.
    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            4 => (0..Class::ALL.len(), 1..=0x1_2000_u64).prop_map(|(class, bytes)| Op::Alloc(class, bytes)),
            3 => (any::<Index>(), quiescence()).prop_map(|(index, until)| Op::Retire(index, until)),
            2 => quiescence().prop_map(Op::Reclaim),
        ]
    }

    /// Whether `observed` having happened means a controller is done with
    /// memory retired until `until`.
    fn implies(observed: Quiescence, until: Quiescence) -> bool {
        match observed {
            Quiescence::Reset => true,
            Quiescence::Halted => matches!(until, Quiescence::Halted | Quiescence::Switched(_)),
            Quiescence::Completed(_) | Quiescence::Switched(_) => until == observed,
        }
    }

    /// The bytes `[start, end)` a run occupies.
    fn span(dma: &HostDma) -> (u64, u64) {
        (dma.iova().as_u64(), dma.iova().as_u64() + dma.bytes())
    }

    proptest! {
        #[test]
        fn runs_never_overlap_and_return_only_when_the_controller_is_done(
            ops in prop::collection::vec(op(), 1..200)
        ) {
            let mut chunk = Chunk::new();
            let mut arena = chunk.arena(&geometry(4, 2, ContextStride::Bytes32));
            let mut live: Vec<HostDma> = Vec::new();
            let mut retired: Vec<((u64, u64), Quiescence)> = Vec::new();
            for op in ops {
                match op {
                    Op::Alloc(class, bytes) => {
                        let class = Class::ALL[class];
                        let dma = match arena.alloc(class, bytes) {
                            Ok(dma) => dma,
                            Err(ArenaError::Exhausted(_)) => continue,
                            Err(error) => {
                                prop_assert!(bytes > MAX_RUN, "{error}");
                                continue;
                            }
                        };
                        let (start, end) = span(&dma);
                        prop_assert!(dma.bytes() >= bytes && dma.bytes().is_power_of_two());
                        prop_assert!(dma.bytes() >= 64 && start % dma.bytes() == 0);
                        prop_assert_eq!(start / MAX_RUN, (end - 1) / MAX_RUN);
                        for (other_start, other_end) in live
                            .iter()
                            .map(span)
                            .chain(retired.iter().map(|&(span, _)| span))
                        {
                            prop_assert!(end <= other_start || other_end <= start);
                        }
                        prop_assert_eq!(dma.read_u64(dma.iova()), Ok(0));
                        let last = Iova::new(end - 8);
                        prop_assert_eq!(dma.read_u64(last), Ok(0));
                        dma.write(dma.iova(), &[0xFF; 8]).expect("write");
                        dma.write(last, &[0xFF; 8]).expect("write");
                        live.push(dma);
                    }
                    Op::Retire(index, until) => {
                        if live.is_empty() {
                            continue;
                        }
                        let dma = live.swap_remove(index.index(live.len()));
                        retired.push((span(&dma), until));
                        arena.retire(dma, until);
                    }
                    Op::Reclaim(observed) => {
                        retired.retain(|&(_, until)| !implies(observed, until));
                        arena.reclaim(observed);
                        prop_assert_eq!(arena.retired(), retired.len());
                    }
                }
            }
            for dma in live {
                arena.retire(dma, Quiescence::Completed(CommandId::new(9)));
            }
            arena.reclaim(Quiescence::Reset);
            prop_assert!(arena.is_idle());
        }
    }
}
