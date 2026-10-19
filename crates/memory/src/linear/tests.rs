//! Generated writes walk real guest page tables before consuming device data.

extern crate std;

use core::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use npt::RegionTag;
use svm::SaveArea;
use x86_64::{PhysAddr, registers::control::Cr0Flags};

use crate::{Addressing, GuestPhysical, Linear, MemoryError, Written, as_u64};

const DIRECTORY: u64 = 0x1000;
const TABLE: u64 = 0x2000;
const FIRST_ENTRY: u64 = TABLE + 4;
const SECOND_ENTRY: u64 = TABLE + 8;
const FIRST: u32 = 0x8000;
const SECOND: u32 = 0xa000;
const REPLACED: u32 = 0xc000;
const OPEN: u32 = 3;
const LINEAR: u64 = 0x1ffe;

#[test]
fn a_cross_page_operand_consumes_one_value_and_writes_scattered_backing() {
    let ram = Ram::new();
    let memory = ram.linear();
    let reads = Cell::new(0);
    assert_eq!(
        memory.write_generated(LINEAR, || {
            reads.set(reads.get() + 1);
            [0x12, 0x34, 0x56, 0x78]
        }),
        Ok(Written::Committed)
    );
    assert_eq!(reads.get(), 1);
    assert_eq!(ram.load::<2>(u64::from(FIRST) + 0xffe), [0x12, 0x34]);
    assert_eq!(ram.load::<2>(u64::from(SECOND)), [0x56, 0x78]);
}

#[test]
fn either_page_fault_precedes_consuming_the_input() {
    for (entry, value, error_code) in [
        (FIRST_ENTRY, 0, 2),
        (SECOND_ENTRY, 0, 2),
        (SECOND_ENTRY, SECOND | 1, 3),
    ] {
        let ram = Ram::new();
        ram.store(entry, &value.to_le_bytes());
        let result = ram.linear().write_generated::<4>(LINEAR, || {
            panic!("a faulting destination must not consume device data")
        });
        assert!(
            matches!(result, Err(MemoryError::PageFault { error_code: observed, .. }) if observed == error_code)
        );
        assert_eq!(ram.load::<2>(u64::from(FIRST) + 0xffe), [0; 2]);
    }
}

#[test]
fn a_backing_refusal_does_not_call_the_generator() {
    let ram = Ram::new();
    ram.refused.set(Some(u64::from(SECOND) + 1));
    assert_eq!(
        ram.linear().write_generated::<4>(LINEAR, || {
            panic!("a refused physical byte must not consume device data")
        }),
        Ok(Written::Discarded)
    );
    assert_eq!(ram.load::<2>(u64::from(FIRST) + 0xffe), [0; 2]);
}

#[test]
fn the_destination_is_not_rewalked_after_irreversible_input() {
    let ram = Ram::new();
    let result = ram.linear().write_generated(LINEAR, || {
        ram.store(SECOND_ENTRY, &(REPLACED | OPEN).to_le_bytes());
        [1, 2, 3, 4]
    });
    assert_eq!(result, Ok(Written::Committed));
    assert_eq!(ram.load::<2>(u64::from(SECOND)), [3, 4]);
    assert_eq!(ram.load::<2>(u64::from(REPLACED)), [0; 2]);
}

/// Byte-addressed RAM with a complete two-level legacy guest mapping.
#[test]
fn a_range_is_stored_across_the_pages_it_maps_and_located_page_by_page() {
    let ram = Ram::new();
    let memory = ram.linear();
    assert_eq!(
        memory.locate(LINEAR),
        Ok((PhysAddr::new(u64::from(FIRST) + 0xffe), 2))
    );
    assert_eq!(memory.store(LINEAR, &[1, 2, 3, 4]), Ok(Written::Committed));
    assert_eq!(ram.load::<2>(u64::from(FIRST) + 0xffe), [1, 2]);
    assert_eq!(ram.load::<2>(u64::from(SECOND)), [3, 4]);
}

#[test]
fn patching_ignores_what_the_pages_allow_and_storing_does_not() {
    let read_only = SECOND | 1;
    let stored = Ram::new();
    stored.store(SECOND_ENTRY, &read_only.to_le_bytes());
    assert!(matches!(
        stored.linear().store(LINEAR, &[1, 2, 3, 4]),
        Err(MemoryError::PageFault { .. })
    ));
    let patched = Ram::new();
    patched.store(SECOND_ENTRY, &read_only.to_le_bytes());
    assert_eq!(
        patched.linear().patch(LINEAR, &[1, 2, 3, 4]),
        Ok(Written::Committed)
    );
    assert_eq!(patched.load::<2>(u64::from(SECOND)), [3, 4]);
    // Not even a page the tables do not map.
    let unmapped = Ram::new();
    unmapped.store(SECOND_ENTRY, &0_u32.to_le_bytes());
    assert!(matches!(
        unmapped.linear().patch(LINEAR, &[1, 2, 3, 4]),
        Err(MemoryError::Untranslated { .. })
    ));
}

struct Ram {
    bytes: RefCell<BTreeMap<u64, u8>>,
    refused: Cell<Option<u64>>,
}

impl Ram {
    fn new() -> Self {
        let ram = Self {
            bytes: RefCell::new(BTreeMap::new()),
            refused: Cell::new(None),
        };
        ram.store(
            DIRECTORY,
            &(u32::try_from(TABLE).unwrap() | OPEN).to_le_bytes(),
        );
        ram.store(FIRST_ENTRY, &(FIRST | OPEN).to_le_bytes());
        ram.store(SECOND_ENTRY, &(SECOND | OPEN).to_le_bytes());
        ram
    }

    fn linear(&self) -> Linear<'_, &Self> {
        let mut save = SaveArea::zeroed();
        save.cr0 =
            (Cr0Flags::PROTECTED_MODE_ENABLE | Cr0Flags::PAGING | Cr0Flags::WRITE_PROTECT).bits();
        save.cr3 = DIRECTORY;
        Linear::new(self, Addressing::from_save(&save))
    }

    fn load<const N: usize>(&self, at: u64) -> [u8; N] {
        core::array::from_fn(|offset| {
            self.bytes
                .borrow()
                .get(&(at + as_u64(offset)))
                .copied()
                .unwrap_or(0)
        })
    }

    fn store(&self, at: u64, value: &[u8]) {
        let mut bytes = self.bytes.borrow_mut();
        for (offset, &value) in value.iter().enumerate() {
            bytes.insert(at + as_u64(offset), value);
        }
    }
}

impl GuestPhysical for &Ram {
    fn read(&self, gpa: PhysAddr, into: &mut [u8]) -> Result<(), MemoryError> {
        for (offset, byte) in into.iter_mut().enumerate() {
            *byte = self.load::<1>(gpa.as_u64() + as_u64(offset))[0];
        }
        Ok(())
    }

    fn write(&self, gpa: PhysAddr, from: &[u8]) -> Result<Written, MemoryError> {
        if !self.writable(gpa, from.len())? {
            return Ok(Written::Discarded);
        }
        self.store(gpa.as_u64(), from);
        Ok(Written::Committed)
    }

    fn write_generated<const N: usize>(
        &self,
        addresses: [PhysAddr; N],
        generate: impl FnOnce() -> [u8; N],
    ) -> Result<Written, MemoryError> {
        if addresses
            .iter()
            .any(|address| self.refused.get() == Some(address.as_u64()))
        {
            return Ok(Written::Discarded);
        }
        for (address, byte) in addresses.into_iter().zip(generate()) {
            self.store(address.as_u64(), &[byte]);
        }
        Ok(Written::Committed)
    }

    fn writable(&self, gpa: PhysAddr, bytes: usize) -> Result<bool, MemoryError> {
        Ok(!(0..bytes).any(|offset| self.refused.get() == Some(gpa.as_u64() + as_u64(offset))))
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
        self.store(gpa.as_u64(), &new.to_le_bytes());
        Ok(true)
    }

    fn replace64(&self, gpa: PhysAddr, old: u64, new: u64) -> Result<bool, MemoryError> {
        if self.entry64(gpa)? != old {
            return Ok(false);
        }
        self.store(gpa.as_u64(), &new.to_le_bytes());
        Ok(true)
    }
}
