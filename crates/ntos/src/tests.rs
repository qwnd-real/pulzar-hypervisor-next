//! The tracker against a kernel's structures laid out in plain memory: the
//! process a page table is found to belong to, and what is done where the
//! memory is not there, or is not yet what it will be.

extern crate std;

use core::{cell::RefCell, ops::Range};
use std::collections::BTreeMap;

use hypercall::{NtosLayout, NtosLevel, NtosOutcome, NtosSource as Source};
use memory::{Addressing, GuestPhysical, Linear, MemoryError, Written};
use npt::RegionTag;
use svm::SaveArea;
use x86_64::{PhysAddr, registers::control::Cr0Flags};

use crate::{Cpu, RETRIES, Tracker, Uninitialized};

const KPCR: u64 = 0x1_0000;
const THREAD: u64 = 0x2_0000;
const FIRST: u64 = 0x3_0000;
const SECOND: u64 = 0x4_0000;

/// How many bits of address the processors in these tests have.
const BITS: u8 = 40;

const LAYOUT: NtosLayout = NtosLayout {
    flags: 0,
    kpcr_prcb: 0x180,
    kprcb_current_thread: 0x8,
    kthread_process: 0xB8,
    eprocess_unique_process_id: 0x440,
    eprocess_section_base_address: 0x520,
};

/// A process in the plain memory.
#[derive(Clone, Copy)]
struct Proc {
    object: u64,
    id: u32,
}

impl Proc {
    fn base(self) -> u64 {
        0x7FF6_0000_0000 + u64::from(self.id)
    }

    /// A page table of the process, as the processor holds it after a load: the
    /// identifier of its translations and the bit that keeps them.
    fn page_table(self, which: u64) -> u64 {
        self.address(which) | 0x5 | (1 << 63)
    }

    /// The same, as an address.
    fn address(self, which: u64) -> u64 {
        0x10_0000 * (u64::from(self.id) + 1) + 0x1000 * which
    }
}

const FIRST_PROCESS: Proc = Proc {
    object: FIRST,
    id: 4,
};
const SECOND_PROCESS: Proc = Proc {
    object: SECOND,
    id: 16,
};

fn tracker() -> &'static Tracker {
    std::boxed::Box::leak(std::boxed::Box::new(Tracker::new()))
}

fn following(tracker: &'static Tracker, level: NtosLevel) -> Cpu {
    tracker.initialize(LAYOUT).unwrap();
    tracker.track(level).unwrap();
    Cpu::of(tracker, BITS)
}

fn observe(cpu: &mut Cpu, kernel: &Kernel, level: NtosLevel, cr3: u64) {
    cpu.observe(level, &kernel.linear(), Source::Intercept, cr3);
}

#[test]
fn the_process_a_thread_runs_in_is_found_by_the_page_table_that_is_loaded() {
    let tracker = tracker();
    let mut cpu = following(tracker, NtosLevel::Guest);
    let kernel = Kernel::new();
    let first = FIRST_PROCESS;
    kernel.install(first);
    kernel.schedule(first);
    observe(&mut cpu, &kernel, NtosLevel::Guest, first.page_table(0));
    let held = tracker.shared.lock().table.get(4).unwrap();
    assert_eq!(held.address_spaces, [first.address(0), 0]);
    assert_eq!((held.base_address, held.object), (first.base(), FIRST));
    assert_eq!(
        tracker.shared.lock().table.find(first.page_table(0)),
        Some(held)
    );
    assert!(!cpu.retrying());
    let state = tracker.state();
    assert_eq!(state.observed, [1, 0, 0, 0]);
    assert_eq!(state.outcomes, [1, 0, 0, 0, 0, 0, 0]);
    assert_eq!((state.tracked, state.evicted), (1, 0));
}

#[test]
fn the_page_table_is_what_was_loaded_and_never_what_the_process_says() {
    let tracker = tracker();
    let mut cpu = following(tracker, NtosLevel::Guest);
    let kernel = Kernel::new();
    let first = FIRST_PROCESS;
    kernel.install(first);
    kernel.schedule(first);
    // The process structure holds an address space of its own, which the
    // kernel then does not load.
    kernel.ram.store_word(FIRST + 0x28, 0xDEAD_B000);
    observe(&mut cpu, &kernel, NtosLevel::Guest, first.page_table(1));
    let held = tracker.shared.lock().table.get(4).unwrap();
    assert_eq!(held.address_spaces, [first.address(1), 0]);
    assert_eq!(tracker.shared.lock().table.find(0xDEAD_B000), None);
}

#[test]
fn a_second_page_table_of_the_same_process_is_the_process_again() {
    let tracker = tracker();
    let mut cpu = following(tracker, NtosLevel::Guest);
    let kernel = Kernel::new();
    let first = FIRST_PROCESS;
    kernel.install(first);
    kernel.schedule(first);
    for which in [0, 1, 0] {
        observe(&mut cpu, &kernel, NtosLevel::Guest, first.page_table(which));
    }
    let state = tracker.state();
    assert_eq!(state.outcomes[NtosOutcome::Added as usize], 1);
    assert_eq!(state.outcomes[NtosOutcome::Changed as usize], 1);
    assert_eq!(state.outcomes[NtosOutcome::Unchanged as usize], 1);
    let held = tracker.shared.lock().table.get(4).unwrap();
    assert_eq!(held.address_spaces, [first.address(0), first.address(1)]);
    assert_eq!(tracker.shared.lock().table.len(), 1);
}

#[test]
fn a_value_that_is_not_a_page_table_is_counted_and_nothing_is_read_for_it() {
    let tracker = tracker();
    let mut cpu = following(tracker, NtosLevel::Guest);
    let kernel = Kernel::new();
    let first = FIRST_PROCESS;
    kernel.install(first);
    kernel.schedule(first);
    // Memory that could not be read would make a look that was made fail.
    kernel.ram.page_out(0..u64::MAX);
    for cr3 in [
        0,
        0x5,
        1 << 63,
        first.address(0) | (1 << 62),
        // Above the bits the processor has.
        1 << u64::from(BITS),
        u64::MAX,
    ] {
        observe(&mut cpu, &kernel, NtosLevel::Guest, cr3);
        assert!(!cpu.retrying(), "{cr3:#x}");
    }
    let state = tracker.state();
    assert_eq!(state.observed, [6, 0, 0, 0]);
    assert_eq!(state.outcomes, [0, 0, 0, 0, 0, 0, 6]);
    assert_eq!(state.tracked, 0);
}

#[test]
fn a_control_block_that_names_no_thread_yet_is_looked_at_again() {
    let tracker = tracker();
    let mut cpu = following(tracker, NtosLevel::Guest);
    let kernel = Kernel::new();
    let first = FIRST_PROCESS;
    kernel.install(first);
    observe(&mut cpu, &kernel, NtosLevel::Guest, first.page_table(0));
    assert!(cpu.retrying());
    assert_eq!(tracker.shared.lock().table.len(), 0);
    assert_eq!(tracker.state().outcomes[NtosOutcome::Mismatch as usize], 1);
    // By the next exit the kernel has finished the switch.
    kernel.schedule(first);
    cpu.retry(NtosLevel::Guest, &kernel.linear(), first.page_table(0));
    assert!(!cpu.retrying());
    assert_eq!(tracker.shared.lock().table.get(4).unwrap().object, FIRST);
}

#[test]
fn memory_that_is_paged_out_is_not_a_fault_and_is_read_again_when_it_is_back() {
    let tracker = tracker();
    let mut cpu = following(tracker, NtosLevel::Guest);
    let kernel = Kernel::new();
    let first = FIRST_PROCESS;
    kernel.install(first);
    kernel.schedule(first);
    kernel.ram.page_out(FIRST + 0x440..FIRST + 0x448);
    observe(&mut cpu, &kernel, NtosLevel::Guest, first.page_table(0));
    assert!(cpu.retrying());
    assert_eq!(tracker.shared.lock().table.len(), 0);
    assert_eq!(
        tracker.state().outcomes[NtosOutcome::Unreachable as usize],
        1
    );
    kernel.ram.page_in();
    cpu.retry(NtosLevel::Guest, &kernel.linear(), first.page_table(0));
    assert_eq!(tracker.shared.lock().table.get(4).unwrap().id, 4);
    assert!(!cpu.retrying());
}

#[test]
fn a_look_is_given_up_after_its_retries_and_when_the_page_table_changes() {
    let tracker = tracker();
    let mut cpu = following(tracker, NtosLevel::Guest);
    let kernel = Kernel::new();
    let first = FIRST_PROCESS;
    kernel.install(first);
    kernel.schedule(first);
    kernel.ram.page_out(THREAD..THREAD + 0x1000);
    observe(&mut cpu, &kernel, NtosLevel::Guest, first.page_table(0));
    for _ in 0..RETRIES {
        assert!(cpu.retrying());
        cpu.retry(NtosLevel::Guest, &kernel.linear(), first.page_table(0));
    }
    assert!(!cpu.retrying(), "the last retry was the last");
    assert_eq!(
        tracker.state().outcomes[NtosOutcome::Unreachable as usize],
        u64::from(RETRIES) + 1
    );
    // Moving on to another page table ends the retries, too.
    observe(&mut cpu, &kernel, NtosLevel::Guest, first.page_table(0));
    assert!(cpu.retrying());
    cpu.retry(
        NtosLevel::Guest,
        &kernel.linear(),
        SECOND_PROCESS.page_table(0),
    );
    assert!(!cpu.retrying());
    // And an exit of a level that is not followed leaves it alone.
    observe(&mut cpu, &kernel, NtosLevel::Guest, first.page_table(0));
    cpu.retry(
        NtosLevel::Inner,
        &kernel.linear(),
        SECOND_PROCESS.page_table(0),
    );
    assert!(cpu.retrying());
}

#[test]
fn a_guest_that_is_not_the_kernel_the_layout_is_for_is_never_believed() {
    let tracker = tracker();
    let mut cpu = following(tracker, NtosLevel::Guest);
    let first = FIRST_PROCESS;
    let empty = Kernel::new();
    // No control region at all.
    cpu.observe(
        NtosLevel::Guest,
        &empty.linear_at(0),
        Source::Intercept,
        first.page_table(0),
    );
    // A control region whose control block names no thread.
    observe(&mut cpu, &empty, NtosLevel::Guest, first.page_table(0));
    // A thread that names no process.
    empty.ram.store_word(KPCR + 0x180 + 0x8, THREAD);
    observe(&mut cpu, &empty, NtosLevel::Guest, first.page_table(0));
    // A thread that names a process whose identifier is not one.
    empty.ram.store_word(THREAD + 0xB8, FIRST);
    empty.ram.store_word(FIRST + 0x440, 1 << 32);
    observe(&mut cpu, &empty, NtosLevel::Guest, first.page_table(0));
    let state = tracker.state();
    assert_eq!(state.outcomes[NtosOutcome::Mismatch as usize], 3);
    assert_eq!(state.outcomes[NtosOutcome::Malformed as usize], 1);
    assert_eq!(tracker.shared.lock().table.len(), 0);
}

#[test]
fn only_the_level_that_was_asked_for_is_followed() {
    let tracker = tracker();
    let mut cpu = following(tracker, NtosLevel::Inner);
    let kernel = Kernel::new();
    let first = FIRST_PROCESS;
    kernel.install(first);
    kernel.schedule(first);
    observe(&mut cpu, &kernel, NtosLevel::Guest, first.page_table(0));
    cpu.entered(NtosLevel::Guest, &kernel.linear(), first.page_table(0));
    cpu.hypercall(
        NtosLevel::Guest,
        &kernel.linear(),
        0x1 | (1 << 16),
        first.page_table(0),
    );
    assert_eq!(tracker.state().observed, [0; 4]);
    assert_eq!(tracker.shared.lock().table.len(), 0);
    cpu.observe(
        NtosLevel::Inner,
        &kernel.linear(),
        Source::Reflected,
        first.page_table(0),
    );
    assert_eq!(tracker.state().observed, [0, 1, 0, 0]);
    assert!(tracker.shared.lock().table.get(4).is_some());
}

#[test]
fn nothing_is_followed_before_the_layout_arrives() {
    let tracker = tracker();
    let mut cpu = Cpu::of(tracker, BITS);
    let kernel = Kernel::new();
    let first = FIRST_PROCESS;
    kernel.install(first);
    kernel.schedule(first);
    assert_eq!(tracker.target(), None);
    for level in [NtosLevel::Guest, NtosLevel::Inner] {
        observe(&mut cpu, &kernel, level, first.page_table(0));
    }
    assert_eq!(tracker.state().observed, [0; 4]);
}

#[test]
fn a_hypercall_to_switch_address_spaces_names_the_one_to_load() {
    let tracker = tracker();
    let mut cpu = following(tracker, NtosLevel::Inner);
    let kernel = Kernel::new();
    let (first, second) = (FIRST_PROCESS, SECOND_PROCESS);
    kernel.install(first);
    kernel.install(second);
    kernel.schedule(first);
    // Where the argument is a register.
    cpu.hypercall(
        NtosLevel::Inner,
        &kernel.linear(),
        0x1 | (1 << 16),
        first.page_table(0),
    );
    assert_eq!(tracker.shared.lock().table.get(4).unwrap().id, 4);
    // Where it is in memory.
    kernel.schedule(second);
    kernel.ram.store_word(0x5_0000, second.page_table(0));
    cpu.hypercall(NtosLevel::Inner, &kernel.linear(), 0x1, 0x5_0000);
    assert_eq!(tracker.shared.lock().table.get(16).unwrap().id, 16);
    assert_eq!(tracker.state().observed, [0, 0, 2, 0]);
    // Where the memory is not there, nothing is learned and that is counted.
    kernel.ram.page_out(0x6_0000..0x6_0008);
    cpu.hypercall(NtosLevel::Inner, &kernel.linear(), 0x1, 0x6_0000);
    assert_eq!(
        tracker.state().outcomes[NtosOutcome::Unreachable as usize],
        1
    );
    // Any other call is not for this.
    cpu.hypercall(NtosLevel::Inner, &kernel.linear(), 0x2, 0x5_0000);
    assert_eq!(tracker.state().observed, [0, 0, 2, 0]);
    // And an address space that is not one is not recorded.
    cpu.hypercall(NtosLevel::Inner, &kernel.linear(), 0x1 | (1 << 16), 0);
    assert_eq!(tracker.state().outcomes[NtosOutcome::Invalid as usize], 1);
}

#[test]
fn a_guest_entered_with_the_page_table_it_had_is_not_looked_at_again() {
    let tracker = tracker();
    let mut cpu = following(tracker, NtosLevel::Inner);
    let kernel = Kernel::new();
    let first = FIRST_PROCESS;
    kernel.install(first);
    kernel.schedule(first);
    cpu.entered(NtosLevel::Inner, &kernel.linear(), first.page_table(0));
    cpu.entered(NtosLevel::Inner, &kernel.linear(), first.page_table(0));
    cpu.entered(NtosLevel::Inner, &kernel.linear(), first.address(0));
    assert_eq!(tracker.state().observed, [0, 0, 0, 1]);
    assert_eq!(tracker.shared.lock().table.get(4).unwrap().id, 4);
}

#[test]
fn initializing_again_starts_over_with_the_new_layout_and_tracking_carries_on() {
    let tracker = tracker();
    let mut cpu = following(tracker, NtosLevel::Guest);
    let kernel = Kernel::new();
    let first = FIRST_PROCESS;
    kernel.install(first);
    kernel.schedule(first);
    observe(&mut cpu, &kernel, NtosLevel::Guest, first.page_table(0));
    assert_eq!(tracker.state().tracked, 1);
    // One more word between the thread and its process.
    let shifted = NtosLayout {
        kthread_process: 0xC0,
        ..LAYOUT
    };
    tracker.initialize(shifted).unwrap();
    let state = tracker.state();
    assert_eq!((state.tracked, state.initializations), (0, 2));
    assert_eq!(state.observed, [0; 4]);
    assert_eq!(state.layout, shifted);
    assert_eq!(tracker.target(), Some(NtosLevel::Guest));
    tracker.track(NtosLevel::Inner).unwrap();
    assert_eq!(tracker.target(), Some(NtosLevel::Inner));
    kernel.ram.store_word(THREAD + 0xC0, FIRST);
    observe(&mut cpu, &kernel, NtosLevel::Inner, first.page_table(0));
    assert_eq!(tracker.shared.lock().table.get(4).unwrap().id, 4);
}

#[test]
fn a_layout_that_could_not_be_read_by_changes_nothing() {
    let tracker = tracker();
    tracker.initialize(LAYOUT).unwrap();
    tracker.track(NtosLevel::Guest).unwrap();
    let refused = NtosLayout {
        kpcr_prcb: hypercall::OFFSET_LIMIT,
        ..LAYOUT
    };
    assert!(tracker.initialize(refused).is_err());
    assert_eq!(tracker.target(), Some(NtosLevel::Guest));
    assert_eq!(tracker.state().layout, LAYOUT);
    assert_eq!(tracker.state().initializations, 1);
}

#[test]
fn the_table_is_listed_from_where_the_caller_asks() {
    let tracker = tracker();
    let mut cpu = following(tracker, NtosLevel::Guest);
    let kernel = Kernel::new();
    for process in [FIRST_PROCESS, SECOND_PROCESS] {
        kernel.install(process);
        kernel.schedule(process);
        observe(&mut cpu, &kernel, NtosLevel::Guest, process.page_table(0));
    }
    let mut listed = [hypercall::NtosProcess::zeroed(); 4];
    assert_eq!(tracker.list(0, &mut listed), 2);
    let mut ids = [listed[0].id, listed[1].id];
    ids.sort_unstable();
    assert_eq!(ids, [4, 16]);
    assert_eq!(listed[0].switches, 1);
    assert_ne!(listed[0].address_spaces[0], 0);
    assert_eq!(tracker.list(1, &mut listed), 1);
    assert_eq!(tracker.list(2, &mut listed), 0);
    assert_eq!(tracker.list(0, &mut listed[..1]), 1);
}

/// A kernel's structures in plain memory, with a control region at [`KPCR`].
struct Kernel {
    ram: Ram,
}

impl Kernel {
    /// A control region whose control block names no thread.
    fn new() -> Self {
        Self { ram: Ram::new() }
    }

    /// Writes `process` where the layout says a process is.
    fn install(&self, process: Proc) {
        self.ram
            .store_word(process.object + 0x440, u64::from(process.id));
        self.ram.store_word(process.object + 0x520, process.base());
    }

    /// Makes `process` the one the running thread is in.
    fn schedule(&self, process: Proc) {
        self.ram.store_word(KPCR + 0x180 + 0x8, THREAD);
        self.ram.store_word(THREAD + 0xB8, process.object);
    }

    /// The guest's memory as a processor whose `GS` is the control region has
    /// it.
    fn linear(&self) -> Linear<'_, &Ram> {
        self.linear_at(KPCR)
    }

    /// The same where `GS` names `base`.
    fn linear_at(&self, base: u64) -> Linear<'_, &Ram> {
        let mut save = SaveArea::zeroed();
        save.cr0 = Cr0Flags::PROTECTED_MODE_ENABLE.bits();
        save.gs.base = base;
        Linear::new(&self.ram, Addressing::from_save(&save))
    }
}

/// Memory with no translation and, optionally, a range that cannot be read.
struct Ram {
    bytes: RefCell<BTreeMap<u64, u8>>,
    hole: RefCell<Option<Range<u64>>>,
}

impl Ram {
    fn new() -> Self {
        Self {
            bytes: RefCell::new(BTreeMap::new()),
            hole: RefCell::new(None),
        }
    }

    fn store_word(&self, at: u64, value: u64) {
        let mut bytes = self.bytes.borrow_mut();
        for (offset, byte) in (0..).zip(value.to_le_bytes()) {
            bytes.insert(at + offset, byte);
        }
    }

    /// Makes the memory in `range` unreachable.
    fn page_out(&self, range: Range<u64>) {
        *self.hole.borrow_mut() = Some(range);
    }

    /// Makes all of it reachable again.
    fn page_in(&self) {
        *self.hole.borrow_mut() = None;
    }

    fn load<const N: usize>(&self, at: u64) -> [u8; N] {
        core::array::from_fn(|offset| {
            self.bytes
                .borrow()
                .get(&(at + offset as u64))
                .copied()
                .unwrap_or(0)
        })
    }
}

impl GuestPhysical for &Ram {
    fn read(&self, gpa: PhysAddr, into: &mut [u8]) -> Result<(), MemoryError> {
        let at = gpa.as_u64();
        let end = at.saturating_add(into.len() as u64);
        if let Some(hole) = self.hole.borrow().as_ref()
            && at < hole.end
            && hole.start < end
        {
            return Err(MemoryError::Untranslated { linear: at });
        }
        for (offset, byte) in into.iter_mut().enumerate() {
            *byte = self.load::<1>(at + offset as u64)[0];
        }
        Ok(())
    }

    fn write(&self, gpa: PhysAddr, from: &[u8]) -> Result<Written, MemoryError> {
        for (offset, &byte) in from.iter().enumerate() {
            self.bytes
                .borrow_mut()
                .insert(gpa.as_u64() + offset as u64, byte);
        }
        Ok(Written::Committed)
    }

    fn write_generated<const N: usize>(
        &self,
        addresses: [PhysAddr; N],
        generate: impl FnOnce() -> [u8; N],
    ) -> Result<Written, MemoryError> {
        for (address, byte) in addresses.into_iter().zip(generate()) {
            self.write(address, &[byte])?;
        }
        Ok(Written::Committed)
    }

    fn writable(&self, _: PhysAddr, _: usize) -> Result<bool, MemoryError> {
        Ok(true)
    }

    fn device(&self, _: PhysAddr) -> Option<(RegionTag, u64)> {
        None
    }

    fn entry32(&self, gpa: PhysAddr) -> Result<u32, MemoryError> {
        Ok(u32::from_le_bytes(self.load(gpa.as_u64())))
    }

    fn entry64(&self, gpa: PhysAddr) -> Result<u64, MemoryError> {
        Ok(u64::from_le_bytes(self.load(gpa.as_u64())))
    }

    fn replace32(&self, gpa: PhysAddr, old: u32, new: u32) -> Result<bool, MemoryError> {
        if self.entry32(gpa)? != old {
            return Ok(false);
        }
        self.write(gpa, &new.to_le_bytes())?;
        Ok(true)
    }

    fn replace64(&self, gpa: PhysAddr, old: u64, new: u64) -> Result<bool, MemoryError> {
        if self.entry64(gpa)? != old {
            return Ok(false);
        }
        self.write(gpa, &new.to_le_bytes())?;
        Ok(true)
    }
}

#[test]
fn nothing_is_followed_before_the_layout_is_given_or_after_tracking_stops() {
    let tracker = tracker();
    assert_eq!(tracker.track(NtosLevel::Guest), Err(Uninitialized));
    assert_eq!(tracker.target(), None);
    let mut cpu = following(tracker, NtosLevel::Guest);
    assert_eq!(tracker.target(), Some(NtosLevel::Guest));
    tracker.untrack();
    assert_eq!(tracker.target(), None);
    let kernel = Kernel::new();
    let first = FIRST_PROCESS;
    kernel.install(first);
    kernel.schedule(first);
    observe(&mut cpu, &kernel, NtosLevel::Guest, first.page_table(0));
    assert_eq!(tracker.state().tracked, 0);
    // What was learned stays, and the layout is still there to track by.
    tracker.track(NtosLevel::Guest).unwrap();
    observe(&mut cpu, &kernel, NtosLevel::Guest, first.page_table(0));
    assert_eq!(tracker.state().tracked, 1);
    tracker.untrack();
    assert_eq!(tracker.state().tracked, 1);
}
