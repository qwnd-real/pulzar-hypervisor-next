//! **Write-back everywhere**, which is the absence of both cache bits rather
//! than a bit of its own. The effective memory type of a guest access is the
//! guest's own combined with the nested one, and write-back is the identity
//! element of that combination: not a claim that the memory is cacheable, but
//! the only encoding that leaves a guest free to mark its own device apertures
//! uncacheable and be obeyed.
@@@@
//! **Write-back for everything the guest's own memory is described with**,
//! which is the absence of all three type bits rather than a bit of its own.
//! The effective memory type of a guest access is the guest's own combined
//! with the nested one, and write-back is the identity element of that
//! combination: not a claim that the memory is cacheable, but the only encoding
//! that leaves a guest free to mark its own device apertures uncacheable and be
//! obeyed. A leaf may name any entry of the page attribute table, which is what
//! a table composed for a guest's guest needs: there the nested type is the one
//! the guest chose, and has to be carried rather than replaced.
//!
//! **The type bits where the level puts them.** `PWT` and `PCD` sit in the same
//! two places at every level; the third, `PAT`, is bit 7 of a page table's
//! entry and bit 12 of a large page's, where bit 7 already says the entry is a
//! page. So a large leaf's address starts above bit 12, and is read with the
//! level in hand.
@@@@
use x86_64::{PhysAddr, structures::paging::PageTableFlags};

use crate::{
    map::{Access, Kind, RegionTag, Trap},
@@@@
use paging::cpu::PatIndex;
use x86_64::{PhysAddr, structures::paging::PageTableFlags};

use crate::{
    map::{Access, Kind, RegionTag, Trap},
@@@@
    /// A run of `kind` beginning at `frame`, as much of it as one entry of
    /// `level` describes.
    Leaf {
        /// What a guest finds there.
        kind: Kind,
        /// The level the entry sits at.
        level: Level,
        /// Where the run really is.
        frame: PhysAddr,
    },
}
@@@@
    /// A run of `kind` beginning at `frame`, as much of it as one entry of
    /// `level` describes, of the memory type the page attribute table's entry
    /// `memory` names.
    Leaf {
        /// What a guest finds there.
        kind: Kind,
        /// The level the entry sits at.
        level: Level,
        /// Where the run really is.
        frame: PhysAddr,
        /// The nested memory type.
        memory: PatIndex,
    },
}
@@@@
        Entry::Leaf { kind, level, frame } => match permitted(kind) {
            Some(access) => quadword(permissions(access).union(large(level)), frame.as_u64()),
            None => 0,
        },
    }
}
@@@@
        Entry::Leaf {
            kind,
            level,
            frame,
            memory,
        } => match permitted(kind) {
            Some(access) => leaf(permissions(access), level, frame.as_u64(), memory),
            None => 0,
        },
    }
}
@@@@
/// Where what the entry names begins: the table below it, or the memory a leaf
/// describes.
pub(crate) const fn frame(value: u64) -> PhysAddr {
    PhysAddr::new_truncate(value & ADDRESS)
}
@@@@
/// Where the table an entry names begins, or the page a page table's entry
/// describes.
///
/// Not the memory a large page describes, whose address starts above the bit
/// that carries the third of its type bits: that is [`leaf_frame`].
pub(crate) const fn frame(value: u64) -> PhysAddr {
    PhysAddr::new_truncate(value & ADDRESS)
}

/// Where the memory a leaf at `level` describes begins.
pub(crate) const fn leaf_frame(value: u64, level: Level) -> PhysAddr {
    PhysAddr::new_truncate(value & ADDRESS & !offset(level))
}

/// The entry of the page attribute table a leaf at `level` selects.
pub(crate) const fn memory(value: u64, level: Level) -> PatIndex {
    let mut index = 0;
    if value & PageTableFlags::WRITE_THROUGH.bits() != 0 {
        index |= PWT_INDEX;
    }
    if value & PageTableFlags::NO_CACHE.bits() != 0 {
        index |= PCD_INDEX;
    }
    if value & pat(level) != 0 {
        index |= PAT_INDEX;
    }
    PatIndex::new_truncate(index)
}
@@@@
/// The entry describing the `slot`th slice of what `value` describes, one level
/// down.
///
/// The same memory with the same permissions and the same memory type, which is
/// what makes splitting a large page change no translation. The only bit that
/// moves is the one saying an entry describes memory, and only where the level
/// below is the page table, whose entries describe memory without it.
pub(crate) const fn narrowed(value: u64, below: Level, slot: u64) -> u64 {
    let inherited = PageTableFlags::from_bits_retain(value)
        .difference(PageTableFlags::HUGE_PAGE)
        .union(large(below));
    quadword(inherited, frame(value).as_u64() + slot * below.span())
}
@@@@
/// The entry describing the `slot`th slice of what the leaf `value` at `level`
/// describes, at the level `below` it.
///
/// The same memory with the same permissions and the same memory type, which is
/// what makes splitting a large page change no translation. What moves is the
/// bit saying an entry describes memory, which a page table's entries do
/// without, and with it the type bit that shares its place there.
pub(crate) const fn narrowed(value: u64, level: Level, below: Level, slot: u64) -> u64 {
    let memory = memory(value, level);
    let permissions = PageTableFlags::from_bits_retain(value & !type_bits(memory, level))
        .difference(PageTableFlags::HUGE_PAGE);
    leaf(
        permissions,
        below,
        leaf_frame(value, level).as_u64() + slot * below.span(),
        memory,
    )
}
@@@@
/// One entry's quadword: what it says, and where what it names begins.
///
/// The address is masked rather than trusted, because an address that was not a
/// page boundary would otherwise put its low bits where the flags are.
const fn quadword(flags: PageTableFlags, frame: u64) -> u64 {
    (flags.bits() & !ADDRESS) | (frame & ADDRESS)
}
@@@@
/// A leaf's quadword: `flags`, the bit saying it is a page where `level` needs
/// one, the memory beginning at `frame`, and the type bits selecting `memory`.
///
/// The address is masked to the level's own alignment, which for a large page
/// clears the bit its third type bit is kept in.
const fn leaf(flags: PageTableFlags, level: Level, frame: u64, memory: PatIndex) -> u64 {
    quadword(flags.union(large(level)), frame & !offset(level)) | type_bits(memory, level)
}

/// The bits of a leaf at `level` that select the page attribute table's entry
/// `memory`.
const fn type_bits(memory: PatIndex, level: Level) -> u64 {
    let index = memory.get() as usize;
    let mut bits = 0;
    if index & PWT_INDEX != 0 {
        bits |= PageTableFlags::WRITE_THROUGH.bits();
    }
    if index & PCD_INDEX != 0 {
        bits |= PageTableFlags::NO_CACHE.bits();
    }
    if index & PAT_INDEX != 0 {
        bits |= pat(level);
    }
    bits
}

/// The bit of a leaf at `level` that is the third of its type bits: bit 7 of a
/// page table's entry, and bit 12 of a large page's.
const fn pat(level: Level) -> u64 {
    if matches!(level, Level::Page) {
        PAGE_PAT
    } else {
        LARGE_PAT
    }
}

/// The bits of an address inside the region one leaf at `level` describes,
/// which a leaf's address never has — and which for a large page include the
/// bit that is its third type bit.
const fn offset(level: Level) -> u64 {
    level.span() - 1
}

/// One entry's quadword: what it says, and where what it names begins.
///
/// The address is masked rather than trusted, because an address that was not a
/// page boundary would otherwise put its low bits where the flags are.
const fn quadword(flags: PageTableFlags, frame: u64) -> u64 {
    (flags.bits() & !ADDRESS) | (frame & ADDRESS)
}

/// The bit of the entry index `PWT` contributes.
const PWT_INDEX: usize = 1 << 0;

/// The bit of the entry index `PCD` contributes.
const PCD_INDEX: usize = 1 << 1;

/// The bit of the entry index `PAT` contributes.
const PAT_INDEX: usize = 1 << 2;

/// `PAT` in a page table's entry, where a large page's entry has the bit that
/// says it is a page.
const PAGE_PAT: u64 = 1 << 7;

/// `PAT` in a large page's entry, the lowest bit a page table's entry spends on
/// the address.
const LARGE_PAT: u64 = 1 << 12;
