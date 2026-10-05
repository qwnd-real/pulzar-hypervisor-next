//! The architectural state the address space depends on.
//!
//! What the processor *can* do is the [`processor`] crate's answer. This module
//! is the rest of it: what has to be programmed on the processor before the
//! subsystem's assumptions about page table entries hold, and what has to be
//! refused outright.
//!
//! Three of the checks are refusals rather than adaptations. Without `NX` there
//! is no way to honour the no-execute requests the rest of the subsystem makes.
//! Under 5-level paging the register the code treats as a PML4 pointer is a
//! PML5 pointer, so proceeding would corrupt an address space rather than build
//! one. With process-context identifiers enabled, invalidating a translation
//! reaches only the current context and every shootdown this crate performs
//! would leave stale entries behind in the others. Refusing to boot beats any
//! of the three.
//!
//! # The page attribute table is per-processor state, not a global setting
//!
//! `PWT` and `PCD` in a page table entry do not name a cache type. They select
//! one of eight entries of `IA32_PAT`, and that register is
//! per-logical-processor and survives `INIT`. Two processors walking the *same*
//! page tables with different `IA32_PAT` values therefore give the same mapping
//! two different memory types, which is an architecturally undefined aliasing
//! of exactly the kind that produces corruption rather than a fault.
//!
//! So there is one published policy, [`PAT_POLICY`], and every processor
//! establishes it before it uses any shared mapping — the boot processor while
//! the address space is being built, each application processor as its first
//! act after reaching 64-bit code. [`establish_pat`] is that step, and it is
//! the same call on both.
//!
//! # Why changing it is not a bare `WRMSR`
//!
//! Writing `IA32_PAT` reinterprets every translation already cached and every
//! line already in the caches: a mapping firmware made with `PCD` set was one
//! memory type before the write and is another after it, while cached lines
//! from it are still around. The architecture prescribes a transition for this,
//! and [`establish_pat`] performs it — no-fill caching, write back and
//! invalidate, flush the translation buffers, write, then unwind the same way —
//! with interrupts masked so nothing observes the middle of it.
//!
//! That is also why establishing the policy is an `unsafe` operation with a
//! contract rather than a function returning a `bool`: it is sound only at a
//! point in bring-up its caller has to guarantee, and no signature can check
//! that.

use core::arch::asm;

use processor::Features;
use x86_64::{
    instructions::{interrupts, tlb},
    registers::{
        control::{Cr0, Cr0Flags, Cr4, Cr4Flags},
        model_specific::{Efer, EferFlags, Msr},
    },
};

use crate::PagingError;

/// Enables `EFER.NXE` so the no-execute bit in page tables is honoured rather
/// than reserved.
///
/// Idempotent, and the already-enabled case does not write: `WRMSR` to `EFER`
/// is a serializing operation that also invalidates cached translations, and
/// every processor runs this on its way up.
///
/// # Errors
///
/// [`PagingError::NoExecuteUnsupported`] if the processor does not implement
/// `NX`, which would leave every mapping this crate marks non-executable
/// executable instead.
pub fn enable_no_execute() -> Result<(), PagingError> {
    if !processor::features().contains(Features::NO_EXECUTE) {
        return Err(PagingError::NoExecuteUnsupported);
    }
    if Efer::read().contains(EferFlags::NO_EXECUTE_ENABLE) {
        return Ok(());
    }
    // SAFETY: setting `EFER.NXE` only changes how bit 63 of a page table entry
    // is interpreted, from reserved-must-be-zero to no-execute. The bit was
    // clear a moment ago, so no entry reachable from the active `CR3` can have
    // bit 63 set — an entry that did would already be faulting as a reserved-bit
    // violation — and therefore no existing mapping changes meaning.
    unsafe { Efer::update(|flags| flags.insert(EferFlags::NO_EXECUTE_ENABLE)) };
    Ok(())
}

/// Refuses to continue under 5-level paging.
///
/// # Errors
///
/// [`PagingError::FiveLevelPaging`] if `CR4.LA57` is set.
pub fn refuse_five_level_paging() -> Result<(), PagingError> {
    if Cr4::read().contains(Cr4Flags::L5_PAGING) {
        return Err(PagingError::FiveLevelPaging);
    }
    Ok(())
}

/// Refuses to continue with process-context identifiers enabled.
///
/// An invariant of this crate's translation shootdowns rather than a limitation
/// of its page tables: writing `CR3` with `PCIDE` set flushes the entered
/// context and no other, and the ranged invalidations this crate issues carry
/// no context. A machine running with `PCIDE` would keep stale translations in
/// every context it was not currently in, which is precisely the failure a
/// shootdown exists to prevent.
///
/// Nothing in pulzar sets `PCIDE`, so this asserts a property rather than
/// changing one — but it is asserted on every processor's way up, because the
/// cost of being wrong is silent.
///
/// # Errors
///
/// [`PagingError::PcidEnabled`] if `CR4.PCIDE` is set.
pub fn refuse_process_context_identifiers() -> Result<(), PagingError> {
    if Cr4::read().contains(Cr4Flags::PCID) {
        return Err(PagingError::PcidEnabled);
    }
    Ok(())
}

/// `IA32_PAT`, whose eight entries name the cache type each `PAT:PCD:PWT`
/// combination in a page table entry selects.
const IA32_PAT: u32 = 0x277;

/// A memory type an entry of the page attribute table can name, as the
/// architecture encodes it there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MemoryType {
    /// Uncached, and no range register can make it otherwise.
    Uncached = 0x00,
    /// Uncached, with writes gathered and sent in bursts.
    WriteCombining = 0x01,
    /// Cached for reads, with every write sent through to memory as well.
    WriteThrough = 0x04,
    /// Cached for reads, with writes sent to memory and not cached.
    WriteProtected = 0x05,
    /// Cached, with writes buffered.
    WriteBack = 0x06,
    /// Uncached, unless a range register allows write-combining.
    UncachedMinus = 0x07,
}

impl MemoryType {
    /// The type an entry of the table encoded as `encoding` names, or `None`
    /// for an encoding the architecture reserves.
    #[must_use]
    pub const fn from_encoding(encoding: u8) -> Option<Self> {
        Some(match encoding {
            0x00 => Self::Uncached,
            0x01 => Self::WriteCombining,
            0x04 => Self::WriteThrough,
            0x05 => Self::WriteProtected,
            0x06 => Self::WriteBack,
            0x07 => Self::UncachedMinus,
            _ => return None,
        })
    }
}

/// What each of the eight entries of the one page attribute table every
/// processor in the machine runs with names, in entry order.
///
/// The four entries `PCD` and `PWT` select on their own are the architecture's
/// layout after reset — write-back, write-through, uncached-minus, uncached —
/// so a mapping that leaves the `PAT` bit clear has the type those two bits
/// name under the reset layout as well. That is why [`crate::CacheType`] needs
/// no `PAT` bit, whose position differs between 4 KiB and large pages.
///
/// The four the `PAT` bit selects hold every type the reset layout lacks:
/// write-combining and write-protected, besides write-back and uncached again.
/// Nothing of the hypervisor's own sets that bit; what does is a guest's
/// guest's memory, whose type is the one the guest chose for it and has to be
/// expressible whatever the guest chose.
pub const PAT_ENTRIES: [MemoryType; 8] = [
    MemoryType::WriteBack,
    MemoryType::WriteThrough,
    MemoryType::UncachedMinus,
    MemoryType::Uncached,
    MemoryType::WriteBack,
    MemoryType::WriteCombining,
    MemoryType::WriteProtected,
    MemoryType::Uncached,
];

/// [`PAT_ENTRIES`] as the value of `IA32_PAT`.
pub const PAT_POLICY: u64 = table(PAT_ENTRIES);

/// One entry of the page attribute table, as a page table entry selects it with
/// its `PAT`, `PCD` and `PWT` bits.
///
/// Always one of the eight: there is no way to make one that names an entry
/// the table does not have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PatIndex(u8);

impl PatIndex {
    /// The entry every mapping of the hypervisor's own is made through, and
    /// write-back.
    pub const WRITE_BACK: Self = Self(0);

    /// The first entry of [`PAT_ENTRIES`] that names `memory_type`.
    ///
    /// Every memory type is named by some entry, which is asserted rather than
    /// handled.
    #[must_use]
    pub const fn of(memory_type: MemoryType) -> Self {
        let mut entry = 0;
        while entry < PAT_ENTRIES.len() - 1 && PAT_ENTRIES[entry] as u8 != memory_type as u8 {
            entry += 1;
        }
        Self::new_truncate(entry)
    }

    /// The entry `PAT:PCD:PWT` selects, out of those three bits of `index`
    /// and ignoring the rest.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the value is masked to three bits before it is narrowed"
    )]
    pub const fn new_truncate(index: usize) -> Self {
        /// The three bits a page table entry selects an entry with.
        const ENTRY: usize = 0b111;
        Self((index & ENTRY) as u8)
    }

    /// Which entry, from zero to seven.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }

    /// The memory type the entry names under [`PAT_POLICY`].
    #[must_use]
    pub const fn memory_type(self) -> MemoryType {
        PAT_ENTRIES[self.0 as usize]
    }
}

/// The value `IA32_PAT` has after reset: write-back, write-through,
/// uncached-minus, uncached, repeated for the upper four entries.
///
/// What a processor coming out of reset finds there, and so what a guest's
/// own copy of the register holds when its processor is reset.
pub const PAT_AT_RESET: u64 = 0x0007_0406_0007_0406;

/// The value of `IA32_PAT` whose entries name `entries`, in entry order.
const fn table(entries: [MemoryType; 8]) -> u64 {
    /// Bits of the register each entry takes: one byte.
    const ENTRY_BITS: usize = 8;
    let mut value = 0;
    let mut entry = 0;
    while entry < entries.len() {
        value |= (entries[entry] as u64) << (entry * ENTRY_BITS);
        entry += 1;
    }
    value
}

/// Establishes [`PAT_POLICY`] on the calling processor.
///
/// Reports whether it had to be written. A processor fresh from firmware needs
/// the write, the policy's upper half not being the reset layout; one that
/// already holds the policy — the boot processor once the loader has run on it
/// — writes nothing, which is the only case that costs nothing.
///
/// # Errors
///
/// [`PagingError::PatUnsupported`] if the processor does not implement the page
/// attribute table, in which case `PWT` and `PCD` mean something this crate
/// does not model and no mapping it makes would have the cache type it asked
/// for.
///
/// # Safety
///
/// The calling processor must be in bring-up: it must not yet be using any
/// mapping whose `PWT`/`PCD` bits select an entry whose meaning this changes,
/// its own code and stack must be reached through write-back mappings, and no
/// other processor may be changing memory types at the same time. The
/// transition below leaves the processor with caching disabled for the length
/// of two `WBINVD`s, so it must also not be holding anything time-critical
/// open.
///
/// On the boot processor these hold while the address space is being built,
/// before anything of pulzar's is mapped. On an application processor they hold
/// at its entry point, before it maps or touches anything of its own.
pub unsafe fn establish_pat() -> Result<bool, PagingError> {
    if !processor::features().contains(Features::PAGE_ATTRIBUTE_TABLE) {
        return Err(PagingError::PatUnsupported);
    }
    let mut pat = Msr::new(IA32_PAT);
    // SAFETY: the feature check above proves `IA32_PAT` exists, and reading an
    // MSR has no side effects.
    if unsafe { pat.read() } == PAT_POLICY {
        return Ok(false);
    }
    interrupts::without_interrupts(|| {
        // SAFETY: the caller's contract carries the whole of this — bring-up,
        // write-back code and stack, no concurrent memory-type change — and
        // interrupts are masked, so nothing runs between the steps.
        unsafe { transition(&mut pat) };
    });
    Ok(true)
}

/// Writes [`PAT_POLICY`] with the cache and translation-buffer transition the
/// architecture requires around a change of memory-type settings.
///
/// No-fill caching first so nothing new is cached from mappings whose type is
/// about to change; write back and invalidate so nothing already cached under
/// the old interpretation survives; flush translations so no cached entry
/// carries the old type with it. Then the write, then the same two steps again
/// before caching is restored, so the processor resumes with nothing left over
/// from either side of the change.
///
/// # Safety
///
/// As [`establish_pat`], and interrupts must already be masked: the processor
/// spends the middle of this with caching disabled and with no valid cached
/// translations, and a handler entered there would run under memory types that
/// are in the middle of changing.
unsafe fn transition(pat: &mut Msr) {
    let cr0 = Cr0::read();
    // SAFETY: `CD` set with `NW` clear is the architecture's no-fill mode, valid
    // at any time; the original value is restored below.
    unsafe {
        Cr0::write(
            cr0.union(Cr0Flags::CACHE_DISABLE)
                .difference(Cr0Flags::NOT_WRITE_THROUGH),
        );
    }
    write_back_and_invalidate();
    flush_translations();
    // SAFETY: every field of `PAT_POLICY` encodes a memory type the architecture
    // defines, so the write cannot fault, and the caches and translation buffers
    // have just been emptied of anything that depended on the old value.
    unsafe { pat.write(PAT_POLICY) };
    write_back_and_invalidate();
    flush_translations();
    // SAFETY: restoring the value read a moment ago, on the same processor.
    unsafe { Cr0::write(cr0) };
}

/// Writes every dirty cache line back and invalidates the caches.
fn write_back_and_invalidate() {
    // SAFETY: `WBINVD` is valid in ring 0 on every processor this runs on and
    // has no operands. It is slow and it is architecturally required here: the
    // lines it writes back were cached under a memory-type interpretation that
    // is about to stop applying.
    unsafe { asm!("wbinvd", options(nostack, preserves_flags)) };
}

/// Drops every cached translation this processor has, global ones included.
///
/// Reloading the page table root leaves global translations behind, and
/// firmware is free to have marked its own mappings global — so those are
/// reached the only way they can be, by taking global translations away for as
/// long as it takes the processor to notice.
///
/// The one implementation of "drop everything", shared by the page attribute
/// table transition, by the shootdown that answers [`crate::shootdown::Flush`]
/// with no range, and by dropping the firmware half of the address space.
pub(crate) fn flush_translations() {
    tlb::flush_all();
    let cr4 = Cr4::read();
    if cr4.contains(Cr4Flags::PAGE_GLOBAL) {
        // SAFETY: clearing `CR4.PGE` invalidates all global translations and is
        // architecturally permitted at any time; the original value is restored
        // immediately, so nothing observes the intermediate state.
        unsafe {
            Cr4::write(cr4.difference(Cr4Flags::PAGE_GLOBAL));
            Cr4::write(cr4);
        }
    }
}

const _: () = {
    /// Every value of the three bits the architecture defines encodings in.
    const ENCODINGS: u8 = 8;
    let mut encoding = 0;
    while encoding < ENCODINGS {
        if let Some(memory_type) = MemoryType::from_encoding(encoding) {
            assert!(
                PatIndex::of(memory_type).memory_type() as u8 == memory_type as u8,
                "every memory type must be named by an entry of the table, so that any type a \
                 guest chooses can be mapped with",
            );
        }
        encoding += 1;
    }
};
const _: () = assert!(
    PatIndex::WRITE_BACK.memory_type() as u8 == MemoryType::WriteBack as u8,
    "entry zero must be write-back, which is what a mapping with none of the three bits set is",
);
const _: () = assert!(
    PAT_POLICY == 0x0005_0106_0007_0406,
    "the policy must be the table spelled out, entry by entry: write-back, write-through, \
     uncached-minus, uncached, write-back, write-combining, write-protected, uncached",
);
const _: () = assert!(
    PAT_POLICY & u32::MAX as u64 == PAT_AT_RESET & u32::MAX as u64,
    "the four entries PCD and PWT select on their own must be the reset layout, which is what \
     lets a mapping name its cache type without the PAT bit",
);
