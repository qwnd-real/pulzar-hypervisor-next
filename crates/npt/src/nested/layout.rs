//! Where, in the guest's own nested tables, what each composed table describes
//! comes from.
//!
//! A composed table is always four levels, because the processor walks it in
//! the hypervisor's own paging mode. The guest's tables have whatever shape its
//! paging mode gave them — two levels of four-byte entries, three of eight with
//! four pointers on top, four, or five — so the levels do not line up one to
//! one, and this is the one place that says how they line up for each format.
//!
//! Every composed table on the path to an address is one of four things:
//!
//! - the **root**, which the root key names;
//! - **structural**, connecting levels the guest's format does not have, and
//!   derived from nothing of the guest's;
//! - a **shadow** of one of the guest's tables, whose entries are slices of
//!   that table's entries in a fixed correspondence ([`Mapping`]) — and which
//!   is named by one entry of the guest's level above, unless the root key
//!   names it;
//! - a **split** of one of the guest's large pages, whose entries are all
//!   slices of that one entry.
//!
//! A composed entry linking a table below is derived from exactly the guest's
//! entry that names the guest's table that table shadows (or splits): a write
//! to that entry is what has to remove the link. So a split table needs nothing
//! watched of its own, and only shadows are registered with the tracker.

use x86_64::PhysAddr;

use crate::tree::walk::Level;

/// The format of the guest's nested page tables, which the guest's own paging
/// mode at its `VMRUN` decides: the second translation uses the paging mode the
/// hypervisor that executed `VMRUN` was in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NptFormat {
    /// Legacy paging: a directory and a page table of 1 024 four-byte entries
    /// each.
    Legacy2 {
        /// Whether a directory entry may describe 4 MiB, the guest having
        /// enabled page-size extensions.
        pse: bool,
    },
    /// Legacy paging with physical-address extension: four pointers, then a
    /// directory and a page table of 512 eight-byte entries.
    Pae3,
    /// Four-level long-mode paging.
    Long4,
    /// Five-level long-mode paging.
    Long5,
}

impl NptFormat {
    /// One past the highest guest's guest's physical address the composed
    /// tables describe in this format.
    ///
    /// A composed table has four levels and so reaches 2⁴⁸ bytes; the two
    /// legacy formats translate a 32-bit address. What lies above either has
    /// no translation the processor could walk, and is answered as an address
    /// the machine does not have.
    #[must_use]
    pub const fn limit(self) -> u64 {
        match self {
            Self::Legacy2 { .. } | Self::Pae3 => 1 << 32,
            Self::Long4 | Self::Long5 => 1 << 48,
        }
    }

    /// How many entries a walk of the guest's tables reads at most.
    #[must_use]
    pub const fn depth(self) -> usize {
        match self {
            Self::Legacy2 { .. } => 2,
            Self::Pae3 => 3,
            Self::Long4 => 4,
            Self::Long5 => 5,
        }
    }

    /// How many bytes one of the guest's entries takes.
    #[must_use]
    pub const fn width(self) -> u16 {
        match self {
            Self::Legacy2 { .. } => 4,
            Self::Pae3 | Self::Long4 | Self::Long5 => 8,
        }
    }
}

/// One entry of the guest's nested tables a walk read, in the order the walk
/// read them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    /// The guest's page the entry is in.
    pub page: PhysAddr,
    /// Where in the page it is.
    pub offset: u16,
    /// What it said once the walk had recorded its access in it, as many bytes
    /// as the format's entries take.
    pub value: u64,
    /// The guest's table it names, or `None` for the entry the walk ended at.
    pub table: Option<PhysAddr>,
}

impl Link {
    /// A link that names nothing, standing in for the ones a chain has not
    /// filled.
    const NONE: Self = Self {
        page: PhysAddr::zero(),
        offset: 0,
        value: 0,
        table: None,
    };
}

/// The entries one walk of the guest's tables read, from the top down.
///
/// The composed tables are checked against it after a leaf derived from it is
/// installed: an entry that has changed since the walk read it is a write the
/// leaf may not survive.
#[derive(Clone, Copy, Debug)]
pub struct Chain {
    links: [Link; MAXIMUM_DEPTH],
    len: usize,
}

impl Chain {
    /// A chain no walk has added to.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            links: [Link::NONE; MAXIMUM_DEPTH],
            len: 0,
        }
    }

    /// Adds the next entry a walk read, or answers `false` where the chain is
    /// already as long as any format's walk.
    ///
    /// # Safety
    ///
    /// `link.page` must be a page of ordinary memory the guest owns, reached
    /// through the window the composer it is handed to was built with: the
    /// composer reads the entry back through that window, and the window is
    /// only a valid way to read memory the machine really has.
    pub unsafe fn push(&mut self, link: Link) -> bool {
        let Some(slot) = self.links.get_mut(self.len) else {
            return false;
        };
        *slot = link;
        self.len += 1;
        true
    }

    /// The entries, from the top down.
    #[must_use]
    pub fn links(&self) -> &[Link] {
        &self.links[..self.len]
    }
}

impl Default for Chain {
    fn default() -> Self {
        Self::new()
    }
}

/// How the entries of a composed table correspond to the entries of the
/// guest's table it shadows.
///
/// The guest's entries `count` of them from byte `base`, `width` bytes each;
/// each one is the source of `ratio` consecutive composed entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mapping {
    /// The byte of the guest's page the first entry begins at.
    pub(crate) base: u16,
    /// Bytes in one of the guest's entries.
    pub(crate) width: u16,
    /// Composed entries per entry of the guest's.
    pub(crate) ratio: u16,
    /// How many of the guest's entries the composed table covers.
    pub(crate) count: u16,
}

impl Mapping {
    /// The guest's table of 512 eight-byte entries, one composed entry each.
    pub(crate) const WHOLE: Self = Self {
        base: 0,
        width: 8,
        ratio: 1,
        count: ENTRIES,
    };

    /// One eight-byte entry at the front of the guest's page, on which every
    /// composed entry depends: the first entry of a five-level root.
    pub(crate) const FIRST: Self = Self {
        base: 0,
        width: 8,
        ratio: ENTRIES,
        count: 1,
    };

    /// The composed entries derived from any of the guest's entries a write of
    /// the bytes `first..end` of its page overlaps, or `None` where it
    /// overlaps none of them.
    pub(crate) fn derived(self, first: u16, end: u16) -> Option<core::ops::Range<u16>> {
        let span = self.width * self.count;
        let start = first.max(self.base);
        let stop = end.min(self.base + span);
        if start >= stop {
            return None;
        }
        let low = (start - self.base) / self.width;
        let high = (stop - 1 - self.base) / self.width;
        Some(low * self.ratio..(high + 1) * self.ratio)
    }

    /// Where in the guest's page the entry composed entry `index` is a slice
    /// of begins.
    pub(crate) const fn source(self, index: u16) -> u16 {
        self.base + index / self.ratio * self.width
    }

    /// The same mapping, packed into one word for a field read without a lock.
    pub(crate) const fn packed(self) -> u64 {
        // Every field is below 2¹⁶, so each takes its own sixteen bits.
        (self.base as u64)
            | ((self.width as u64) << 16)
            | ((self.ratio as u64) << 32)
            | ((self.count as u64) << 48)
    }

    /// A mapping out of the word [`Mapping::packed`] made of it, or `None` for
    /// the word that says no mapping at all.
    pub(crate) const fn unpacked(word: u64) -> Option<Self> {
        if word == 0 {
            return None;
        }
        Some(Self {
            base: field(word, 0),
            width: field(word, 16),
            ratio: field(word, 32),
            count: field(word, 48),
        })
    }
}

/// The sixteen bits of `word` from bit `shift`.
const fn field(word: u64, shift: u32) -> u16 {
    // Masked to sixteen bits first, so nothing is lost.
    ((word >> shift) & 0xFFFF) as u16
}

/// What a composed table on the path to an address is to describe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// Nothing of the guest's.
    Structural,
    /// The guest's table at `page`, as `mapping` says, named by the guest's
    /// entry `parent` — or by the root key, where `parent` is zero.
    Shadow {
        /// The guest's table.
        page: PhysAddr,
        /// The entry naming it, accessed and dirty bits cleared.
        parent: u64,
        /// How the entries correspond.
        mapping: Mapping,
    },
    /// Slices of the guest's large page `leaf`, accessed and dirty bits
    /// cleared.
    Split {
        /// The entry describing it.
        leaf: u64,
    },
}

/// What the composed tables on the path to one address are to describe: the
/// root, and the tables at the three levels below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    /// The root, whose source the key fixes for every format but five-level,
    /// where it is the guest's table the first entry of the key's page names.
    pub(crate) root: Source,
    /// The tables of 1 GiB entries, 2 MiB entries and 4 KiB entries, in that
    /// order.
    pub(crate) below: [Source; 3],
}

impl Plan {
    /// The source of the composed table whose entries are at `level`.
    pub(crate) const fn at(&self, level: Level) -> Source {
        match level {
            Level::Root => self.root,
            Level::Pointer => self.below[0],
            Level::Directory => self.below[1],
            Level::Page => self.below[2],
        }
    }
}

/// What the composed tables on the path to `l2` are to describe, for a guest's
/// tables of `format` rooted at `root` and walked as `chain` says.
///
/// `None` where the chain is not a walk of that format to a leaf, which a walk
/// that succeeded never is, or where `l2` is past what the composed tables of
/// that format describe.
pub(crate) fn plan(format: NptFormat, root: PhysAddr, chain: &Chain, l2: u64) -> Option<Plan> {
    let links = chain.links();
    if links.is_empty() || links.len() > format.depth() || l2 >= format.limit() {
        return None;
    }
    let key = root.align_down(PAGE);
    match format {
        NptFormat::Long4 => Some(Plan {
            root: Source::Shadow {
                page: key,
                parent: 0,
                mapping: Mapping::WHOLE,
            },
            below: long(links)?,
        }),
        NptFormat::Long5 => {
            let (top, rest) = links.split_first()?;
            Some(Plan {
                root: shadow(top, Mapping::WHOLE)?,
                below: long(rest)?,
            })
        }
        NptFormat::Pae3 => {
            let (pointer, rest) = links.split_first()?;
            let directory = rest.first();
            Some(Plan {
                root: Source::Structural,
                below: [
                    Source::Shadow {
                        page: key,
                        parent: 0,
                        mapping: Mapping {
                            base: offset(root),
                            width: 8,
                            ratio: 1,
                            count: PAE_POINTERS,
                        },
                    },
                    shadow(pointer, Mapping::WHOLE)?,
                    below(directory?, Mapping::WHOLE),
                ],
            })
        }
        NptFormat::Legacy2 { .. } => {
            let directory = links.first()?;
            let gigabyte = index(l2, Level::Pointer);
            let half = index(l2, Level::Directory) & 1;
            Some(Plan {
                root: Source::Structural,
                below: [
                    Source::Structural,
                    Source::Shadow {
                        page: key,
                        parent: 0,
                        mapping: Mapping {
                            base: gigabyte * LEGACY_PER_GIGABYTE * 4,
                            width: 4,
                            ratio: 2,
                            count: LEGACY_PER_GIGABYTE,
                        },
                    },
                    below(
                        directory,
                        Mapping {
                            base: half * ENTRIES * 4,
                            width: 4,
                            ratio: 1,
                            count: ENTRIES,
                        },
                    ),
                ],
            })
        }
    }
}

/// The tables below a long-mode root, from the walk's entries at the root's
/// level downwards.
fn long(links: &[Link]) -> Option<[Source; 3]> {
    let pointer = shadow(links.first()?, Mapping::WHOLE)?;
    let directory = below(links.get(1)?, Mapping::WHOLE);
    // A gigabyte the guest describes with one entry is split for the levels
    // below as well, whatever the walk read past it — which it read nothing
    // past.
    let page = match directory {
        Source::Split { .. } => directory,
        _ => below(links.get(2)?, Mapping::WHOLE),
    };
    Some([pointer, directory, page])
}

/// What the composed table below the walk's entry `link` is: a shadow of the
/// guest's table it names, or a split of the large page it describes.
fn below(link: &Link, mapping: Mapping) -> Source {
    shadow(link, mapping).unwrap_or(Source::Split {
        leaf: masked(link.value),
    })
}

/// A shadow of the guest's table `link` names, or `None` where it names none.
fn shadow(link: &Link, mapping: Mapping) -> Option<Source> {
    Some(Source::Shadow {
        page: link.table?,
        parent: masked(link.value),
        mapping,
    })
}

/// An entry of the guest's with the two bits taken out that record what was
/// done through it rather than what it says.
pub(crate) const fn masked(value: u64) -> u64 {
    value & !(ACCESSED | DIRTY)
}

/// Whether the guest's leaf `value` records a write through it.
pub(crate) const fn dirty(value: u64) -> bool {
    value & DIRTY != 0
}

/// The index of the entry at `level` of a composed table on the path to `l2`,
/// as the sixteen bits a mapping counts in.
fn index(l2: u64, level: Level) -> u16 {
    let index = level.index(PhysAddr::new_truncate(l2));
    u16::from(index)
}

/// The byte of its page a pointer table of the physical-address extension
/// begins at, out of the root that names it: it is 32-byte aligned rather than
/// a page, and the bits of the root below that are its caching attributes or
/// ignored.
fn offset(root: PhysAddr) -> u16 {
    // Masked to an offset within a page first.
    (root.as_u64() & (PAGE - 1) & !(PAE_ALIGN - 1)) as u16
}

/// Entries in one composed table, and in each of the guest's tables of
/// eight-byte entries.
const ENTRIES: u16 = 512;

/// Entries of a legacy directory one gigabyte of composed table covers: 4 MiB
/// each.
const LEGACY_PER_GIGABYTE: u16 = 256;

/// The pointers of the physical-address extension.
const PAE_POINTERS: u16 = 4;

/// What the pointers of the physical-address extension are aligned to.
const PAE_ALIGN: u64 = 32;

/// The most entries any format's walk reads.
const MAXIMUM_DEPTH: usize = 5;

/// Bytes in a page.
const PAGE: u64 = 4096;

/// The bit an entry of any format records an access through it with.
const ACCESSED: u64 = 1 << 5;

/// The bit a leaf of any format records a write through it with.
const DIRTY: u64 = 1 << 6;

const _: () = assert!(
    NptFormat::Long5.depth() == MAXIMUM_DEPTH,
    "a chain holds as many entries as the deepest format's walk reads",
);

#[cfg(test)]
mod tests {
    //! The correspondence of composed tables to the guest's, for each format,
    //! against walks written out by hand.

    use x86_64::PhysAddr;

    use super::{Chain, Link, Mapping, NptFormat, Source, masked, plan};

    /// A walk through these entries, each naming the next page unless it is
    /// the last.
    fn chain(links: &[(u64, u16, u64)]) -> Chain {
        let mut chain = Chain::new();
        for (at, (page, offset, value)) in links.iter().enumerate() {
            let table = links.get(at + 1).map(|next| PhysAddr::new(next.0));
            // SAFETY: the composer this chain could be handed to is never built
            // here, so nothing reads these pages back.
            assert!(unsafe {
                chain.push(Link {
                    page: PhysAddr::new(*page),
                    offset: *offset,
                    value: *value,
                    table,
                })
            });
        }
        chain
    }

    #[test]
    fn four_level_tables_line_up_level_for_level() {
        let walk = chain(&[
            (0x1000, 8, 0x2007),
            (0x2000, 16, 0x3027),
            (0x3000, 24, 0x4067),
            (0x4000, 32, 0x5007),
        ]);
        let plan = plan(NptFormat::Long4, PhysAddr::new(0x1000), &walk, 0).expect("a walk");
        assert_eq!(
            plan.root,
            Source::Shadow {
                page: PhysAddr::new(0x1000),
                parent: 0,
                mapping: Mapping::WHOLE
            }
        );
        assert_eq!(
            plan.below,
            [
                Source::Shadow {
                    page: PhysAddr::new(0x2000),
                    parent: 0x2007,
                    mapping: Mapping::WHOLE
                },
                Source::Shadow {
                    page: PhysAddr::new(0x3000),
                    parent: masked(0x3027),
                    mapping: Mapping::WHOLE
                },
                Source::Shadow {
                    page: PhysAddr::new(0x4000),
                    parent: masked(0x4067),
                    mapping: Mapping::WHOLE
                },
            ],
            "the accessed and dirty bits are left out of what a table is checked against"
        );
    }

    #[test]
    fn a_large_page_of_the_guests_is_split_for_every_level_below_it() {
        let gigabyte = chain(&[(0x1000, 0, 0x2007), (0x2000, 0, 0x4000_0087)]);
        let plan = plan(NptFormat::Long4, PhysAddr::new(0x1000), &gigabyte, 0).expect("a walk");
        let split = Source::Split { leaf: 0x4000_0087 };
        assert_eq!(plan.below[1], split);
        assert_eq!(
            plan.below[2], split,
            "the split of a split is the same split"
        );
    }

    #[test]
    fn a_five_level_root_shadows_the_table_the_first_entry_names() {
        let walk = chain(&[
            (0x1000, 0, 0x2007),
            (0x2000, 8, 0x3007),
            (0x3000, 0, 0x4007),
            (0x4000, 0, 0x5087),
        ]);
        let plan = plan(NptFormat::Long5, PhysAddr::new(0x1000), &walk, 0).expect("a walk");
        assert_eq!(
            plan.root,
            Source::Shadow {
                page: PhysAddr::new(0x2000),
                parent: 0x2007,
                mapping: Mapping::WHOLE
            }
        );
        assert_eq!(
            plan.below[2],
            Source::Split { leaf: 0x5087 },
            "a 2 MiB page of the guest's"
        );
    }

    #[test]
    fn the_four_pointers_are_a_slice_of_the_page_the_root_points_into() {
        let walk = chain(&[
            (0x1000, 0x1E0 + 16, 0x2001),
            (0x2000, 0, 0x3007),
            (0x3000, 0, 0x4007),
        ]);
        // The root's caching attributes are no part of where the pointers are.
        let plan = plan(NptFormat::Pae3, PhysAddr::new(0x11F8), &walk, 2 << 30).expect("a walk");
        assert_eq!(plan.root, Source::Structural);
        assert_eq!(
            plan.below[0],
            Source::Shadow {
                page: PhysAddr::new(0x1000),
                parent: 0,
                mapping: Mapping {
                    base: 0x1E0,
                    width: 8,
                    ratio: 1,
                    count: 4
                }
            }
        );
    }

    #[test]
    fn legacy_tables_are_halved_and_doubled_against_composed_ones() {
        // An address in the third gigabyte, in the odd half of its 4 MiB.
        let l2 = (2 << 30) | (5 << 21);
        let walk = chain(&[(0x1000, 0x800 + 8, 0x2007), (0x2000, 0x800, 0x3007)]);
        let plan = plan(
            NptFormat::Legacy2 { pse: true },
            PhysAddr::new(0x1000),
            &walk,
            l2,
        )
        .expect("a walk");
        assert_eq!(plan.below[0], Source::Structural);
        assert_eq!(
            plan.below[1],
            Source::Shadow {
                page: PhysAddr::new(0x1000),
                parent: 0,
                mapping: Mapping {
                    base: 0x800,
                    width: 4,
                    ratio: 2,
                    count: 256
                }
            },
            "a gigabyte of composed directory is the third quarter of the guest's"
        );
        assert_eq!(
            plan.below[2],
            Source::Shadow {
                page: PhysAddr::new(0x2000),
                parent: 0x2007,
                mapping: Mapping {
                    base: 0x800,
                    width: 4,
                    ratio: 1,
                    count: 512
                }
            },
            "and a composed page table the second half of the guest's"
        );
    }

    #[test]
    fn a_write_reaches_exactly_the_composed_entries_derived_from_what_it_overlaps() {
        assert_eq!(Mapping::WHOLE.derived(16, 24), Some(2..3));
        assert_eq!(Mapping::WHOLE.derived(15, 17), Some(1..3), "straddling two");
        assert_eq!(Mapping::FIRST.derived(4, 5), Some(0..512));
        assert_eq!(Mapping::FIRST.derived(8, 16), None);
        let legacy = Mapping {
            base: 0x400,
            width: 4,
            ratio: 2,
            count: 256,
        };
        assert_eq!(legacy.derived(0x404, 0x408), Some(2..4));
        assert_eq!(legacy.derived(0x3FC, 0x400), None, "the quarter before");
        assert_eq!(legacy.derived(0x800, 0x804), None, "and the one after");
        assert_eq!(legacy.source(3), 0x404);
        assert_eq!(Mapping::unpacked(legacy.packed()), Some(legacy));
        assert_eq!(Mapping::unpacked(0), None);
    }
}
