//! Reading and writing the bits of a report.
//!
//! A report packs its controls back to back with no regard for byte
//! boundaries: bit 0 is the least significant bit of byte 0, and a control
//! of `n` bits takes the next `n` (HID 1.11 §5.8, §8.4). This module is the
//! only place in the crate that shifts and masks; everything else names a
//! [`BitRange`] and lets it do the arithmetic.

use thiserror::Error;

/// The widest control read or written: HID 1.11 §8.4 forbids a control that
/// spans more than four bytes, so no value is wider than 32 bits.
const MAX_BITS: u8 = 32;

/// A run of bits in a report: where it starts, in bits from the start of the
/// report, and how many bits it holds, from 1 to 32.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitRange {
    offset: u32,
    size: u8,
}

impl BitRange {
    /// The `size` bits starting at bit `offset`; `None` unless `size` is 1
    /// to 32.
    #[must_use]
    pub const fn new(offset: u32, size: u8) -> Option<Self> {
        if size == 0 || size > MAX_BITS {
            None
        } else {
            Some(Self { offset, size })
        }
    }

    /// Where the run starts, in bits.
    #[must_use]
    pub const fn offset(self) -> u32 {
        self.offset
    }

    /// How many bits the run holds.
    #[must_use]
    pub const fn size(self) -> u8 {
        self.size
    }

    /// The run's bytes: the first it touches and how many.
    const fn bytes(self) -> (usize, usize) {
        let first = (self.offset / 8) as usize;
        let count = (self.offset % 8 + self.size as u32).div_ceil(8) as usize;
        (first, count)
    }

    /// The run's bits within its bytes read as one little-endian word.
    const fn mask(self) -> u64 {
        ((1_u64 << self.size) - 1) << (self.offset % 8)
    }
}

/// A run of bits lies beyond the end of the report.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
#[error("the bits lie beyond the end of the report")]
pub struct OutOfReport;

/// The value of the bits `range` names in `report`, zero-extended.
///
/// # Errors
///
/// [`OutOfReport`] if the report ends before the last of them.
pub fn extract(report: &[u8], range: BitRange) -> Result<u32, OutOfReport> {
    let word = read(report, range)?;
    let value = (word & range.mask()) >> (range.offset % 8);
    // The mask keeps `size` bits, at most 32.
    u32::try_from(value).map_err(|_| OutOfReport)
}

/// Writes the low bits of `value` into the bits `range` names in `report`,
/// leaving every other bit as it was.
///
/// # Errors
///
/// [`OutOfReport`] if the report ends before the last of them; the report
/// is then unchanged.
pub fn insert(report: &mut [u8], range: BitRange, value: u32) -> Result<(), OutOfReport> {
    let word = read(report, range)?;
    let mask = range.mask();
    let word = (word & !mask) | ((u64::from(value) << (range.offset % 8)) & mask);
    let (first, count) = range.bytes();
    report[first..first + count].copy_from_slice(&word.to_le_bytes()[..count]);
    Ok(())
}

/// A `size`-bit two's complement value, sign-extended (HID 1.11 §5.8): bit
/// `size - 1` is the sign. Bits above `size` are ignored.
#[must_use]
pub const fn sign_extend(value: u32, size: u8) -> i32 {
    let unused = MAX_BITS.saturating_sub(size) as u32;
    (value << unused).cast_signed() >> unused
}

/// The bytes `range` touches, as one little-endian word.
fn read(report: &[u8], range: BitRange) -> Result<u64, OutOfReport> {
    let (first, count) = range.bytes();
    let bytes = report.get(first..first + count).ok_or(OutOfReport)?;
    let mut word = [0; 8];
    word[..count].copy_from_slice(bytes);
    Ok(u64::from_le_bytes(word))
}

#[cfg(test)]
mod tests {
    extern crate std;

    use proptest::prelude::*;

    use super::{BitRange, OutOfReport, extract, insert, sign_extend};

    /// Bytes the oracle tests work on: every offset up to 64 with every
    /// size up to 32 fits.
    const BYTES: usize = 12;

    /// Bit `index` of `bytes`, counted from the least significant bit of
    /// byte 0.
    fn bit(bytes: &[u8], index: u32) -> bool {
        let byte = bytes[usize::try_from(index / 8).unwrap()];
        (byte / 2_u8.pow(index % 8)) % 2 == 1
    }

    /// `extract`, one bit at a time.
    fn oracle(bytes: &[u8], offset: u32, size: u8) -> u32 {
        (0..u32::from(size)).rev().fold(0, |value, index| {
            value * 2 + u32::from(bit(bytes, offset + index))
        })
    }

    #[test]
    fn sizes_outside_1_to_32_are_not_ranges() {
        assert_eq!(BitRange::new(0, 0), None);
        assert_eq!(BitRange::new(0, 33), None);
        assert!(BitRange::new(7, 32).is_some());
    }

    #[test]
    fn bits_are_numbered_from_the_least_significant_bit_of_byte_0() {
        // HID 1.11 Appendix E.10's report: buttons 1 and 3 pressed, X = -1,
        // Y = 2.
        let report = [0b0000_0101, 0xFF, 0x02];
        let range = |offset, size| BitRange::new(offset, size).unwrap();
        assert_eq!(extract(&report, range(0, 1)), Ok(1));
        assert_eq!(extract(&report, range(1, 1)), Ok(0));
        assert_eq!(extract(&report, range(2, 1)), Ok(1));
        assert_eq!(extract(&report, range(8, 8)), Ok(0xFF));
        assert_eq!(sign_extend(0xFF, 8), -1);
        assert_eq!(extract(&report, range(16, 8)), Ok(2));
    }

    #[test]
    fn a_range_past_the_end_is_refused() {
        let mut report = [0xAA, 0xBB];
        let range = BitRange::new(12, 5).unwrap();
        assert_eq!(extract(&report, range), Err(OutOfReport));
        assert_eq!(insert(&mut report, range, 0), Err(OutOfReport));
        assert_eq!(report, [0xAA, 0xBB]);
    }

    #[test]
    fn sign_extension_follows_the_width() {
        assert_eq!(sign_extend(0x7FF, 12), 2047);
        assert_eq!(sign_extend(0x801, 12), -2047);
        assert_eq!(sign_extend(0x1, 1), -1);
        assert_eq!(sign_extend(0x8000_0000, 32), i32::MIN);
        assert_eq!(sign_extend(0xFFFF_FF7F, 8), 127);
    }

    proptest! {
        #[test]
        fn extract_agrees_with_the_oracle(bytes in any::<[u8; BYTES]>()) {
            for offset in 0..64 {
                for size in 1..=32 {
                    let range = BitRange::new(offset, size).unwrap();
                    prop_assert_eq!(extract(&bytes, range), Ok(oracle(&bytes, offset, size)));
                }
            }
        }

        #[test]
        fn insert_writes_its_bits_and_no_others(
            bytes in any::<[u8; BYTES]>(),
            value in any::<u32>(),
        ) {
            for offset in 0..64 {
                for size in 1..=32 {
                    let range = BitRange::new(offset, size).unwrap();
                    let mut written = bytes;
                    insert(&mut written, range, value).unwrap();
                    let low = u64::from(value) % 2_u64.pow(u32::from(size));
                    prop_assert_eq!(u64::from(oracle(&written, offset, size)), low);
                    let end = 8 * u32::try_from(BYTES).unwrap();
                    for index in (0..offset).chain(offset + u32::from(size)..end) {
                        prop_assert_eq!(bit(&written, index), bit(&bytes, index));
                    }
                }
            }
        }
    }
}
