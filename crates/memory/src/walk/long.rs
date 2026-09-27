//! Four or five levels of eight-byte entries.
//!
//! What a 64-bit guest translates through, and by far the common case. Nine
//! bits of the address index each level and twelve are an offset within a page.
//! The caller validates the sign extension above bit 47 or bit 56 before a
//! table is read. The extra level does not change the supported leaf sizes.
//!
//! An entry of either middle level may describe its whole region instead of the
//! table below it, which is what a two-megabyte and a one-gigabyte page are.
//! The top level may not: the architecture has no
//! five-hundred-and-twelve-gigabyte page, and the bit that would say so is
//! reserved there.

use crate::{
    MemoryError, Physical,
    walk::{LARGE, Mapped, PAGE_SHIFT, entry64, index9, leaf},
};

/// Where a linear address lands, walking from this root.
pub(super) fn walk(
    physical: Physical<'_>,
    cr3: u64,
    linear: u64,
    five_level: bool,
) -> Result<Mapped, MemoryError> {
    tables(cr3, linear, five_level, |table, index| {
        entry64(physical, table, index, linear)
    })
}

/// Walks the same hierarchy through a reader that can also model guest tables
/// in tests without requiring a live nested page table or host physical map.
fn tables(
    cr3: u64,
    linear: u64,
    five_level: bool,
    mut read: impl FnMut(u64, u64) -> Result<u64, MemoryError>,
) -> Result<Mapped, MemoryError> {
    let mut table = cr3 & super::ADDRESS;
    for shift in [48, 39, 30, 21].into_iter().skip(usize::from(!five_level)) {
        let entry = read(table, index9(linear, shift))?;
        if matches!(shift, 21 | 30) && entry & LARGE != 0 {
            return Ok(leaf(entry, linear, shift));
        }
        table = entry & super::ADDRESS;
    }
    let entry = read(table, index9(linear, PAGE_SHIFT))?;
    Ok(leaf(entry, linear, PAGE_SHIFT))
}

#[cfg(test)]
mod tests {
    //! Synthetic hierarchy checks for both linear-address widths and all
    //! leaves.

    use super::*;

    #[test]
    fn both_hierarchies_reach_each_architectural_leaf_size() {
        for five_level in [false, true] {
            for leaf_shift in [PAGE_SHIFT, 21, 30] {
                let linear = if five_level {
                    0x00A5_9273_4567_89AB
                } else {
                    0xFFFF_9273_4567_89AB
                };
                let first = if five_level { 48 } else { 39 };
                let mut shift = first;
                let mut expected_table = 0x1000;
                let mut reads = 0;
                let mapped = tables(0x1123, linear, five_level, |table, index| {
                    assert_eq!(table, expected_table);
                    assert_eq!(index, (linear >> shift) & 0x1FF);
                    reads += 1;
                    if shift == leaf_shift {
                        let large = if leaf_shift == PAGE_SHIFT { 0 } else { LARGE };
                        Ok(0x8000_0000 | large | super::super::PRESENT)
                    } else {
                        expected_table += 0x1000;
                        shift -= 9;
                        Ok(expected_table | super::super::PRESENT)
                    }
                })
                .expect("the synthetic hierarchy has every required level");
                let offset = linear & ((1 << leaf_shift) - 1);
                assert_eq!(mapped.gpa.as_u64(), 0x8000_0000 | offset);
                assert_eq!(mapped.span, (1 << leaf_shift) - offset);
                assert_eq!(reads, (first - leaf_shift) / 9 + 1);
            }
        }
    }

    #[test]
    fn a_missing_fifth_level_entry_preserves_the_linear_fault_address() {
        let linear = 0x0001_0000_0000_0000;
        assert_eq!(
            tables(0x1000, linear, true, |table, index| {
                assert_eq!((table, index), (0x1000, 1));
                Err(MemoryError::Untranslated { linear })
            }),
            Err(MemoryError::Untranslated { linear })
        );
    }
}
