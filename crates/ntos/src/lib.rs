//! Following a Windows kernel's address spaces to the processes that own them.
//!
//! The hypervisor sees a `CR3` loaded and nothing else: which process the page
//! table belongs to is written in the kernel's own structures, and where in
//! them it is written changes with every build of the kernel. So a tool inside
//! the guest reads the offsets out of the kernel's symbols and hands them over
//! with [`initialize`], and from then on every page table the kernel loads is
//! looked up here — [`Cpu::observe`] reads the process the processor is running
//! out of the guest, and the table remembers it: [`process`] by identifier,
//! [`find`] by the page table.
//!
//! The page tables are the ones the guest was seen to load, not the ones the
//! kernel's structures say a process has. A value is held only where the
//! processor would accept it as a page table's address.
//!
//! # Which kernel
//!
//! One, at one level: the guest that made the call to [`track`], or the guest
//! of that guest's that made it. The hypervisor intercepts the loads of that
//! level and no other, and [`target`] says which.
//!
//! # Only while watched
//!
//! [`initialize`] says where to look and starts nothing. Every page table the
//! kernel loads costs an exit once the loads are intercepted, so that is
//! [`track`], and [`untrack`] ends it: between the two the guest runs with no
//! interception of them at all.
//!
//! # Where a load is seen
//!
//! - Written by the kernel, and intercepted here: [`Source::Intercept`].
//! - Written by the kernel of a guest of the guest's, and intercepted by the
//!   guest, which is the hypervisor that runs it: seen on its way there,
//!   [`Source::Reflected`].
//! - Asked of that hypervisor by hypercall instead of written:
//!   [`Cpu::hypercall`].
//! - Loaded by that hypervisor, which enters its guest with an address space
//!   already in place: [`Cpu::entered`].
//!
//! # Memory that is not there
//!
//! The structures are read while the guest is stopped, and a page of them may
//! be paged out, or not yet described to the hypervisor. Nothing is faulted
//! into the guest for that: the read fails, the failure is counted, and the
//! address space is looked at again on the next few exits of the processor that
//! loaded it. What a processor loads and then replaces before any of them is
//! not recorded, which the counts show.
//!
//! # What is shared
//!
//! The table, the layout and the counts are the machine's, behind one lock
//! that is held for a lookup and an insertion and never across a read of the
//! guest. What is a processor's — the layout it last saw, the look it is
//! retrying — is its own [`Cpu`], held by the processor's exit loop.

#![no_std]

mod hyperv;
mod read;
mod table;

use core::sync::atomic::{AtomicU64, Ordering};

use hypercall::{
    LayoutError, NTOS_OUTCOMES, NTOS_SOURCES, NtosLayout, NtosLevel, NtosOutcome, NtosProcess,
    NtosSource as Source, NtosState,
};
use memory::{GuestPhysical, Linear};
use spin::Mutex;
use thiserror::Error;
use x86_64::PhysAddr;

pub use crate::table::Process;
use crate::{
    hyperv::Switch,
    table::{ADDRESS, Seen, Table, address_of},
};

/// How many exits of a processor a look that failed is tried again at, while
/// the processor stays in the address space it was for.
const RETRIES: u8 = 4;

/// The machine's: what the kernel is read by and what has been read.
static TRACKER: Tracker = Tracker::new();

/// Sets the layout the kernel's structures are read by.
///
/// Calling again starts over: what was learned by the layout before it is not
/// what the new one describes, so the table is emptied. Whether address spaces
/// are followed is not changed.
///
/// # Errors
///
/// [`LayoutError`] if the layout names a field the hypervisor cannot read, in
/// which case nothing changes.
pub fn initialize(layout: NtosLayout) -> Result<(), LayoutError> {
    TRACKER.initialize(layout)
}

/// Starts following the address spaces the guest at `level` loads.
///
/// Calling again changes the level followed, and a level that was followed is
/// followed no longer.
///
/// # Errors
///
/// [`Uninitialized`] before [`initialize`] has set the layout.
pub fn track(level: NtosLevel) -> Result<(), Uninitialized> {
    TRACKER.track(level)
}

/// Stops following address spaces. What was learned is kept.
pub fn untrack() {
    TRACKER.untrack();
}

/// There is no layout to read the kernel's structures by.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
#[error("tracking was asked for before the kernel's layout was given")]
pub struct Uninitialized;

/// The level whose address spaces are followed, or `None` while none are.
///
/// One relaxed load, and what every exit asks before doing anything for this
/// crate.
#[must_use]
pub fn target() -> Option<NtosLevel> {
    TRACKER.target()
}

/// The process with this identifier, as it was last seen.
#[must_use]
pub fn process(id: u32) -> Option<Process> {
    TRACKER.shared.lock().table.get(id)
}

/// The process that most recently ran in the page table `cr3` names.
///
/// `cr3` is as the processor holds it: the identifier of the address space
/// and the bit that keeps its translations are not part of which page table it
/// is, and are ignored.
#[must_use]
pub fn find(cr3: u64) -> Option<Process> {
    TRACKER.shared.lock().table.find(cr3)
}

/// How tracking is set up and what it has seen.
///
/// The dump's `listed` is left for the caller to say, as it is what the caller
/// copied out with [`processes`].
#[must_use]
pub fn state() -> NtosState {
    TRACKER.state()
}

/// Copies the processes held into `into`, starting `from` places into the
/// table, and answers how many were copied.
///
/// A table that changes between two calls is not read as one: a process may be
/// skipped or met twice, which is all a diagnostic needs to forgive.
#[must_use]
pub fn processes(from: usize, into: &mut [NtosProcess]) -> usize {
    TRACKER.list(from, into)
}

/// What the machine's tracker is: the layout, the processes, and the counts.
#[derive(Debug)]
struct Tracker {
    /// The word of the level followed, or zero.
    target: AtomicU64,
    /// Moves whenever the layout does, so that a processor holding a copy
    /// knows to read it again.
    generation: AtomicU64,
    shared: Mutex<Shared>,
    /// How many address spaces were looked at, by [`Source`].
    observed: [AtomicU64; NTOS_SOURCES],
    /// What came of each look, by [`NtosOutcome`].
    outcomes: [AtomicU64; NTOS_OUTCOMES],
}

/// What is behind the lock.
#[derive(Debug)]
struct Shared {
    layout: Option<NtosLayout>,
    table: Table,
    initializations: u64,
}

impl Tracker {
    /// A tracker that follows nothing.
    const fn new() -> Self {
        Self {
            target: AtomicU64::new(0),
            generation: AtomicU64::new(0),
            shared: Mutex::new(Shared {
                layout: None,
                table: Table::new(),
                initializations: 0,
            }),
            observed: [const { AtomicU64::new(0) }; NTOS_SOURCES],
            outcomes: [const { AtomicU64::new(0) }; NTOS_OUTCOMES],
        }
    }

    fn initialize(&self, layout: NtosLayout) -> Result<(), LayoutError> {
        layout.validate()?;
        let mut shared = self.shared.lock();
        shared.layout = Some(layout);
        shared.table.clear();
        shared.initializations += 1;
        for count in self.observed.iter().chain(&self.outcomes) {
            count.store(0, Ordering::Relaxed);
        }
        // The layout is published before the level is, so that a processor that
        // sees the level reads the layout that goes with it.
        self.generation.fetch_add(1, Ordering::Release);
        Ok(())
    }

    fn track(&self, level: NtosLevel) -> Result<(), Uninitialized> {
        if self.shared.lock().layout.is_none() {
            return Err(Uninitialized);
        }
        self.target.store(level.word(), Ordering::Release);
        Ok(())
    }

    fn untrack(&self) {
        self.target.store(0, Ordering::Release);
    }

    fn target(&self) -> Option<NtosLevel> {
        NtosLevel::from_word(self.target.load(Ordering::Acquire))
    }

    /// Whether the address spaces of `level` are the ones followed.
    fn tracks(&self, level: NtosLevel) -> bool {
        self.target.load(Ordering::Acquire) == level.word()
    }

    fn count_outcome(&self, outcome: NtosOutcome) {
        self.outcomes[outcome as usize].fetch_add(1, Ordering::Relaxed);
    }

    fn count(counts: &[AtomicU64]) -> impl Iterator<Item = u64> + '_ {
        counts.iter().map(|count| count.load(Ordering::Relaxed))
    }

    fn state(&self) -> NtosState {
        let shared = self.shared.lock();
        let mut state = NtosState {
            level: self.target.load(Ordering::Relaxed),
            initializations: shared.initializations,
            tracked: u64::try_from(shared.table.len()).unwrap_or(u64::MAX),
            listed: 0,
            evicted: shared.table.evicted(),
            layout: shared.layout.unwrap_or(NtosLayout::zeroed()),
            observed: [0; NTOS_SOURCES],
            outcomes: [0; NTOS_OUTCOMES],
        };
        drop(shared);
        for (into, count) in state.observed.iter_mut().zip(Self::count(&self.observed)) {
            *into = count;
        }
        for (into, count) in state.outcomes.iter_mut().zip(Self::count(&self.outcomes)) {
            *into = count;
        }
        state
    }

    fn list(&self, from: usize, into: &mut [NtosProcess]) -> usize {
        let shared = self.shared.lock();
        let held = shared.table.iter().skip(from);
        let mut copied = 0;
        for (slot, (process, switches)) in into.iter_mut().zip(held) {
            *slot = NtosProcess {
                id: u64::from(process.id),
                address_spaces: process.address_spaces,
                base_address: process.base_address,
                object: process.object,
                switches,
            };
            copied += 1;
        }
        copied
    }
}

/// One processor's share: the layout it last saw, and the look it is retrying.
///
/// Held by the processor's exit loop and handed the guest's memory as the
/// processor has it at each exit, because only that exit loop knows whose
/// memory that is.
#[derive(Debug)]
pub struct Cpu {
    tracker: &'static Tracker,
    /// How many bits of address the processor has, which a page table's is
    /// within.
    physical_bits: u8,
    /// Which layout `layout` is.
    generation: u64,
    layout: Option<NtosLayout>,
    /// The page table most recently looked at, as an address.
    loaded: u64,
    retrying: Option<Retry>,
}

/// A look that failed and is to be tried again.
#[derive(Clone, Copy, Debug)]
struct Retry {
    /// The page table it was for, as an address.
    address: u64,
    /// How many more exits it is tried at.
    left: u8,
}

impl Cpu {
    /// A processor that has looked at nothing, whose page tables are addressed
    /// with `physical_bits` bits.
    #[must_use]
    pub const fn new(physical_bits: u8) -> Self {
        Self::of(&TRACKER, physical_bits)
    }

    const fn of(tracker: &'static Tracker, physical_bits: u8) -> Self {
        Self {
            tracker,
            physical_bits,
            generation: 0,
            layout: None,
            loaded: 0,
            retrying: None,
        }
    }

    /// Forgets what this processor was in the middle of, as when its guest is
    /// reset.
    pub const fn reset(&mut self) {
        self.loaded = 0;
        self.retrying = None;
    }

    /// Whether a look is waiting to be tried again, which is what makes
    /// [`Cpu::retry`] worth the guest's memory being borrowed for.
    #[must_use]
    pub const fn retrying(&self) -> bool {
        self.retrying.is_some()
    }

    /// Looks up the process whose page table `cr3` is being loaded by the
    /// guest `at` runs, if `at` is the level followed and `cr3` is a page
    /// table's address.
    ///
    /// `guest` is that guest's memory, translated by the page tables it runs
    /// with now — before the load, if `cr3` is yet to be loaded.
    pub fn observe<P: GuestPhysical>(
        &mut self,
        at: NtosLevel,
        guest: &Linear<'_, P>,
        source: Source,
        cr3: u64,
    ) {
        if !self.tracker.tracks(at) {
            return;
        }
        self.tracker.observed[source as usize].fetch_add(1, Ordering::Relaxed);
        let Some(address) = address_of(cr3, self.physical_bits) else {
            self.retrying = None;
            self.tracker.count_outcome(NtosOutcome::Invalid);
            return;
        };
        self.loaded = address;
        self.look(guest, address, RETRIES);
    }

    /// Looks up the process a hypervisor is asked to switch to, if the call
    /// `call` with first input `first` is a switch of address spaces.
    ///
    /// The call word and the first input are what the guest of the guest's put
    /// in `RCX` and `RDX`. Anything else is not this crate's.
    pub fn hypercall<P: GuestPhysical>(
        &mut self,
        at: NtosLevel,
        guest: &Linear<'_, P>,
        call: u64,
        first: u64,
    ) {
        let Some(switch) = hyperv::switch(call, first) else {
            return;
        };
        let address_space = match switch {
            Switch::Fast(address_space) => Some(address_space),
            Switch::Memory(gpa) => PhysAddr::try_new(gpa).ok().and_then(|gpa| {
                let mut bytes = [0; size_of::<u64>()];
                guest.physical().read(gpa, &mut bytes).ok()?;
                Some(u64::from_le_bytes(bytes))
            }),
        };
        match address_space {
            Some(cr3) => self.observe(at, guest, Source::Hypercall, cr3),
            None if self.tracker.tracks(at) => self.tracker.count_outcome(NtosOutcome::Unreachable),
            None => {}
        }
    }

    /// Looks up the process of the page table the guest `at` is being entered
    /// with, if it is not the one last looked at.
    pub fn entered<P: GuestPhysical>(&mut self, at: NtosLevel, guest: &Linear<'_, P>, cr3: u64) {
        if self.tracker.tracks(at) && cr3 & ADDRESS != self.loaded {
            self.observe(at, guest, Source::Entry, cr3);
        }
    }

    /// Tries a look that failed again, if the guest `at` is still in the page
    /// table it was for.
    pub fn retry<P: GuestPhysical>(&mut self, at: NtosLevel, guest: &Linear<'_, P>, cr3: u64) {
        let Some(retry) = self.retrying else {
            return;
        };
        if !self.tracker.tracks(at) {
            return;
        }
        self.retrying = None;
        if retry.address == cr3 & ADDRESS {
            self.look(guest, retry.address, retry.left.saturating_sub(1));
        }
    }

    /// Looks at the running process, which the page table at `address` was
    /// loaded for, and where that fails tries again at `left` more exits.
    fn look<P: GuestPhysical>(&mut self, guest: &Linear<'_, P>, address: u64, left: u8) {
        let generation = self.tracker.generation.load(Ordering::Acquire);
        if generation != self.generation {
            self.layout = self.tracker.shared.lock().layout;
            self.generation = generation;
        }
        let Some(layout) = self.layout else {
            return;
        };
        let outcome = match read::running(&layout, guest) {
            Ok(running) => self.tracker.shared.lock().table.record(Seen {
                id: running.id,
                address,
                base_address: running.base_address,
                object: running.object,
            }),
            Err(failure) => failure.outcome(),
        };
        self.tracker.count_outcome(outcome);
        self.retrying = (matches!(outcome, NtosOutcome::Unreachable | NtosOutcome::Mismatch)
            && left > 0)
            .then_some(Retry { address, left });
    }
}

#[cfg(test)]
mod tests;
