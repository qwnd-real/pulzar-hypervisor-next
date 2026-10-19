//! What the emulator is allowed to touch, as narrow traits rather than as the
//! hypervisor's own types.
//!
//! Every module below this one works through [`Cpu`] and [`Guest`]. Neither
//! adds a layer for its own sake: they exist because the two things an emulator
//! acts on — a register file and a guest's memory — are reachable in production
//! only from a live virtual processor on a machine running a guest, and a great
//! deal of what this crate has to get exactly right is arithmetic that has
//! nothing to do with either.
//!
//! # What this buys, and what it costs
//!
//! It buys the whole of the test suite. Partial-register merge rules, address
//! wrapping at three address sizes, span planning across a page boundary, the
//! order of operations when a device read is followed by a failing store: all
//! of it is decided by code that now runs on the host against a register file
//! that is an array and a guest memory that is a map.
//!
//! It costs nothing at runtime. Every caller is generic over these traits and
//! monomorphizes to one implementation in the hypervisor image, so a call
//! through `Cpu` is the same direct call to [`Vcpu`] it was when the type was
//! named — there is no dynamic dispatch anywhere in this crate.
//!
//! # The vector registers are part of this, deliberately
//!
//! The guest's vector state is not in a control block; it is still in the
//! processor. That makes reading it the one operation here that is inherently
//! assembly, and putting it behind this trait is what confines that assembly to
//! a single implementation — so the emulator's own logic about *which* register
//! to read, and how much of it a move touches, is tested on the host without
//! executing a vector instruction at all.

use memory::{Access, Addressing, GuestPhysical, MemoryError, Segment, Written};
use npt::RegionTag;
use svm::SaveArea;
use x86_64::PhysAddr;

use crate::{
    value::{WIDEST, Width},
    xmm,
    xmm::Vector,
};

/// The register file an instruction is performed against.
///
/// Implemented by [`Vcpu`](vcpu::Vcpu) for the hypervisor and by a plain struct
/// for the tests. The methods are the architecture's own vocabulary — a
/// four-bit register number, the saved state, the vector registers — and not a
/// convenience layer over it: everything about *what* those numbers mean lives
/// in [`crate::gpr`], where it is one implementation rather than one per
/// backend.
pub(crate) trait Cpu {
    /// What the guest has in the register a four-bit number names.
    fn gpr(&self, number: u8) -> u64;

    /// Puts a value in the register a four-bit number names.
    ///
    /// The whole sixty-four bits. Partial-register rules are applied before
    /// this is reached, because they are the same rules for every backend.
    fn set_gpr(&mut self, number: u8, value: u64);

    /// The state the guest stopped in.
    fn save(&self) -> &SaveArea;

    /// The same, to write.
    fn save_mut(&mut self) -> &mut SaveArea;

    /// The cached register an access through `segment` is checked against.
    ///
    /// Out of the saved state unless an implementation keeps some of them
    /// elsewhere — which the hypervisor's does for `FS` and `GS`, two of the
    /// registers `VMLOAD` carries.
    fn segment(&self, segment: Segment) -> &svm::Segment {
        crate::segment::cached(self.save(), segment)
    }

    /// The instruction bytes the processor already fetched, if it left them.
    ///
    /// Empty where it did not, which is not a failure: it means the instruction
    /// has to be read back out of the guest, which is what [`crate::decode`]
    /// does next.
    fn fetched(&self) -> &[u8];

    /// Debug controls not saved by the ordinary SVM context switch.
    fn debug_state(&self) -> crate::retire::DebugState;

    /// Publishes interruptibility and debug changes made at retirement.
    fn retired(&mut self, completed: bool, debug: bool);

    /// What the guest has in one of its vector registers.
    fn vector(&self, register: Vector) -> [u8; WIDEST];

    /// Puts a value in one of the guest's vector registers.
    fn set_vector(&mut self, register: Vector, value: [u8; WIDEST]);
}

/// A guest's memory, at the addresses the guest itself uses.
///
/// Narrower than [`Linear`](memory::Linear) on purpose: this crate translates,
/// reads and writes, and does nothing else to a guest's memory. Anything the
/// trait does not offer is something the emulator has no business doing.
///
/// The one thing here that is not memory is [`Guest::device`], and it is here
/// because this is the handle onto the nested tables: they hold the one record
/// of which region of a guest's memory something other than the hardware
/// answers for, and an emulated access has to ask before it decides where its
/// operand is.
pub(crate) trait Guest {
    /// Where a linear address lands in the guest's physical memory.
    ///
    /// # Errors
    ///
    /// Whatever walking the guest's own tables reports.
    fn translate(&self, linear: u64, access: Access) -> Result<PhysAddr, MemoryError>;

    /// Records guest paging effects immediately before a device access.
    /// Ordinary memory reads and writes already record their own effects.
    fn touch(&self, linear: u64, width: Width, access: Access) -> Result<(), MemoryError>;

    /// Copies `into.len()` bytes of the guest's memory.
    ///
    /// # Errors
    ///
    /// As [`Guest::translate`], and whatever reaching the memory reports.
    fn read(&self, linear: u64, into: &mut [u8]) -> Result<(), MemoryError>;

    /// Fetches only instruction bytes, checking execute permissions.
    fn fetch(&self, linear: u64, into: &mut [u8]) -> Result<(), MemoryError>;

    /// Copies `from.len()` bytes into the guest's memory.
    ///
    /// # Errors
    ///
    /// As [`Guest::read`].
    fn write(&self, linear: u64, from: &[u8]) -> Result<Written, MemoryError>;

    /// Holds a small RAM destination before an irreversible source read.
    fn write_generated<const N: usize>(
        &self,
        linear: u64,
        generate: impl FnOnce() -> [u8; N],
    ) -> Result<Written, MemoryError>;

    /// Whether a write of this width there would be committed rather than
    /// discarded.
    ///
    /// Asked before an irreversible read, so that a destination which would
    /// refuse the write is discovered while refusing still costs nothing. The
    /// answer is about the whole span, because a write is all-or-nothing: one
    /// unwritable byte discards the lot.
    ///
    /// # Errors
    ///
    /// As [`Guest::translate`].
    fn writable(&self, linear: u64, width: Width) -> Result<bool, MemoryError>;

    /// Makes the aligned word at `linear` — a doubleword where `width` says
    /// so, a quadword otherwise — say `new` where it still says `old`, in one
    /// locked compare-exchange, and answers whether it did.
    ///
    /// # Errors
    ///
    /// As [`Guest::translate`], and whatever reaching the memory reports.
    fn replace(&self, linear: u64, width: Width, old: u64, new: u64) -> Result<bool, MemoryError>;

    /// How this guest translates: its mode, its segment bases and its address
    /// widths.
    fn addressing(&self) -> &Addressing;

    /// The region something other than the hardware answers for that a guest
    /// physical address is in, and how far into the region the address is, or
    /// `None` if the hardware answers for it.
    ///
    /// Both descriptions of such a region answer: one whose accesses fault so
    /// that this crate performs them, and one a processor serves itself and
    /// reports back only what it declines. Which of the two says how an access
    /// arrived here, not what answers for it.
    ///
    /// How far in is the memory's own answer rather than an address minus
    /// where the region begins, because the address may not be in the space
    /// the region was registered in: a guest's guest's physical address is
    /// somewhere in the guest's only through the guest's tables.
    fn device(&self, gpa: PhysAddr) -> Option<(RegionTag, u64)>;
}

/// The hypervisor's own virtual processor, which is the only implementation
/// anything outside the tests ever sees.
impl Cpu for vcpu::Vcpu {
    fn gpr(&self, number: u8) -> u64 {
        Self::gpr(self, number)
    }

    fn set_gpr(&mut self, number: u8, value: u64) {
        Self::set_gpr(self, number, value);
    }

    fn save(&self) -> &SaveArea {
        Self::save(self)
    }

    fn save_mut(&mut self) -> &mut SaveArea {
        Self::save_mut(self)
    }

    /// `FS` and `GS` out of the virtual processor's own block, where the
    /// registers `VMLOAD` carries live whichever block is running; the rest
    /// out of the saved state of the guest that exited.
    fn segment(&self, segment: Segment) -> &svm::Segment {
        match segment {
            Segment::Fs => self.vmload_set().fs(),
            Segment::Gs => self.vmload_set().gs(),
            _ => crate::segment::cached(self.save(), segment),
        }
    }

    fn fetched(&self) -> &[u8] {
        self.control().fetched_instruction()
    }

    fn debug_state(&self) -> crate::retire::DebugState {
        crate::retire::state(self)
    }

    fn retired(&mut self, completed: bool, debug: bool) {
        crate::retire::published(self, completed, debug);
    }

    /// Straight out of the processor, because that is where the guest's vector
    /// state still is — nothing saved it on the way out of the guest.
    fn vector(&self, register: Vector) -> [u8; WIDEST] {
        xmm::read(register)
    }

    /// Straight into the processor, which *is* the guest's register changing.
    fn set_vector(&mut self, register: Vector, value: [u8; WIDEST]) {
        xmm::write(register, value);
    }
}

impl<P: GuestPhysical> Guest for memory::Linear<'_, P> {
    fn write_generated<const N: usize>(
        &self,
        linear: u64,
        generate: impl FnOnce() -> [u8; N],
    ) -> Result<Written, MemoryError> {
        Self::write_generated(self, linear, generate)
    }

    fn translate(&self, linear: u64, access: Access) -> Result<PhysAddr, MemoryError> {
        Self::translate_access(self, linear, access)
    }

    fn touch(&self, linear: u64, width: Width, access: Access) -> Result<(), MemoryError> {
        Self::touch(self, linear, width.bytes(), access)
    }

    fn read(&self, linear: u64, into: &mut [u8]) -> Result<(), MemoryError> {
        Self::read(self, linear, into)
    }

    fn fetch(&self, linear: u64, into: &mut [u8]) -> Result<(), MemoryError> {
        Self::fetch(self, linear, into)
    }

    fn write(&self, linear: u64, from: &[u8]) -> Result<Written, MemoryError> {
        Self::write(self, linear, from)
    }

    fn writable(&self, linear: u64, width: Width) -> Result<bool, MemoryError> {
        Self::writable(self, linear, width.bytes())
    }

    fn replace(&self, linear: u64, width: Width, old: u64, new: u64) -> Result<bool, MemoryError> {
        let gpa = Self::translate_access(self, linear, Access::Write)?;
        let physical = self.physical();
        if width == Width::Long {
            let narrow = |value: u64| u32::try_from(value & Width::Long.mask()).unwrap_or(0);
            GuestPhysical::replace32(&physical, gpa, narrow(old), narrow(new))
        } else {
            GuestPhysical::replace64(&physical, gpa, old, new)
        }
    }

    fn addressing(&self) -> &Addressing {
        Self::addressing(self)
    }

    fn device(&self, gpa: PhysAddr) -> Option<(RegionTag, u64)> {
        self.physical().device(gpa)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use alloc::{collections::BTreeMap, vec, vec::Vec};
    use core::cell::{Cell, RefCell};

    use memory::{Access, Addressing, MemoryError, Written};
    use npt::{Answered, RegionTag};
    use svm::{SaveArea, SegmentAttributes};
    use x86_64::PhysAddr;

    use super::{Cpu, Guest};
    use crate::{
        value::{WIDEST, Width},
        xmm::Vector,
    };

    /// A register file that is an array, standing in for one that is a control
    /// block on a processor running a guest.
    ///
    /// The two registers a state-save area really holds are held there here
    /// too, because which side of that split a register falls on is exactly
    /// the sort of thing a merge rule can get wrong.
    #[derive(Clone, Debug)]
    pub(crate) struct Machine {
        registers: [u64; 16],
        save: SaveArea,
        vectors: [[u8; WIDEST]; 16],
        fetched: Vec<u8>,
        /// Test debug state, standing in for the live processor registers.
        pub(crate) debug: crate::retire::DebugState,
    }

    /// Which encoded number the accumulator is, being one of the two the save
    /// area holds rather than the register block.
    const RAX: u8 = 0;
    /// Which encoded number the stack pointer is, being the other.
    const RSP: u8 = 4;
    /// Bits of an encoded register number that name a register, as the
    /// architecture reports them.
    const NUMBER: u8 = 0xF;

    impl Default for Machine {
        fn default() -> Self {
            Self {
                registers: [0; 16],
                save: {
                    let mut save = SaveArea::zeroed();
                    let data = svm::Segment {
                        selector: 0,
                        attributes: SegmentAttributes::new()
                            .with_kind(3)
                            .with_descriptor(true)
                            .with_present(true),
                        limit: u32::from(u16::MAX),
                        base: 0,
                    };
                    save.cs = data;
                    save.ds = data;
                    save.es = data;
                    save.ss = data;
                    save.fs = data;
                    save.gs = data;
                    save
                },
                vectors: [[0; WIDEST]; 16],
                fetched: Vec::new(),
                debug: crate::retire::DebugState::default(),
            }
        }
    }

    impl Machine {
        /// A machine executing 64-bit code with paging on, which is what almost
        /// every test wants and none of them should have to spell.
        pub(crate) fn long_mode() -> Self {
            let mut machine = Self::default();
            machine.save.cs.attributes = machine.save.cs.attributes.with_kind(11).with_long(true);
            machine.save.cr0 = PG | PE;
            machine.save.cr4 = PAE;
            machine.save.efer = LMA;
            machine
        }

        /// A machine executing 32-bit protected-mode code with paging on.
        pub(crate) fn protected() -> Self {
            let mut machine = Self::default();
            machine.save.cs.attributes = machine
                .save
                .cs
                .attributes
                .with_kind(11)
                .with_default_size(true);
            for segment in [
                &mut machine.save.cs,
                &mut machine.save.ds,
                &mut machine.save.es,
                &mut machine.save.ss,
                &mut machine.save.fs,
                &mut machine.save.gs,
            ] {
                segment.limit = u32::MAX;
            }
            machine.save.cr0 = PG | PE;
            machine
        }

        /// A machine executing 16-bit code with no paging at all.
        pub(crate) fn real() -> Self {
            Self::default()
        }

        /// Where the guest is stopped.
        pub(crate) const fn at(mut self, rip: u64) -> Self {
            self.save.rip = rip;
            self
        }

        /// The same machine with the direction flag set, so the string
        /// instructions count downwards.
        pub(crate) const fn backwards(mut self) -> Self {
            self.save.rflags |= DIRECTION;
            self
        }

        /// The same machine with these bytes already fetched by the processor,
        /// as a control block carries them after a nested page fault.
        ///
        /// Named apart from [`Cpu::fetched`] deliberately: one puts bytes there
        /// and the other reads them back, and a builder that shadowed the trait
        /// method would make which of the two a call site meant depend on how
        /// many arguments it happened to pass.
        pub(crate) fn with_fetched(mut self, bytes: &[u8]) -> Self {
            self.fetched = bytes.to_vec();
            self
        }

        /// How this machine translates, which is what a guest memory is built
        /// from.
        pub(crate) fn addressing(&self) -> Addressing {
            Addressing::from_save(&self.save)
        }
    }

    /// Bit of `CR0` that enables protected mode.
    const PE: u64 = 1;
    /// Bit of `CR0` that turns the guest's own page tables on.
    const PG: u64 = 1 << 31;
    /// Bit of `CR4` that widens a page table entry and adds a level.
    const PAE: u64 = 1 << 5;
    /// Bit of `EFER` that says the processor really is in long mode.
    const LMA: u64 = 1 << 10;
    /// Bit of the flags that says the index registers count downwards.
    const DIRECTION: u64 = 1 << 10;

    impl Cpu for Machine {
        fn gpr(&self, number: u8) -> u64 {
            match number & NUMBER {
                RAX => self.save.rax,
                RSP => self.save.rsp,
                number => self.registers[usize::from(number)],
            }
        }

        fn set_gpr(&mut self, number: u8, value: u64) {
            match number & NUMBER {
                RAX => self.save.rax = value,
                RSP => self.save.rsp = value,
                number => self.registers[usize::from(number)] = value,
            }
        }

        fn save(&self) -> &SaveArea {
            &self.save
        }

        fn save_mut(&mut self) -> &mut SaveArea {
            &mut self.save
        }

        fn fetched(&self) -> &[u8] {
            &self.fetched
        }

        fn debug_state(&self) -> crate::retire::DebugState {
            self.debug
        }

        fn retired(&mut self, completed: bool, _debug: bool) {
            if completed {
                self.debug.shadow = false;
            }
        }

        fn vector(&self, register: Vector) -> [u8; WIDEST] {
            self.vectors[usize::from(register.number())]
        }

        fn set_vector(&mut self, register: Vector, value: [u8; WIDEST]) {
            self.vectors[usize::from(register.number())] = value;
        }
    }

    /// Bytes in the smallest page, which is the granularity everything about a
    /// guest's memory is decided at.
    pub(crate) const PAGE: u64 = 4096;

    /// A guest's memory that is a map from page to contents, standing in for
    /// one reached through two levels of page table.
    ///
    /// Translation is deliberately not the identity. Each page is given a
    /// physical address unrelated to its linear one, so that code which
    /// conflates the two — or which assumes the page after a linear page is
    /// the physical page after it — fails here rather than on a machine.
    ///
    /// The pages sit behind a cell because a guest's memory is written through
    /// a shared reference: the real one is a handle onto tables the
    /// hypervisor reaches, not something the emulator owns exclusively.
    #[derive(Debug, Default)]
    pub(crate) struct Memory {
        pages: RefCell<BTreeMap<u64, Page>>,
        addressing: Option<Addressing>,
        /// Which regions something other than the hardware answers for, as the
        /// nested tables would record them.
        ///
        /// Told separately from the set of devices, because that is how the two
        /// really are: this stands in for the tables, which are the one record
        /// of where a region is, and what answers for one is recorded
        /// elsewhere under the name they both use.
        regions: Vec<Answered>,
        /// How many times a linear address has been translated.
        ///
        /// A real translation is a walk of the guest's own page tables, which
        /// is the dominant cost of emulating anything and the thing a
        /// repeated instruction must not pay per element. Counting them
        /// is what lets a test assert that it does not.
        walks: Cell<usize>,
        fetches: RefCell<Vec<u64>>,
        fetch_fault_bit: u32,
        touches: RefCell<Vec<(u64, Width, Access)>>,
        refused_touch: Option<(u64, u32)>,
        /// Bytes another processor writes at an address just before the next
        /// compare-exchange there, once.
        race: RefCell<Option<(u64, Vec<u8>)>>,
    }

    /// One page of a guest's memory: where it really is, what is in it, and
    /// what the guest may do to it.
    #[derive(Clone, Debug)]
    struct Page {
        gpa: u64,
        bytes: Vec<u8>,
        writable: bool,
        executable: bool,
    }

    impl Memory {
        /// A guest with nothing described at all, translating the way that
        /// machine does.
        pub(crate) fn new(machine: &Machine) -> Self {
            Self {
                pages: RefCell::new(BTreeMap::new()),
                addressing: Some(machine.addressing()),
                regions: Vec::new(),
                walks: Cell::new(0),
                fetches: RefCell::new(Vec::new()),
                fetch_fault_bit: {
                    use x86_64::registers::{control::Cr4Flags, model_specific::EferFlags};
                    let save = machine.save();
                    if save.cr4 & Cr4Flags::SUPERVISOR_MODE_EXECUTION_PROTECTION.bits() != 0
                        || (save.cr4 & Cr4Flags::PHYSICAL_ADDRESS_EXTENSION.bits() != 0
                            && save.efer & EferFlags::NO_EXECUTE_ENABLE.bits() != 0)
                    {
                        16
                    } else {
                        0
                    }
                },
                touches: RefCell::new(Vec::new()),
                refused_touch: None,
                race: RefCell::new(None),
            }
        }

        /// Has another processor write `bytes` at `linear` just before the
        /// next compare-exchange there.
        pub(crate) fn racing(&mut self, linear: u64, bytes: &[u8]) -> &mut Self {
            *self.race.borrow_mut() = Some((linear, bytes.to_vec()));
            self
        }

        /// Records where each region something other than the hardware answers
        /// for is, as the nested tables would.
        pub(crate) fn describing(&mut self, regions: Vec<Answered>) -> &mut Self {
            self.regions = regions;
            self
        }

        /// Describes one page, at a guest physical address of this map's
        /// choosing.
        ///
        /// The address is derived from the linear page number by a fixed
        /// scattering rather than by adding a constant, so neighbouring linear
        /// pages are not neighbouring physical ones.
        pub(crate) fn map(&mut self, linear: u64) -> &mut Self {
            self.map_at(linear, scattered(linear))
        }

        /// Describes one page at a chosen guest physical address, for the tests
        /// that care which region a byte lands in.
        pub(crate) fn map_at(&mut self, linear: u64, gpa: u64) -> &mut Self {
            self.pages.borrow_mut().insert(
                linear / PAGE,
                Page {
                    gpa,
                    bytes: vec![0; as_usize(PAGE)],
                    writable: true,
                    executable: true,
                },
            );
            self
        }

        /// Describes one page the guest may read and not write.
        pub(crate) fn map_read_only(&mut self, linear: u64) -> &mut Self {
            self.map(linear);
            if let Some(page) = self.pages.borrow_mut().get_mut(&(linear / PAGE)) {
                page.writable = false;
            }
            self
        }

        /// Denies instruction fetches from an already-described page.
        pub(crate) fn no_execute(&mut self, linear: u64) {
            self.pages
                .borrow_mut()
                .get_mut(&(linear / PAGE))
                .expect("described code page")
                .executable = false;
        }

        /// The addresses actually requested by the fallback instruction fetch.
        pub(crate) fn fetches(&self) -> Vec<u64> {
            self.fetches.borrow().clone()
        }

        /// Puts bytes in the guest's memory, describing whatever pages they
        /// cross.
        pub(crate) fn fill(&mut self, linear: u64, bytes: &[u8]) -> &mut Self {
            for (offset, byte) in bytes.iter().enumerate() {
                let at = linear.wrapping_add(offset as u64);
                if !self.pages.borrow().contains_key(&(at / PAGE)) {
                    self.map(at);
                }
                let mut pages = self.pages.borrow_mut();
                let page = pages.get_mut(&(at / PAGE)).expect("just described");
                page.bytes[as_usize(at % PAGE)] = *byte;
            }
            self
        }

        /// What the guest has at an address, as far as `bytes`.
        pub(crate) fn peek(&self, linear: u64, bytes: usize) -> Vec<u8> {
            let mut into = vec![0; bytes];
            self.read(linear, &mut into).expect("described memory");
            into
        }

        /// Where a linear page was put, for the tests that need the address a
        /// region has to cover.
        pub(crate) fn gpa_of(&self, linear: u64) -> u64 {
            self.pages
                .borrow()
                .get(&(linear / PAGE))
                .map(|page| page.gpa + linear % PAGE)
                .expect("the page must be described")
        }

        /// How many page-table walks have been made so far.
        pub(crate) fn walks(&self) -> usize {
            self.walks.get()
        }

        /// The paging effects requested before actual device transactions.
        pub(crate) fn touches(&self) -> Vec<(u64, Width, Access)> {
            self.touches.borrow().clone()
        }

        /// Makes a paging-effect update fail with architectural metadata.
        pub(crate) fn refuse_touch(&mut self, linear: u64, error_code: u32) {
            self.refused_touch = Some((linear, error_code));
        }

        /// Forgets the count, so a test can measure one phase of a run.
        pub(crate) fn forget_walks(&self) {
            self.walks.set(0);
        }

        /// Whether every byte of a range is the guest's to write.
        fn writable(&self, linear: u64, bytes: usize) -> Result<bool, MemoryError> {
            let pages = self.pages.borrow();
            (0..bytes as u64).try_fold(true, |allowed, offset| {
                let at = linear.wrapping_add(offset);
                let page = pages
                    .get(&(at / PAGE))
                    .ok_or_else(|| page_fault(self, at, Access::Write))?;
                Ok(allowed && page.writable)
            })
        }
    }

    /// An access-aware missing-page fault in the test memory model.
    fn page_fault(memory: &Memory, linear: u64, access: Access) -> MemoryError {
        MemoryError::PageFault {
            linear,
            error_code: if access == Access::Write { 2 } else { 0 }
                | if memory.addressing().cpl() == 3 { 4 } else { 0 },
        }
    }

    /// Where a linear page is put, as a function of which page it is.
    ///
    /// Deliberately not monotonic: page `n + 1` does not follow page `n`, so
    /// nothing can accidentally rely on a linear span being physically
    /// contiguous.
    fn scattered(linear: u64) -> u64 {
        const BASE: u64 = 0x4000_0000;
        const STRIDE: u64 = 0x10 * PAGE;
        BASE + (linear / PAGE).wrapping_mul(STRIDE) % 0x1000_0000
    }

    /// A length as `usize`, for a map whose pages are `Vec`s.
    fn as_usize(value: u64) -> usize {
        usize::try_from(value).expect("a page offset fits a host pointer")
    }

    impl Guest for Memory {
        fn write_generated<const N: usize>(
            &self,
            linear: u64,
            generate: impl FnOnce() -> [u8; N],
        ) -> Result<Written, MemoryError> {
            if !self.writable(linear, N)? {
                return Ok(Written::Discarded);
            }
            let mut pages = self.pages.borrow_mut();
            let value = generate();
            for (offset, byte) in value.iter().enumerate() {
                let at = linear.wrapping_add(crate::as_u64(offset));
                let page = pages.get_mut(&(at / PAGE)).expect("validated destination");
                page.bytes[as_usize(at % PAGE)] = *byte;
            }
            Ok(Written::Committed)
        }

        fn translate(&self, linear: u64, access: Access) -> Result<PhysAddr, MemoryError> {
            self.walks.set(self.walks.get() + 1);
            if !self.addressing().canonical(linear) {
                return Err(MemoryError::NonCanonical { linear });
            }
            let error_code = if access == Access::Write { 2 } else { 0 }
                | if self.addressing().cpl() == 3 { 4 } else { 0 };
            self.pages
                .borrow()
                .get(&(linear / PAGE))
                .map(|page| PhysAddr::new(page.gpa + linear % PAGE))
                .ok_or(MemoryError::PageFault { linear, error_code })
        }

        fn touch(&self, linear: u64, width: Width, access: Access) -> Result<(), MemoryError> {
            self.touches.borrow_mut().push((linear, width, access));
            if let Some((refused, error_code)) = self.refused_touch
                && refused == linear
            {
                return Err(MemoryError::PageFault { linear, error_code });
            }
            Ok(())
        }

        fn read(&self, linear: u64, into: &mut [u8]) -> Result<(), MemoryError> {
            let pages = self.pages.borrow();
            for (offset, byte) in into.iter_mut().enumerate() {
                let at = linear.wrapping_add(offset as u64);
                let page = pages
                    .get(&(at / PAGE))
                    .ok_or_else(|| page_fault(self, at, Access::Read))?;
                *byte = page.bytes[as_usize(at % PAGE)];
            }
            Ok(())
        }

        fn fetch(&self, linear: u64, into: &mut [u8]) -> Result<(), MemoryError> {
            let pages = self.pages.borrow();
            for (offset, byte) in into.iter_mut().enumerate() {
                let at = linear.wrapping_add(offset as u64);
                self.fetches.borrow_mut().push(at);
                let fault = |present| MemoryError::PageFault {
                    linear: at,
                    error_code: u32::from(present)
                        | self.fetch_fault_bit
                        | if self.addressing().cpl() == 3 { 4 } else { 0 },
                };
                let page = pages.get(&(at / PAGE)).ok_or_else(|| fault(false))?;
                if !page.executable {
                    return Err(fault(true));
                }
                *byte = page.bytes[as_usize(at % PAGE)];
            }
            Ok(())
        }

        /// All of it or none of it, as the real one is: a range with one
        /// unwritable byte in it is discarded whole rather than partly applied.
        fn write(&self, linear: u64, from: &[u8]) -> Result<Written, MemoryError> {
            if !self.writable(linear, from.len())? {
                return Ok(Written::Discarded);
            }
            let mut pages = self.pages.borrow_mut();
            for (offset, byte) in from.iter().enumerate() {
                let at = linear.wrapping_add(offset as u64);
                let page = pages
                    .get_mut(&(at / PAGE))
                    .ok_or_else(|| page_fault(self, at, Access::Write))?;
                page.bytes[as_usize(at % PAGE)] = *byte;
            }
            Ok(Written::Committed)
        }

        fn writable(&self, linear: u64, width: Width) -> Result<bool, MemoryError> {
            Self::writable(self, linear, width.bytes())
        }

        fn replace(
            &self,
            linear: u64,
            width: Width,
            old: u64,
            new: u64,
        ) -> Result<bool, MemoryError> {
            let raced = self
                .race
                .borrow()
                .as_ref()
                .is_some_and(|(at, _)| *at == linear);
            if raced && let Some((at, bytes)) = self.race.borrow_mut().take() {
                Guest::write(self, at, &bytes)?;
            }
            let bytes = if width == Width::Long { 4 } else { 8 };
            let mut held = [0; 8];
            Guest::read(self, linear, &mut held[..bytes])?;
            if u64::from_le_bytes(held) != old {
                return Ok(false);
            }
            Guest::write(self, linear, &new.to_le_bytes()[..bytes])?;
            Ok(true)
        }

        fn addressing(&self) -> &Addressing {
            self.addressing
                .as_ref()
                .expect("a guest memory must be built from a machine")
        }

        fn device(&self, gpa: PhysAddr) -> Option<(RegionTag, u64)> {
            self.regions
                .iter()
                .find(|region| region.range.contains(gpa.as_u64()))
                .map(|region| (region.tag, gpa.as_u64() - region.range.base().as_u64()))
        }
    }
}
