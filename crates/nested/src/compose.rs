//! What a composed leaf may say, out of the guest's nested tables and this
//! hypervisor's: the policy the composed tables of [`npt::nested`] are kept by.
//!
//! A leaf of the tables a guest's guest runs on describes a region of that
//! guest's physical memory, and may say no more than both levels below it say
//! of it: the guest's tables, mapping the region to what the guest calls
//! physical with the permissions and the memory type the guest gave it, and
//! this hypervisor's tables for the guest, mapping that to the machine. The
//! permissions are the intersection; the memory type is the guest's, this
//! hypervisor's own being write-back everywhere — the type that leaves the
//! other in force — and the guest's leaf selecting it out of the guest's own
//! page-attribute table.
//!
//! A write is permitted only through a guest's leaf that records one, so
//! that the guest's guest's first write through a leaf the guest has not seen
//! written faults, and is recorded in it before the leaf is made writable.
//!
//! Under the guest-mode execute trap the leaf also carries the guest's user
//! bit, which this hypervisor's own tables never clear: marked supervisor
//! only where the guest's tables mark the region so. Under the supervisor
//! shadow-stack check it carries the bit for a region the guest's tables mark
//! for a shadow stack as well, which is no-execute and supervisor.

use npt::{
    Level,
    nested::{NptFormat, Shadowed},
};
use paging::cpu::{MemoryType, PatIndex};
use x86_64::structures::paging::PageTableFlags;

/// The entry of the host's page-attribute table that names the memory type
/// entry `index` of the guest's table `pat` names.
///
/// An encoding the architecture reserves is uncached, which the guest could
/// not have written into its table in the first place.
#[must_use]
pub fn memory(pat: u64, index: u8) -> PatIndex {
    let [entry, ..] = (pat >> (u32::from(index & ENTRY) * u8::BITS)).to_le_bytes();
    PatIndex::of(MemoryType::from_encoding(entry).unwrap_or(MemoryType::Uncached))
}

/// Whether a composed leaf still follows from the guest's entry it was
/// derived from, as the entry says now — the comparison that settles one of
/// the guest's pages composed tables were derived from before every processor
/// writing it faulted.
///
/// Kept only where the guest's entry is a present leaf the guest's guest may
/// use, describing the very memory the composed leaf does with at least its
/// permissions and the same memory type — and, for a leaf marked supervisor,
/// still marking the region so itself: a mark that came of an entry above it
/// is not one this comparison can see. Under the supervisor shadow-stack check
/// a leaf marked supervisor that permits no execution is a shadow stack's,
/// which the guest's entry must still deny execution through. Anything else is
/// taken away, which is never wrong: the next access describes it again. That
/// includes every composed leaf whose memory is not the guest's own at the
/// address the guest's entry names — the hypervisor's memory the guest sees as
/// zeroes, a page given to the guest over a frame of its own — whose answer
/// this comparison cannot repeat without asking this hypervisor's tables again.
#[must_use]
pub fn keeps(shadowed: Shadowed) -> bool {
    let Shadowed { key, leaf, entry } = shadowed;
    // A tree without the execute trap holds a leaf marked supervisor only for
    // a shadow stack, which the guest's entry marks supervisor too.
    let supervisor = key.gmet || (key.shadow_stack && leaf.supervisor);
    let Some((frame, span)) = guests_leaf(key.format, supervisor, leaf.level, entry) else {
        return false;
    };
    let offset = leaf.l2.as_u64() & (span - 1);
    if frame + offset != leaf.frame.as_u64() {
        return false;
    }
    // Without no-execute the bit is reserved, and the guest's guest faults.
    if !key.nxe && entry & NO_EXECUTE != 0 {
        return false;
    }
    let writable = entry & WRITE != 0 && entry & DIRTY != 0;
    let executable = entry & NO_EXECUTE == 0;
    if leaf.access.contains(npt::Access::WRITE) && !writable {
        return false;
    }
    if leaf.access.contains(npt::Access::EXECUTE) && !executable {
        return false;
    }
    if leaf.supervisor && entry & USER != 0 {
        return false;
    }
    if key.shadow_stack
        && leaf.supervisor
        && !leaf.access.contains(npt::Access::EXECUTE)
        && executable
    {
        return false;
    }
    let index = selected(entry, span != PAGE);
    memory(key.l1_pat, index) == leaf.memory
}

/// Where the region the guest's entry `entry` describes begins, in what the
/// guest calls physical, and how large it is — where the entry is a present
/// leaf the guest's guest may use, of a table of the guest's whose entries a
/// composed table's entries at `level` are slices of in `format`,
/// `supervisor` saying whether the guest's guest may use one marked
/// supervisor.
fn guests_leaf(
    format: NptFormat,
    supervisor: bool,
    level: Level,
    entry: u64,
) -> Option<(u64, u64)> {
    let needed = if supervisor { PRESENT } else { PRESENT | USER };
    if entry & needed != needed {
        return None;
    }
    let large = entry & LARGE != 0;
    let legacy = matches!(format, NptFormat::Legacy2 { .. });
    let span = match (format, level) {
        (_, Level::Page) => PAGE,
        (NptFormat::Legacy2 { pse: true }, Level::Directory) if large => LEGACY_LARGE,
        (NptFormat::Pae3 | NptFormat::Long4 | NptFormat::Long5, Level::Directory) if large => {
            DIRECTORY
        }
        (NptFormat::Long4 | NptFormat::Long5, Level::Pointer) if large => POINTER,
        _ => return None,
    };
    let frame = if legacy && span == LEGACY_LARGE {
        (entry & LEGACY_LOW) | ((entry & LEGACY_HIGH) << LEGACY_HIGH_SHIFT)
    } else if legacy {
        entry & LEGACY_ADDRESS
    } else {
        entry & ADDRESS & !(span - 1)
    };
    Some((frame, span))
}

/// The entry of the guest's page-attribute table the guest's leaf `entry`
/// selects, `large` saying whether it describes more than a page.
fn selected(entry: u64, large: bool) -> u8 {
    let attribute = if large { LARGE_PAT } else { SMALL_PAT };
    u8::from(entry & WRITE_THROUGH != 0)
        | u8::from(entry & CACHE_DISABLE != 0) << 1
        | u8::from(entry & attribute != 0) << 2
}

/// The bits of an entry index into a page-attribute table.
const ENTRY: u8 = 0b111;

const PRESENT: u64 = PageTableFlags::PRESENT.bits();
const WRITE: u64 = PageTableFlags::WRITABLE.bits();
const USER: u64 = PageTableFlags::USER_ACCESSIBLE.bits();
const WRITE_THROUGH: u64 = PageTableFlags::WRITE_THROUGH.bits();
const CACHE_DISABLE: u64 = PageTableFlags::NO_CACHE.bits();
const DIRTY: u64 = PageTableFlags::DIRTY.bits();
const LARGE: u64 = PageTableFlags::HUGE_PAGE.bits();
const NO_EXECUTE: u64 = PageTableFlags::NO_EXECUTE.bits();
/// The attribute bit of a leaf describing a page.
const SMALL_PAT: u64 = 1 << 7;
/// The attribute bit of a leaf describing more.
const LARGE_PAT: u64 = 1 << 12;
/// The address bits of an eight-byte entry.
const ADDRESS: u64 = 0x000F_FFFF_FFFF_F000;
/// The address bits of a four-byte entry naming a page.
const LEGACY_ADDRESS: u64 = 0xFFFF_F000;
/// The low address bits of a four-byte entry describing 4 MiB.
const LEGACY_LOW: u64 = 0xFFC0_0000;
/// The bits of a four-byte entry describing 4 MiB that hold address bits from
/// 32 up.
const LEGACY_HIGH: u64 = 0x001F_E000;
/// How far those bits are from the address bits they hold.
const LEGACY_HIGH_SHIFT: u32 = 19;
/// Bytes in a page.
const PAGE: u64 = 1 << 12;
/// Bytes a four-byte directory entry describes.
const LEGACY_LARGE: u64 = 1 << 22;
/// Bytes an eight-byte directory entry describes.
const DIRECTORY: u64 = 1 << 21;
/// Bytes an eight-byte pointer-table entry describes.
const POINTER: u64 = 1 << 30;

#[cfg(test)]
mod tests {
    //! The comparison against entries of the guest's written out by hand.

    use npt::{
        Access, Level,
        nested::{ComposedLeaf, NptFormat, RootKey, Shadowed},
    };
    use paging::cpu::{MemoryType, PAT_AT_RESET, PatIndex};
    use x86_64::PhysAddr;

    use super::{keeps, memory};

    /// Present, writable, user-accessible, accessed and dirty.
    const LEAF: u64 = 0b110_0111;
    /// Where the guest's leaves here describe memory from.
    const FRAME: u64 = 0x4000_0000;
    /// What makes an entry above the page table describe memory.
    const LARGE: u64 = 1 << 7;

    /// A tree for tables of `format`.
    fn key(format: NptFormat) -> RootKey {
        RootKey {
            l1_ncr3: PhysAddr::new(0x1000),
            format,
            nxe: true,
            gmet: false,
            shadow_stack: false,
            l1_pat: PAT_AT_RESET,
        }
    }

    /// A composed leaf at `level` of what starts at `frame` for `l2`, with
    /// every permission.
    fn composed(level: Level, l2: u64, frame: u64) -> ComposedLeaf {
        ComposedLeaf {
            l2: PhysAddr::new(l2),
            level,
            frame: PhysAddr::new(frame),
            access: Access::all(),
            memory: PatIndex::WRITE_BACK,
            supervisor: false,
        }
    }

    /// Whether `leaf` is kept against `entry` in a tree for `format`.
    fn kept(format: NptFormat, leaf: ComposedLeaf, entry: u64) -> bool {
        keeps(Shadowed {
            key: key(format),
            leaf,
            entry,
        })
    }

    #[test]
    fn a_leaf_is_kept_while_the_guests_entry_still_says_what_it_was_made_of() {
        let page = composed(Level::Page, 0x5000, FRAME);
        assert!(kept(NptFormat::Long4, page, FRAME | LEAF));
        assert!(
            !kept(NptFormat::Long4, page, (FRAME + 0x1000) | LEAF),
            "moved"
        );
        assert!(!kept(NptFormat::Long4, page, FRAME | (LEAF & !1)), "gone");
        assert!(
            !kept(NptFormat::Long4, page, FRAME | (LEAF & !0b100)),
            "not the guest's guest's"
        );
        assert!(
            !kept(NptFormat::Long4, page, FRAME | (LEAF & !(1 << 6))),
            "writable, where the guest's entry records no write"
        );
        let read_only = ComposedLeaf {
            access: Access::empty(),
            ..page
        };
        assert!(
            kept(NptFormat::Long4, read_only, FRAME | (LEAF & !(1 << 6))),
            "and read-only, where it needs to record none"
        );
        assert!(
            !kept(NptFormat::Long4, page, FRAME | LEAF | 1 << 63),
            "executable, where the guest's entry denies it"
        );
        assert!(kept(NptFormat::Long4, read_only, FRAME | LEAF | 1 << 63));
        let reserved = Shadowed {
            key: RootKey {
                nxe: false,
                ..key(NptFormat::Long4)
            },
            leaf: read_only,
            entry: FRAME | LEAF | 1 << 63,
        };
        assert!(!keeps(reserved), "nor where the bit is reserved");
    }

    #[test]
    fn under_the_check_a_shadow_stack_leaf_is_kept_while_the_guests_entry_still_marks_one() {
        let page = composed(Level::Page, 0x5000, FRAME);
        let shadow = ComposedLeaf {
            supervisor: true,
            access: Access::empty(),
            ..page
        };
        let checked = |gmet, leaf, entry| {
            keeps(Shadowed {
                key: RootKey {
                    gmet,
                    shadow_stack: true,
                    ..key(NptFormat::Long4)
                },
                leaf,
                entry,
            })
        };
        let marked = FRAME | (LEAF & !0b110) | 1 << 63;
        for gmet in [false, true] {
            assert!(
                checked(gmet, shadow, marked),
                "execute trap {gmet}: no-execute, supervisor and read-only is a shadow stack"
            );
            assert!(
                !checked(gmet, shadow, marked & !(1 << 63)),
                "execute trap {gmet}: not once the guest's entry permits execution"
            );
            assert!(
                !checked(gmet, shadow, marked | 0b100),
                "execute trap {gmet}: nor once it is marked user"
            );
        }
        assert!(
            !kept(NptFormat::Long4, shadow, marked),
            "and without the check a tree without the trap holds no leaf marked supervisor"
        );
        let executable = ComposedLeaf {
            access: Access::EXECUTE,
            ..shadow
        };
        assert!(
            checked(true, executable, FRAME | (LEAF & !0b100)),
            "while a supervisor leaf that executes owes nothing to the mark"
        );
    }

    #[test]
    fn under_the_execute_trap_the_guests_supervisor_mark_is_compared_too() {
        let page = composed(Level::Page, 0x5000, FRAME);
        let supervisor = ComposedLeaf {
            supervisor: true,
            ..page
        };
        let trapped = |leaf, entry| {
            keeps(Shadowed {
                key: RootKey {
                    gmet: true,
                    ..key(NptFormat::Long4)
                },
                leaf,
                entry,
            })
        };
        let marked = FRAME | (LEAF & !0b100);
        assert!(
            !kept(NptFormat::Long4, supervisor, marked),
            "without the trap an entry marked supervisor permits nothing"
        );
        assert!(trapped(supervisor, marked));
        assert!(
            trapped(page, marked),
            "a leaf marked user permits less than the guest's entry does"
        );
        assert!(
            !trapped(supervisor, FRAME | LEAF),
            "but one marked supervisor no longer follows from an entry marked user"
        );
        assert!(trapped(page, FRAME | LEAF));
    }

    #[test]
    fn a_slice_of_a_larger_leaf_is_compared_against_its_part_of_it() {
        let gigabyte = FRAME | LEAF | LARGE;
        let slice = composed(Level::Directory, 0x4060_0000, FRAME);
        assert!(kept(NptFormat::Long4, slice, FRAME | LEAF | LARGE));
        assert!(
            !kept(NptFormat::Long4, slice, FRAME | LEAF),
            "a directory entry naming a table describes no memory"
        );
        let whole = composed(Level::Pointer, 0x4000_0000, FRAME);
        assert!(kept(NptFormat::Long4, whole, gigabyte));
        assert!(
            !kept(NptFormat::Pae3, whole, gigabyte),
            "the four pointers describe no memory"
        );
        let legacy = NptFormat::Legacy2 { pse: true };
        let upper = composed(Level::Directory, 0x0060_0000, FRAME + 0x20_0000);
        assert!(
            kept(legacy, upper, FRAME | LEAF | LARGE),
            "the upper half of 4 MiB"
        );
        assert!(
            !kept(
                NptFormat::Legacy2 { pse: false },
                upper,
                FRAME | LEAF | LARGE
            ),
            "which describes no memory without the size extension"
        );
        let high = (1u64 << 13) | LEAF | LARGE;
        let above = composed(Level::Directory, 0, 1 << 32);
        assert!(
            kept(legacy, above, high),
            "the address bits a four-byte entry holds above 32"
        );
    }

    #[test]
    fn the_memory_type_is_the_one_the_guests_table_names_for_the_entry() {
        let pat = 0x0001_0005_0004_0006;
        assert_eq!(memory(pat, 0), PatIndex::of(MemoryType::WriteBack));
        assert_eq!(memory(pat, 2), PatIndex::of(MemoryType::WriteThrough));
        assert_eq!(memory(pat, 4), PatIndex::of(MemoryType::WriteProtected));
        assert_eq!(memory(pat, 6), PatIndex::of(MemoryType::WriteCombining));
        assert_eq!(memory(pat, 1), PatIndex::of(MemoryType::Uncached));
        let page = composed(Level::Page, 0, FRAME);
        let through = FRAME | LEAF | 1 << 3;
        assert!(
            !kept(NptFormat::Long4, page, through),
            "an entry selecting another type"
        );
        let write_through = ComposedLeaf {
            memory: PatIndex::of(MemoryType::WriteThrough),
            ..page
        };
        assert!(kept(NptFormat::Long4, write_through, through));
    }
}
