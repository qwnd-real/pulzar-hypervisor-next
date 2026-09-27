//! Synthetic page hierarchies exercise access rights without host privileged
//! state.

extern crate std;

use core::cell::RefCell;
use std::{collections::BTreeMap, vec::Vec};

use svm::SaveArea;
use x86_64::registers::{
    control::{Cr0Flags, Cr4Flags, EferFlags},
    rflags::RFlags,
};

use super::*;

const WRITE: u64 = 1 << 1;
const USER: u64 = 1 << 2;
const NX: u64 = 1 << 63;
const LINEAR: u64 = 0x1234_5ABC;
const TARGET: u64 = 0x8000_0000;

#[test]
fn every_mode_and_leaf_size_produces_the_same_physical_offset() {
    for mode in [Mode::Legacy, Mode::Pae, Mode::Long, Mode::FiveLevel] {
        let sizes: &[u32] = match mode {
            Mode::Legacy => &[12, 22],
            Mode::Pae => &[12, 21],
            _ => &[12, 21, 30],
        };
        for &shift in sizes {
            let fixture = Fixture::new(mode, shift);
            let result = fixture.access(Access::Read).expect("valid mapping");
            let offset = fixture.linear & ((1 << shift) - 1);
            assert_eq!(result.gpa.as_u64(), TARGET | offset);
            assert_eq!(result.span, (1 << shift) - offset);
            assert_eq!(*fixture.tables.reads.borrow(), fixture.entries);
        }
    }
}

#[test]
fn user_permissions_accumulate_at_every_level() {
    for mode in [Mode::Legacy, Mode::Pae, Mode::Long, Mode::FiveLevel] {
        let count = Fixture::new(mode, 12).entries.len();
        for level in usize::from(mode == Mode::Pae)..count {
            let mut fixture = Fixture::new(mode, 12);
            fixture.save.cpl = 3;
            fixture.change(level, |entry| entry & !USER);
            fixture.assert_fault(Access::Read, 5);
            fixture.assert_fault(Access::Write, 7);
        }
    }
}

#[test]
fn readonly_pages_honor_user_privilege_and_supervisor_write_protect() {
    for mode in [Mode::Legacy, Mode::Pae, Mode::Long, Mode::FiveLevel] {
        let count = Fixture::new(mode, 12).entries.len();
        for level in usize::from(mode == Mode::Pae)..count {
            let mut fixture = Fixture::new(mode, 12);
            fixture.change(level, |entry| entry & !WRITE);
            assert!(fixture.access(Access::Write).is_ok());
            fixture.save.cr0 |= Cr0Flags::WRITE_PROTECT.bits();
            fixture.assert_fault(Access::Write, 3);
            fixture.save.cr0 &= !Cr0Flags::WRITE_PROTECT.bits();
            fixture.save.cpl = 3;
            fixture.assert_fault(Access::Write, 7);
            assert!(fixture.access(Access::Read).is_ok());
        }
    }
}

#[test]
fn missing_entries_preserve_access_bits_and_precede_reserved_bit_checks() {
    for mode in [Mode::Legacy, Mode::Pae, Mode::Long, Mode::FiveLevel] {
        let count = Fixture::new(mode, 12).entries.len();
        for level in 0..count {
            let mut fixture = Fixture::new(mode, 12);
            fixture.save.cpl = 3;
            let absent = if mode == Mode::Legacy {
                u64::from(u32::MAX)
            } else {
                u64::MAX
            };
            fixture.change(level, |_| absent & !PRESENT);
            fixture.assert_fault(Access::Read, 4);
            fixture.assert_fault(Access::Write, 6);
            fixture.assert_fault(Access::Execute, if mode == Mode::Legacy { 4 } else { 20 });
        }
    }
}

#[test]
fn execute_disable_accumulates_and_nxe_off_makes_nx_reserved() {
    for mode in [Mode::Pae, Mode::Long, Mode::FiveLevel] {
        let count = Fixture::new(mode, 12).entries.len();
        for level in usize::from(mode == Mode::Pae)..count {
            let mut fixture = Fixture::new(mode, 12);
            fixture.change(level, |entry| entry | NX);
            fixture.assert_fault(Access::Execute, 17);
            assert!(fixture.access(Access::Read).is_ok());
            fixture.save.efer &= !EferFlags::NO_EXECUTE_ENABLE.bits();
            fixture.assert_fault(Access::Read, 9);
            fixture.assert_fault(Access::Execute, 9);
        }
    }
}

#[test]
fn supervisor_access_and_execution_prevention_use_effective_page_privilege() {
    for mode in [Mode::Legacy, Mode::Pae, Mode::Long, Mode::FiveLevel] {
        let mut fixture = Fixture::new(mode, 12);
        fixture.save.cr4 |= Cr4Flags::SUPERVISOR_MODE_ACCESS_PREVENTION.bits()
            | Cr4Flags::SUPERVISOR_MODE_EXECUTION_PROTECTION.bits();
        fixture.assert_fault(Access::Read, 1);
        fixture.assert_fault(Access::Write, 3);
        fixture.assert_fault(Access::Execute, 17);
        fixture.save.rflags |= RFlags::ALIGNMENT_CHECK.bits();
        assert!(fixture.access(Access::Read).is_ok());
        fixture.save.cpl = 3;
        assert!(fixture.access(Access::Read).is_ok());
        assert!(fixture.access(Access::Execute).is_ok());
        fixture.save.cpl = 0;
        fixture.save.rflags = 0;
        let level = usize::from(mode == Mode::Pae);
        fixture.change(level, |entry| entry & !USER);
        assert!(fixture.access(Access::Read).is_ok());
        assert!(fixture.access(Access::Execute).is_ok());
    }
}

#[test]
fn smep_marks_instruction_fetch_faults_when_nxe_is_disabled() {
    for mode in [Mode::Legacy, Mode::Pae, Mode::Long, Mode::FiveLevel] {
        let mut fixture = Fixture::new(mode, 12);
        fixture.save.efer &= !EferFlags::NO_EXECUTE_ENABLE.bits();
        fixture.save.cr4 |= Cr4Flags::SUPERVISOR_MODE_EXECUTION_PROTECTION.bits();
        fixture.assert_fault(Access::Execute, 17);
        fixture.change(0, |entry| entry & !PRESENT);
        fixture.assert_fault(Access::Execute, 16);
        fixture.save.cpl = 3;
        fixture.assert_fault(Access::Execute, 20);
        fixture.save.cr4 &= !Cr4Flags::SUPERVISOR_MODE_EXECUTION_PROTECTION.bits();
        fixture.assert_fault(Access::Execute, 4);
    }
}

#[test]
fn physical_width_and_large_page_reserved_bits_fault() {
    for mode in [Mode::Pae, Mode::Long, Mode::FiveLevel] {
        let count = Fixture::new(mode, 12).entries.len();
        for level in 0..count {
            let mut fixture = Fixture::new(mode, 12);
            fixture.change(level, |entry| entry | (1 << 48));
            fixture.assert_fault(Access::Read, 9);
        }
        for shift in [21, 30] {
            if mode == Mode::Pae && shift == 30 {
                continue;
            }
            let mut fixture = Fixture::new(mode, shift);
            fixture.change(fixture.entries.len() - 1, |entry| entry | (1 << 13));
            fixture.assert_fault(Access::Write, 11);
        }
    }
}

#[test]
fn pae_root_format_excludes_nx_and_permission_bits() {
    for reserved in [WRITE, USER, 1 << 5, 1 << 6, LARGE, 1 << 8, 1 << 52, NX] {
        let mut fixture = Fixture::new(Mode::Pae, 12);
        fixture.change(0, |entry| entry | reserved);
        fixture.assert_fault(Access::Read, 9);
    }
    let fixture = Fixture::new(Mode::Pae, 12);
    assert!(fixture.access(Access::Write).is_ok(), "root has no R/W bit");
}

#[test]
fn upper_levels_and_unsupported_gigabyte_leaves_reject_reserved_shapes() {
    for mode in [Mode::Long, Mode::FiveLevel] {
        for bit in [LARGE, 1 << 8] {
            let mut fixture = Fixture::new(mode, 12);
            fixture.change(0, |entry| entry | bit);
            fixture.assert_fault(Access::Read, 9);
        }
        let fixture = Fixture::new(mode, 30);
        let mut addressing = fixture.addressing();
        addressing.gib_pages = false;
        assert_eq!(
            walk_tables(
                &fixture.tables,
                &addressing,
                fixture.linear,
                Some(Access::Read)
            ),
            Err(MemoryError::PageFault {
                linear: fixture.linear,
                error_code: 9
            })
        );
    }
}

#[test]
fn software_available_high_bits_are_reserved_only_in_legacy_pae() {
    for mode in [Mode::Pae, Mode::Long, Mode::FiveLevel] {
        let mut fixture = Fixture::new(mode, 12);
        fixture.change(fixture.entries.len() - 1, |entry| entry | (1 << 58));
        if mode == Mode::Pae {
            fixture.assert_fault(Access::Read, 9);
        } else {
            assert!(fixture.access(Access::Read).is_ok());
        }
    }
}

#[test]
fn legacy_large_pages_preserve_the_split_address_and_check_bit_21() {
    let mut fixture = Fixture::new(Mode::Legacy, 22);
    fixture.change(0, |entry| entry | (0xAB << 13));
    let result = fixture.access(Access::Read).expect("40-bit AMD PDE");
    assert_eq!(
        result.gpa.as_u64(),
        0xAB_8000_0000 | (LINEAR & ((1 << 22) - 1))
    );
    fixture.change(0, |entry| entry | (1 << 21));
    fixture.assert_fault(Access::Read, 9);
}

#[test]
fn legacy_ps_is_ignored_without_pse() {
    let mut fixture = Fixture::new(Mode::Legacy, 12);
    fixture.save.cr4 &= !Cr4Flags::PAGE_SIZE_EXTENSION.bits();
    fixture.change(0, |entry| entry | LARGE);
    assert_eq!(
        fixture
            .access(Access::Read)
            .expect("PS is ignored")
            .gpa
            .as_u64(),
        TARGET | (LINEAR & 0xFFF)
    );
}

#[test]
fn protection_keys_apply_to_user_data_and_supervisor_wp() {
    for mode in [Mode::Long, Mode::FiveLevel] {
        let mut fixture = Fixture::new(mode, 12);
        fixture.save.cr4 |= Cr4Flags::PROTECTION_KEY_USER.bits();
        fixture.change(fixture.entries.len() - 1, |entry| entry | (3 << 59));
        let mut addressing = fixture.addressing().with_protection_key_rights(1 << 6);
        assert_eq!(
            walk_tables(
                &fixture.tables,
                &addressing,
                fixture.linear,
                Some(Access::Read)
            ),
            Err(MemoryError::PageFault {
                linear: fixture.linear,
                error_code: 33
            })
        );
        assert!(
            walk_tables(
                &fixture.tables,
                &addressing,
                fixture.linear,
                Some(Access::Execute)
            )
            .is_ok()
        );
        addressing.pkru = Some(2 << 6);
        assert!(
            walk_tables(
                &fixture.tables,
                &addressing,
                fixture.linear,
                Some(Access::Write)
            )
            .is_ok()
        );
        fixture.save.cr0 |= Cr0Flags::WRITE_PROTECT.bits();
        let addressing = fixture.addressing().with_protection_key_rights(2 << 6);
        assert_eq!(
            walk_tables(
                &fixture.tables,
                &addressing,
                fixture.linear,
                Some(Access::Write)
            ),
            Err(MemoryError::PageFault {
                linear: fixture.linear,
                error_code: 35
            })
        );
        fixture.change(0, |entry| entry & !USER);
        assert!(
            walk_tables(
                &fixture.tables,
                &addressing,
                fixture.linear,
                Some(Access::Write)
            )
            .is_ok()
        );
    }
}

#[test]
fn missing_live_protection_keys_are_an_emulator_error_not_an_invented_exception() {
    let mut fixture = Fixture::new(Mode::Long, 12);
    fixture.save.cr4 |= Cr4Flags::PROTECTION_KEY_USER.bits();
    assert_eq!(
        fixture.access(Access::Read),
        Err(MemoryError::ProtectionKeyState)
    );
    assert!(walk_tables(&fixture.tables, &fixture.addressing(), fixture.linear, None).is_ok());
}

#[test]
fn canonical_boundaries_follow_the_active_number_of_levels() {
    for (mode, sign) in [(Mode::Long, 47), (Mode::FiveLevel, 56)] {
        let fixture = Fixture::new(mode, 12);
        let addressing = fixture.addressing();
        let positive_end = (1_u64 << sign) - 1;
        let negative_start = !positive_end;
        assert!(addressing.canonical(positive_end));
        assert!(addressing.canonical(negative_start));
        for linear in [positive_end + 1, negative_start - 1] {
            assert_eq!(
                walk_tables(&fixture.tables, &addressing, linear, Some(Access::Read)),
                Err(MemoryError::NonCanonical { linear })
            );
        }
        assert!(fixture.tables.reads.borrow().is_empty());
    }
}

#[test]
fn privilege_is_forced_in_real_and_virtual_8086_modes() {
    let mut save = SaveArea::zeroed();
    save.cpl = 3;
    assert_eq!(Addressing::from_save(&save).cpl(), 0);
    save.cr0 = Cr0Flags::PROTECTED_MODE_ENABLE.bits();
    save.cpl = 0;
    save.rflags = RFlags::VIRTUAL_8086_MODE.bits();
    assert_eq!(Addressing::from_save(&save).cpl(), 3);
}

#[test]
fn actual_accesses_set_accessed_at_each_level_and_dirty_only_at_the_leaf() {
    const ACCESSED: u64 = 1 << 5;
    const DIRTY: u64 = 1 << 6;
    for mode in [Mode::Legacy, Mode::Pae, Mode::Long, Mode::FiveLevel] {
        let shifts: &[u32] = match mode {
            Mode::Legacy => &[12, 22],
            Mode::Pae => &[12, 21],
            _ => &[12, 21, 30],
        };
        for &shift in shifts {
            for access in [Access::Read, Access::Write, Access::Execute] {
                let fixture = Fixture::new(mode, shift);
                let before = fixture.tables.entries.borrow().clone();
                fixture.perform(access).expect("guest access");
                let after = fixture.tables.entries.borrow();
                for (level, &address) in fixture.entries.iter().enumerate() {
                    let expected = if mode == Mode::Pae && level == 0 {
                        0
                    } else {
                        ACCESSED
                            | if level + 1 == fixture.entries.len() && access == Access::Write {
                                DIRTY
                            } else {
                                0
                            }
                    };
                    assert_eq!(after[&address], before[&address] | expected);
                }
            }
        }
    }
}

#[test]
fn preflight_and_introspection_never_set_dirty_or_accessed() {
    let fixture = Fixture::new(Mode::Long, 12);
    let before = fixture.tables.entries.borrow().clone();
    fixture.access(Access::Write).expect("preflight");
    super::walk_tables(
        &fixture.tables,
        &fixture.addressing(),
        fixture.linear,
        None,
        true,
    )
    .expect("introspection");
    assert_eq!(*fixture.tables.entries.borrow(), before);
}

#[test]
fn a_denied_or_missing_leaf_is_never_marked_dirty() {
    const ACCESSED: u64 = 1 << 5;
    const DIRTY: u64 = 1 << 6;
    for present in [false, true] {
        let mut fixture = Fixture::new(Mode::Long, 12);
        fixture.save.cpl = 3;
        let last = fixture.entries.len() - 1;
        fixture.change(last, |entry| {
            if present {
                entry & !WRITE
            } else {
                entry & !PRESENT
            }
        });
        let before = fixture.tables.entries.borrow()[&fixture.entries[last]];
        assert_eq!(
            fixture.perform(Access::Write),
            Err(MemoryError::PageFault {
                linear: fixture.linear,
                error_code: if present { 7 } else { 6 },
            })
        );
        let entries = fixture.tables.entries.borrow();
        assert_eq!(entries[&fixture.entries[last]], before);
        for &address in &fixture.entries[..last] {
            assert_eq!(entries[&address] & (ACCESSED | DIRTY), ACCESSED);
        }
    }
}

#[test]
fn changing_a_leaf_during_the_atomic_update_restarts_translation() {
    let fixture = Fixture::new(Mode::Long, 12);
    let leaf_address = *fixture.entries.last().expect("leaf");
    let replacement = (TARGET + 0x1000) | PRESENT | WRITE | USER;
    *fixture.tables.race.borrow_mut() = Some((leaf_address, replacement));
    let mapped = fixture
        .perform(Access::Write)
        .expect("retry follows the new mapping");
    assert_eq!(
        mapped.gpa.as_u64(),
        TARGET + 0x1000 + (fixture.linear & 0xFFF)
    );
    assert_eq!(
        fixture.tables.entries.borrow()[&leaf_address],
        replacement | (1 << 5) | (1 << 6)
    );
    assert_eq!(
        fixture
            .tables
            .reads
            .borrow()
            .iter()
            .filter(|&&address| address == leaf_address)
            .count(),
        2
    );
}

#[test]
fn revoking_a_mapping_during_an_update_preserves_the_new_entry_and_faults() {
    let fixture = Fixture::new(Mode::Legacy, 12);
    let leaf_address = *fixture.entries.last().expect("leaf");
    let replacement = TARGET | USER;
    *fixture.tables.race.borrow_mut() = Some((leaf_address, replacement));
    assert_eq!(
        fixture.perform(Access::Write),
        Err(MemoryError::PageFault {
            linear: fixture.linear,
            error_code: 2
        })
    );
    assert_eq!(fixture.tables.entries.borrow()[&leaf_address], replacement);
}

/// A complete single mapping with deterministic capabilities.
struct Fixture {
    save: SaveArea,
    tables: Memory,
    entries: Vec<u64>,
    linear: u64,
}

impl Fixture {
    fn new(mode: Mode, leaf_shift: u32) -> Self {
        let mut save = SaveArea::zeroed();
        save.cr0 = Cr0Flags::PROTECTED_MODE_ENABLE.bits() | Cr0Flags::PAGING.bits();
        save.cr3 = 0x1000;
        save.cr4 = Cr4Flags::PAGE_SIZE_EXTENSION.bits();
        if mode != Mode::Legacy {
            save.cr4 |= Cr4Flags::PHYSICAL_ADDRESS_EXTENSION.bits();
            save.efer |= EferFlags::NO_EXECUTE_ENABLE.bits();
        }
        if matches!(mode, Mode::Long | Mode::FiveLevel) {
            save.efer |= EferFlags::LONG_MODE_ACTIVE.bits();
        }
        if mode == Mode::FiveLevel {
            save.cr4 |= Cr4Flags::L5_PAGING.bits();
        }
        let linear = if mode == Mode::FiveLevel {
            LINEAR | (1 << 48)
        } else {
            LINEAR
        };
        let shifts: &[u32] = match mode {
            Mode::Legacy => &[22, 12],
            Mode::Pae => &[30, 21, 12],
            Mode::Long => &[39, 30, 21, 12],
            Mode::FiveLevel => &[48, 39, 30, 21, 12],
            Mode::Unpaged => &[],
        };
        let mut tables = Memory::default();
        let mut entries = Vec::new();
        let mut table = save.cr3;
        for &shift in shifts {
            let index = if mode == Mode::Legacy {
                index10(linear, shift)
            } else {
                index9(linear, shift)
            };
            let bytes = if mode == Mode::Legacy { 4 } else { 8 };
            let slot = table + index * bytes;
            let flags = if mode == Mode::Pae && shift == 30 {
                PRESENT
            } else {
                PRESENT | WRITE | USER
            };
            let entry = if shift == leaf_shift {
                TARGET | flags | if shift == PAGE_SHIFT { 0 } else { LARGE }
            } else {
                (table + 0x1000) | flags
            };
            tables.entries.get_mut().insert(slot, entry);
            entries.push(slot);
            if shift == leaf_shift {
                break;
            }
            table += 0x1000;
        }
        Self {
            save,
            tables,
            entries,
            linear,
        }
    }

    fn addressing(&self) -> Addressing {
        let mut addressing = Addressing::from_save(&self.save);
        addressing.physical_bits = 48;
        addressing.gib_pages = true;
        addressing
    }

    fn access(&self, access: Access) -> Result<Mapped, MemoryError> {
        walk_tables(&self.tables, &self.addressing(), self.linear, Some(access))
    }

    fn perform(&self, access: Access) -> Result<Mapped, MemoryError> {
        super::walk_tables(
            &self.tables,
            &self.addressing(),
            self.linear,
            Some(access),
            true,
        )
    }

    fn assert_fault(&self, access: Access, error_code: u32) {
        assert_eq!(
            self.access(access),
            Err(MemoryError::PageFault {
                linear: self.linear,
                error_code
            })
        );
    }

    fn change(&mut self, level: usize, change: impl FnOnce(u64) -> u64) {
        let entry = self
            .tables
            .entries
            .get_mut()
            .get_mut(&self.entries[level])
            .expect("fixture entry");
        *entry = change(*entry);
    }
}

/// The actual walker consumes these entries; no page-walk result is mocked.
#[derive(Default)]
struct Memory {
    entries: RefCell<BTreeMap<u64, u64>>,
    race: RefCell<Option<(u64, u64)>>,
    reads: RefCell<Vec<u64>>,
}

impl Tables for Memory {
    fn read32(&self, address: PhysAddr) -> Result<u32, MemoryError> {
        Ok(u32::try_from(self.read64(address)?).expect("32-bit fixture entry"))
    }

    fn read64(&self, address: PhysAddr) -> Result<u64, MemoryError> {
        self.reads.borrow_mut().push(address.as_u64());
        Ok(*self
            .entries
            .borrow()
            .get(&address.as_u64())
            .expect("walker selected a fixture entry"))
    }

    fn replace32(&self, address: PhysAddr, old: u32, new: u32) -> Result<bool, MemoryError> {
        self.replace64(address, u64::from(old), u64::from(new))
    }

    fn replace64(&self, address: PhysAddr, old: u64, new: u64) -> Result<bool, MemoryError> {
        let mut entries = self.entries.borrow_mut();
        if self
            .race
            .borrow()
            .as_ref()
            .is_some_and(|(at, _)| *at == address.as_u64())
        {
            let (at, value) = self.race.borrow_mut().take().expect("matching race");
            entries.insert(at, value);
        }
        let current = entries.get_mut(&address.as_u64()).expect("fixture entry");
        if *current != old {
            return Ok(false);
        }
        *current = new;
        Ok(true)
    }
}

/// Existing protection tests only preflight and must not mutate page tables.
fn walk_tables(
    tables: &impl Tables,
    addressing: &Addressing,
    linear: u64,
    access: Option<Access>,
) -> Result<Mapped, MemoryError> {
    super::walk_tables(tables, addressing, linear, access, false)
}
