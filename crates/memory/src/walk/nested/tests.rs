//! Nested walks of every format over entries written out by hand, with the
//! access rules of the nested level and what the walk records.

extern crate std;

use core::cell::RefCell;
use std::{collections::BTreeMap, vec::Vec};

use npt::nested::NptFormat;
use x86_64::PhysAddr;

use super::{Entries, NestedAccess, NestedLeaf, NestedTables, Recording, Replaced, Walked, walk};
use crate::{Access, MemoryError};

/// Present, writable and user-accessible.
const OPEN: u64 = 0b111;
/// What makes an entry above the page table describe memory.
const LARGE: u64 = 1 << 7;
/// What records an access through an entry.
const ACCESSED: u64 = 1 << 5;
/// What records a write through a leaf.
const DIRTY: u64 = 1 << 6;
/// What denies execution through an entry.
const NO_EXECUTE: u64 = 1 << 63;
/// Where every leaf here describes memory from, aligned for any size.
const TARGET: u64 = 0x4000_0000;
/// The guest's guest's physical address every walk here is for.
const L2: u64 = 0x1234_5678;
/// What marks an entry user.
const USER: u64 = 0b100;

/// `access`, made at the user privilege.
const fn user(access: Access) -> NestedAccess {
    NestedAccess {
        access,
        supervisor: false,
        shadow_stack: false,
    }
}

/// The guest's memory as a map of entries, with pages the guest may not write
/// and one write of the guest's to land in the middle of a walk.
#[derive(Default)]
struct Memory {
    entries: RefCell<BTreeMap<u64, u64>>,
    readonly: Vec<u64>,
    race: RefCell<Option<(u64, u64)>>,
}

impl Entries for Memory {
    fn read(&self, address: PhysAddr, _: usize) -> Result<u64, MemoryError> {
        Ok(self
            .entries
            .borrow()
            .get(&address.as_u64())
            .copied()
            .unwrap_or(0))
    }

    fn replace(
        &self,
        address: PhysAddr,
        _: usize,
        old: u64,
        new: u64,
    ) -> Result<Replaced, MemoryError> {
        if self.readonly.contains(&(address.as_u64() & !0xFFF)) {
            return Ok(Replaced::Refused);
        }
        let mut entries = self.entries.borrow_mut();
        let raced = self
            .race
            .borrow()
            .is_some_and(|(at, _)| at == address.as_u64());
        if raced && let Some((at, value)) = self.race.borrow_mut().take() {
            entries.insert(at, value);
        }
        let current = entries.entry(address.as_u64()).or_insert(0);
        if *current != old {
            return Ok(Replaced::Lost);
        }
        *current = new;
        Ok(Replaced::Done)
    }
}

/// Tables of `format` translating [`L2`] to [`TARGET`] with a leaf after
/// `levels` entries, each at a page of its own.
struct Fixture {
    memory: Memory,
    tables: NestedTables,
    /// Where each entry the walk reads is, from the top down.
    addresses: Vec<u64>,
}

impl Fixture {
    fn new(format: NptFormat, levels: usize) -> Self {
        let (shifts, bits): (&[u32], u32) = match format {
            NptFormat::Legacy2 { .. } => (&[22, 12], 10),
            NptFormat::Pae3 => (&[30, 21, 12], 9),
            NptFormat::Long4 => (&[39, 30, 21, 12], 9),
            NptFormat::Long5 => (&[48, 39, 30, 21, 12], 9),
        };
        let width = if bits == 10 { 4 } else { 8 };
        // The physical-address extension's root is 32-byte aligned rather
        // than a page, which the pointers' place in their page follows.
        let root = if format == NptFormat::Pae3 {
            0x1000 + 0x40
        } else {
            0x1000
        };
        let memory = Memory::default();
        let mut addresses = Vec::new();
        let mut table = root;
        for (level, &shift) in shifts.iter().enumerate().take(levels) {
            let index = if format == NptFormat::Pae3 && level == 0 {
                (L2 >> 30) & 3
            } else {
                (L2 >> shift) & ((1 << bits) - 1)
            };
            let address = table + index * width;
            let next = 0x1000 * (u64::try_from(level).expect("a level") + 2);
            let last = level + 1 == levels;
            let value = match (last, shift) {
                (false, _) if format == NptFormat::Pae3 && level == 0 => next | 1,
                (false, _) => next | OPEN,
                (true, 12) => TARGET | OPEN,
                (true, _) => TARGET | OPEN | LARGE,
            };
            memory.entries.borrow_mut().insert(address, value);
            addresses.push(address);
            table = next;
        }
        Self {
            memory,
            tables: NestedTables {
                format,
                root,
                nxe: true,
                physical_bits: 48,
                gib_pages: true,
                gmet: false,
                shadow_stack: false,
            },
            addresses,
        }
    }

    /// Changes the entry the walk reads `level`th.
    fn change(&self, level: usize, change: impl FnOnce(u64) -> u64) {
        let mut entries = self.memory.entries.borrow_mut();
        let entry = entries
            .get_mut(&self.addresses[level])
            .expect("a fixture entry");
        *entry = change(*entry);
    }

    /// What entry `level` says.
    fn entry(&self, level: usize) -> u64 {
        self.memory.entries.borrow()[&self.addresses[level]]
    }

    /// Walks for `access`, recording it where `update` says so, and answers
    /// what the walk read.
    fn walk(&self, access: Access, update: bool) -> (Walked, Vec<(u64, u64)>) {
        self.walk_as(user(access), update)
    }

    /// Walks for `access` as [`Fixture::walk`] does, at whichever privilege
    /// it says.
    fn walk_as(&self, access: NestedAccess, update: bool) -> (Walked, Vec<(u64, u64)>) {
        let recording = Recording::new(&self.memory);
        let walked = walk(&recording, self.tables, L2, access, update).expect("a walk");
        let links = recording
            .links()
            .map(|link| (link.page.as_u64() + u64::from(link.offset), link.value))
            .collect();
        (walked, links)
    }

    /// The leaf a read finds.
    fn leaf(&self) -> NestedLeaf {
        match self.walk(Access::Read, false).0 {
            Walked::Leaf(leaf) => leaf,
            other => panic!("expected a leaf, the walk came to {other:?}"),
        }
    }
}

/// Every format and the number of entries each of its leaf sizes is read
/// after, with the size.
fn every_shape() -> Vec<(NptFormat, usize, u64)> {
    std::vec![
        (NptFormat::Legacy2 { pse: false }, 2, 1 << 12),
        (NptFormat::Legacy2 { pse: true }, 1, 1 << 22),
        (NptFormat::Legacy2 { pse: true }, 2, 1 << 12),
        (NptFormat::Pae3, 2, 1 << 21),
        (NptFormat::Pae3, 3, 1 << 12),
        (NptFormat::Long4, 2, 1 << 30),
        (NptFormat::Long4, 3, 1 << 21),
        (NptFormat::Long4, 4, 1 << 12),
        (NptFormat::Long5, 3, 1 << 30),
        (NptFormat::Long5, 5, 1 << 12),
    ]
}

#[test]
fn every_format_and_leaf_size_translates_to_the_region_its_leaf_describes() {
    for (format, levels, size) in every_shape() {
        let fixture = Fixture::new(format, levels);
        let (walked, links) = fixture.walk(Access::Read, false);
        assert_eq!(
            walked,
            Walked::Leaf(NestedLeaf {
                base: PhysAddr::new(TARGET),
                size,
                access: npt::Access::all(),
                user: true,
                dirty: false,
                memory: 0,
                shadow_stack: false,
            }),
            "{format:?} after {levels}"
        );
        assert_eq!(
            links.iter().map(|&(at, _)| at).collect::<Vec<_>>(),
            fixture.addresses,
            "every entry read, in order"
        );
    }
}

#[test]
fn the_chain_names_each_table_and_the_pointers_place_in_its_page() {
    let fixture = Fixture::new(NptFormat::Pae3, 3);
    let recording = Recording::new(&fixture.memory);
    walk(&recording, fixture.tables, L2, user(Access::Read), false).expect("a walk");
    let links = recording.links().collect::<Vec<_>>();
    assert_eq!(links.len(), 3);
    assert_eq!(links[0].page, PhysAddr::new(0x1000));
    assert_eq!(
        links[0].offset, 0x40,
        "the pointers are at the root's place in its page, and the address is below a gigabyte"
    );
    assert_eq!(links[0].table, Some(PhysAddr::new(0x2000)));
    assert_eq!(links[1].table, Some(PhysAddr::new(0x3000)));
    assert_eq!(links[2].table, None, "the leaf names no table");
}

#[test]
fn a_walk_records_the_access_as_the_processor_does() {
    for (format, levels, _) in every_shape() {
        let fixture = Fixture::new(format, levels);
        fixture.walk(Access::Read, true);
        let pointers = usize::from(format == NptFormat::Pae3);
        for level in pointers..levels {
            assert_eq!(
                fixture.entry(level) & (ACCESSED | DIRTY),
                ACCESSED,
                "{format:?} after {levels}: a read records an access at every level"
            );
        }
        if pointers == 1 {
            assert_eq!(
                fixture.entry(0) & ACCESSED,
                0,
                "the four pointers record nothing"
            );
        }
        let (walked, links) = fixture.walk(Access::Write, true);
        assert!(matches!(
            walked,
            Walked::Leaf(NestedLeaf { dirty: true, .. })
        ));
        assert_eq!(
            fixture.entry(levels - 1) & DIRTY,
            DIRTY,
            "and a write on the leaf"
        );
        assert_eq!(
            links.last().map(|&(_, value)| value),
            Some(fixture.entry(levels - 1)),
            "the chain holds the leaf as the walk left it"
        );
        if levels > 1 + pointers {
            assert_eq!(fixture.entry(pointers) & DIRTY, 0, "and only on the leaf");
        }
    }
}

#[test]
fn an_introspecting_walk_records_nothing() {
    let fixture = Fixture::new(NptFormat::Long4, 4);
    fixture.walk(Access::Write, false);
    for level in 0..4 {
        assert_eq!(fixture.entry(level) & (ACCESSED | DIRTY), 0);
    }
}

#[test]
fn every_entry_must_permit_a_user_access() {
    for (format, levels, _) in every_shape() {
        for level in usize::from(format == NptFormat::Pae3)..levels {
            let fixture = Fixture::new(format, levels);
            fixture.change(level, |entry| entry & !USER);
            assert_eq!(
                fixture.walk(Access::Read, true).0,
                Walked::Refused {
                    present: true,
                    reserved: false,
                    supervisor_shadow_stack: false
                },
                "{format:?} after {levels}, level {level}"
            );
            assert_eq!(
                fixture.entry(levels - 1) & DIRTY,
                0,
                "nothing refused is recorded as written"
            );
        }
    }
}

#[test]
fn under_the_execute_trap_an_entry_marked_supervisor_permits_every_access() {
    for (format, levels, _) in every_shape() {
        for level in usize::from(format == NptFormat::Pae3)..levels {
            let mut fixture = Fixture::new(format, levels);
            fixture.tables.gmet = true;
            fixture.change(level, |entry| entry & !USER);
            for access in [Access::Read, Access::Write, Access::Execute] {
                for supervisor in [false, true] {
                    assert!(
                        matches!(
                            fixture
                                .walk_as(
                                    NestedAccess {
                                        access,
                                        supervisor,
                                        shadow_stack: false
                                    },
                                    true
                                )
                                .0,
                            Walked::Leaf(NestedLeaf { user: false, .. })
                        ),
                        "{format:?} after {levels}, level {level}: {access:?},                          supervisor {supervisor}"
                    );
                }
            }
        }
    }
}

#[test]
fn under_the_execute_trap_supervisor_code_executes_only_from_what_is_marked_supervisor() {
    for (format, levels, _) in every_shape() {
        let mut fixture = Fixture::new(format, levels);
        fixture.tables.gmet = true;
        let fetch = |supervisor| NestedAccess {
            access: Access::Execute,
            supervisor,
            shadow_stack: false,
        };
        assert_eq!(
            fixture.walk_as(fetch(true), true).0,
            Walked::Refused {
                present: true,
                reserved: false,
                supervisor_shadow_stack: false
            },
            "{format:?} after {levels}"
        );
        assert!(matches!(
            fixture.walk_as(fetch(false), true).0,
            Walked::Leaf(NestedLeaf { user: true, .. })
        ));
        for access in [Access::Read, Access::Write] {
            assert!(
                matches!(
                    fixture
                        .walk_as(
                            NestedAccess {
                                access,
                                supervisor: true,
                                shadow_stack: false
                            },
                            true
                        )
                        .0,
                    Walked::Leaf(_)
                ),
                "a supervisor's {access:?} is not the trap's"
            );
        }
        let leaf = levels - 1;
        fixture.change(leaf, |entry| entry & !0b10);
        assert_eq!(
            fixture
                .walk_as(
                    NestedAccess {
                        access: Access::Write,
                        supervisor: true,
                        shadow_stack: false
                    },
                    true
                )
                .0,
            Walked::Refused {
                present: true,
                reserved: false,
                supervisor_shadow_stack: false
            },
            "and a read-only entry still refuses a supervisor's write"
        );
    }
}

#[test]
fn without_the_execute_trap_the_privilege_changes_nothing() {
    let fixture = Fixture::new(NptFormat::Long4, 4);
    let fetch = NestedAccess {
        access: Access::Execute,
        supervisor: true,
        shadow_stack: false,
    };
    assert!(matches!(
        fixture.walk_as(fetch, true).0,
        Walked::Leaf(NestedLeaf { user: true, .. })
    ));
}

#[test]
fn a_write_needs_every_entry_writable_and_a_read_learns_it_is_not() {
    for (format, levels, _) in every_shape() {
        for level in usize::from(format == NptFormat::Pae3)..levels {
            let fixture = Fixture::new(format, levels);
            fixture.change(level, |entry| entry & !0b10);
            assert_eq!(
                fixture.walk(Access::Write, true).0,
                Walked::Refused {
                    present: true,
                    reserved: false,
                    supervisor_shadow_stack: false
                },
                "{format:?} after {levels}, level {level}"
            );
            assert!(!fixture.leaf().access.contains(npt::Access::WRITE));
        }
    }
}

#[test]
fn an_entry_not_present_refuses_without_saying_it_was() {
    for (format, levels, _) in every_shape() {
        for level in 0..levels {
            let fixture = Fixture::new(format, levels);
            fixture.change(level, |entry| entry & !1);
            assert_eq!(
                fixture.walk(Access::Execute, true).0,
                Walked::Refused {
                    present: false,
                    reserved: false,
                    supervisor_shadow_stack: false
                },
                "{format:?} after {levels}, level {level}"
            );
        }
    }
}

#[test]
fn execution_is_denied_where_the_guest_enabled_no_execute_and_reserved_where_not() {
    for format in [NptFormat::Pae3, NptFormat::Long4, NptFormat::Long5] {
        let levels = format.depth();
        for level in usize::from(format == NptFormat::Pae3)..levels {
            let mut fixture = Fixture::new(format, levels);
            fixture.change(level, |entry| entry | NO_EXECUTE);
            assert_eq!(
                fixture.walk(Access::Execute, true).0,
                Walked::Refused {
                    present: true,
                    reserved: false,
                    supervisor_shadow_stack: false
                }
            );
            assert!(!fixture.leaf().access.contains(npt::Access::EXECUTE));
            fixture.tables.nxe = false;
            assert_eq!(
                fixture.walk(Access::Read, true).0,
                Walked::Refused {
                    present: true,
                    reserved: true,
                    supervisor_shadow_stack: false
                },
                "{format:?} level {level}"
            );
        }
    }
}

#[test]
fn an_address_bit_beyond_the_guests_width_is_reserved() {
    let fixture = Fixture::new(NptFormat::Long4, 4);
    fixture.change(3, |entry| entry | 1 << 48);
    assert_eq!(
        fixture.walk(Access::Read, true).0,
        Walked::Refused {
            present: true,
            reserved: true,
            supervisor_shadow_stack: false
        }
    );
}

#[test]
fn gigabyte_leaves_are_reserved_where_the_guest_is_not_shown_them() {
    let mut fixture = Fixture::new(NptFormat::Long4, 2);
    fixture.tables.gib_pages = false;
    assert_eq!(
        fixture.walk(Access::Read, true).0,
        Walked::Refused {
            present: true,
            reserved: true,
            supervisor_shadow_stack: false
        }
    );
}

#[test]
fn the_memory_type_is_the_leafs_index_into_the_guests_attribute_table() {
    let fixture = Fixture::new(NptFormat::Long4, 4);
    // Write-through and the attribute bit of a page table's entry.
    fixture.change(3, |entry| entry | 1 << 3 | LARGE);
    assert_eq!(fixture.leaf().memory, 0b101);
    let fixture = Fixture::new(NptFormat::Long4, 3);
    // Cache-disable and the attribute bit of a larger leaf.
    fixture.change(2, |entry| entry | 1 << 4 | 1 << 12);
    assert_eq!(fixture.leaf().memory, 0b110);
}

#[test]
fn addresses_past_what_a_format_translates_are_beyond_it() {
    for (format, beyond) in [
        (NptFormat::Legacy2 { pse: true }, 1 << 32),
        (NptFormat::Pae3, 1 << 32),
        (NptFormat::Long4, 1 << 48),
        (NptFormat::Long5, 1 << 57),
    ] {
        let fixture = Fixture::new(format, format.depth());
        let recording = Recording::new(&fixture.memory);
        assert_eq!(
            walk(&recording, fixture.tables, beyond, user(Access::Read), true),
            Ok(Walked::Beyond)
        );
    }
}

#[test]
fn an_entry_the_guest_may_not_write_is_walked_through_unrecorded() {
    let mut fixture = Fixture::new(NptFormat::Long4, 4);
    fixture.memory.readonly.push(0x1000);
    let (walked, links) = fixture.walk(Access::Write, true);
    assert!(matches!(walked, Walked::Leaf(_)));
    assert_eq!(fixture.entry(0) & ACCESSED, 0);
    assert_eq!(
        links[0].1,
        fixture.entry(0),
        "and the chain holds what it says"
    );
    assert_eq!(fixture.entry(1) & ACCESSED, ACCESSED);
}

#[test]
fn a_walk_overtaken_by_the_guest_starts_over_from_what_the_guest_wrote() {
    let fixture = Fixture::new(NptFormat::Long4, 4);
    // The guest makes its leaf read-only between the walk reading it and
    // recording the access in it.
    let leaf = fixture.addresses[3];
    let read_only = fixture.entry(3) & !0b10;
    *fixture.memory.race.borrow_mut() = Some((leaf, read_only));
    let (walked, links) = fixture.walk(Access::Read, true);
    assert!(matches!(
        walked,
        Walked::Leaf(leaf) if !leaf.access.contains(npt::Access::WRITE)
    ));
    assert_eq!(links.len(), 4, "one walk's worth, not two");
    assert_eq!(links[3].1, read_only | ACCESSED);
}

/// What marks an entry writable.
const WRITABLE: u64 = 0b10;

/// A fixture of `format` whose leaf is marked for a supervisor shadow stack —
/// no-execute, supervisor and read-only, as the architecture recommends —
/// running with the check and, where `gmet` says so, the execute trap.
fn marked(format: NptFormat, levels: usize, gmet: bool) -> Fixture {
    let mut fixture = Fixture::new(format, levels);
    fixture.tables.shadow_stack = true;
    fixture.tables.gmet = gmet;
    fixture.change(levels - 1, |entry| {
        (entry & !(USER | WRITABLE)) | NO_EXECUTE
    });
    fixture
}

/// A supervisor shadow-stack access for `access`.
const fn shadow(access: Access) -> NestedAccess {
    NestedAccess {
        access,
        supervisor: false,
        shadow_stack: true,
    }
}

#[test]
fn a_leaf_is_marked_for_a_shadow_stack_by_no_execute_and_supervisor_under_writable_entries() {
    for (format, levels, _) in every_shape() {
        if matches!(format, NptFormat::Legacy2 { .. }) {
            continue;
        }
        let fixture = marked(format, levels, true);
        assert!(fixture.leaf().shadow_stack, "{format:?} after {levels}");
        let leaf = levels - 1;
        let first = usize::from(format == NptFormat::Pae3);
        for (name, change) in [
            (
                "executable",
                (|entry| entry & !NO_EXECUTE) as fn(u64) -> u64,
            ),
            ("user", |entry| entry | USER),
        ] {
            let fixture = marked(format, levels, true);
            fixture.change(leaf, change);
            // Executable and user pages are no shadow stacks, but are walked.
            assert!(
                !fixture.leaf().shadow_stack,
                "{format:?} after {levels}: {name}"
            );
        }
        for level in first..leaf {
            let fixture = marked(format, levels, true);
            fixture.change(level, |entry| entry & !WRITABLE);
            assert!(
                !fixture.leaf().shadow_stack,
                "{format:?} after {levels}: a read-only entry at {level}"
            );
        }
    }
}

#[test]
fn under_the_check_a_shadow_stack_access_reaches_only_a_marked_page() {
    for (format, levels, _) in every_shape() {
        if matches!(format, NptFormat::Legacy2 { .. }) {
            continue;
        }
        for gmet in [false, true] {
            let fixture = marked(format, levels, gmet);
            for access in [Access::Read, Access::Write] {
                assert!(
                    matches!(
                        fixture.walk_as(shadow(access), true).0,
                        Walked::Leaf(NestedLeaf {
                            shadow_stack: true,
                            ..
                        })
                    ),
                    "{format:?} after {levels}, execute trap {gmet}: {access:?}"
                );
            }
            assert_eq!(
                fixture.entry(levels - 1) & DIRTY,
                DIRTY,
                "a write through a read-only mark is recorded, as the processor does"
            );
            let unmarked = Fixture::new(format, levels);
            let mut unmarked = unmarked;
            unmarked.tables.shadow_stack = true;
            unmarked.tables.gmet = gmet;
            let leaf = unmarked.entry(levels - 1);
            assert_eq!(
                unmarked.walk_as(shadow(Access::Write), true).0,
                Walked::Refused {
                    present: true,
                    reserved: false,
                    supervisor_shadow_stack: false
                },
                "{format:?} after {levels}, execute trap {gmet}: a user page"
            );
            assert_eq!(
                unmarked.entry(levels - 1),
                leaf,
                "and nothing is recorded in the leaf it refused"
            );
        }
    }
}

#[test]
fn a_page_marked_for_a_shadow_stack_is_any_other_access_s_to_judge() {
    for (format, levels, _) in every_shape() {
        if matches!(format, NptFormat::Legacy2 { .. }) {
            continue;
        }
        // Without the execute trap every access is a user's, which refuses
        // the supervisor page, and the refusal says the page was marked.
        let fixture = marked(format, levels, false);
        assert_eq!(
            fixture.walk(Access::Read, true).0,
            Walked::Refused {
                present: true,
                reserved: false,
                supervisor_shadow_stack: true
            },
            "{format:?} after {levels}"
        );
        // Under it, a supervisor's read is permitted and its write is not,
        // the mark being read-only; and nothing executes.
        let fixture = marked(format, levels, true);
        let supervisor = |access| NestedAccess {
            access,
            supervisor: true,
            shadow_stack: false,
        };
        assert!(matches!(
            fixture.walk_as(supervisor(Access::Read), true).0,
            Walked::Leaf(_)
        ));
        for access in [Access::Write, Access::Execute] {
            assert_eq!(
                fixture.walk_as(supervisor(access), true).0,
                Walked::Refused {
                    present: true,
                    reserved: false,
                    supervisor_shadow_stack: true
                },
                "{format:?} after {levels}: {access:?}"
            );
        }
    }
}

#[test]
fn without_the_check_a_shadow_stack_access_is_an_ordinary_one() {
    let mut fixture = marked(NptFormat::Long4, 4, true);
    fixture.tables.shadow_stack = false;
    fixture.change(3, |entry| (entry | USER | WRITABLE) & !NO_EXECUTE);
    assert!(matches!(
        fixture.walk_as(shadow(Access::Write), true).0,
        Walked::Leaf(_)
    ));
    fixture.change(3, |entry| entry & !USER);
    fixture.tables.gmet = false;
    assert_eq!(
        fixture.walk(Access::Read, true).0,
        Walked::Refused {
            present: true,
            reserved: false,
            supervisor_shadow_stack: false
        },
        "and the refusal of a marked page does not say so"
    );
}
