//! The arithmetic on big numbers that the library supplies to the TPM, called
//! directly: the commands reach it only through keys, which hide most of its
//! cases.

use core::fmt::Write;
use std::string::String;

use super::vectors;
use crate::host::{each_generation, unhex};

/// A big number as the TPM holds one: the words it has room for, how many of
/// them are in use, and the words, least significant first.
#[repr(C)]
struct Big {
    allocated: u64,
    size: u64,
    words: [u64; 130],
}

impl Big {
    fn empty() -> Self {
        Self {
            allocated: 130,
            size: 0,
            words: [0; 130],
        }
    }

    /// The number written in hexadecimal.
    fn of(hex: &str) -> Self {
        let bytes = unhex(hex);
        let mut big = Self::empty();
        for (at, byte) in bytes.iter().rev().enumerate() {
            big.words[at / 8] |= u64::from(*byte) << (8 * (at % 8));
        }
        big.size = big
            .words
            .iter()
            .rposition(|word| *word != 0)
            .map_or(0, |at| at as u64 + 1);
        big
    }

    /// The number as hexadecimal, with no leading zeros.
    fn hex(&self) -> String {
        let mut text = String::new();
        let size = usize::try_from(self.size).expect("a small size");
        for word in self.words[..size].iter().rev() {
            write!(text, "{word:016x}").expect("a string is written");
        }
        let text = text.trim_start_matches('0');
        // A byte is two digits, and a number with none is zero.
        if text.len() % 2 == 1 {
            std::format!("0{text}")
        } else {
            text.into()
        }
    }
}

/// The number, as hexadecimal, that a vector holds.
fn canonical(hex: &str) -> String {
    Big::of(hex).hex()
}

unsafe extern "C" {
    fn BnModExp(
        result: *mut Big,
        number: *const Big,
        exponent: *const Big,
        modulus: *const Big,
    ) -> i32;
    fn BnModInverse(result: *mut Big, number: *const Big, modulus: *const Big) -> i32;
    fn BnGcd(gcd: *mut Big, one: *const Big, other: *const Big) -> i32;
    fn BnDiv(
        quotient: *mut Big,
        remainder: *mut Big,
        dividend: *const Big,
        divisor: *const Big,
    ) -> i32;
    fn BnMult(result: *mut Big, multiplicand: *const Big, multiplier: *const Big) -> i32;
    fn BnModMult(result: *mut Big, one: *const Big, other: *const Big, modulus: *const Big) -> i32;
}

#[test]
fn raises_to_a_power_under_a_modulus() {
    // The exponents are the public ones, which take the fast way, those that
    // are just inside and just outside of what is taken to be public, a large
    // secret one, and the two that are trivial.
    each_generation(|_tpm| {
        let modulus = Big::of(vectors::BN_MODULUS);
        let base = Big::of(vectors::BN_BASE);
        let cases = [
            (
                "a public exponent",
                vectors::BN_EXP_PUBLIC,
                vectors::BN_POW_PUBLIC,
            ),
            ("a word of ones", vectors::BN_EXP_WORD, vectors::BN_POW_WORD),
            (
                "a word and a bit",
                vectors::BN_EXP_WORD_AND_ONE,
                vectors::BN_POW_WORD_AND_ONE,
            ),
            (
                "a large exponent",
                vectors::BN_EXP_LARGE,
                vectors::BN_POW_LARGE,
            ),
            ("zero", vectors::BN_EXP_ZERO, vectors::BN_POW_ZERO),
            ("one", vectors::BN_EXP_ONE, vectors::BN_POW_ONE),
        ];
        for (name, exponent, power) in cases {
            let mut result = Big::empty();
            // SAFETY: every pointer is to a live `Big`, which has the layout of
            // a big number with room for 130 words.
            let done = unsafe {
                BnModExp(
                    &raw mut result,
                    &raw const base,
                    &Big::of(exponent),
                    &raw const modulus,
                )
            };
            assert_eq!(done, 1, "{name}");
            assert_eq!(result.hex(), canonical(power), "{name}");
        }
    });
}

#[test]
fn inverts_under_a_modulus() {
    each_generation(|_tpm| {
        for (number, modulus, inverse) in [
            (
                vectors::BN_PRIME_UNIT,
                vectors::BN_PRIME,
                vectors::BN_PRIME_INVERSE,
            ),
            (
                vectors::BN_UNIT,
                vectors::BN_MODULUS,
                vectors::BN_UNIT_INVERSE,
            ),
        ] {
            let mut result = Big::empty();
            // SAFETY: as above.
            let done =
                unsafe { BnModInverse(&raw mut result, &Big::of(number), &Big::of(modulus)) };
            assert_eq!(done, 1);
            assert_eq!(result.hex(), canonical(inverse));
        }
    });
}

#[test]
fn has_no_inverse_for_a_number_that_shares_a_factor_with_the_modulus() {
    each_generation(|_tpm| {
        let mut result = Big::empty();
        // SAFETY: as above.
        let done = unsafe { BnModInverse(&raw mut result, &Big::of("05"), &Big::of("0f")) };
        assert_eq!(done, 0);
    });
}

#[test]
fn finds_the_greatest_common_divisor() {
    each_generation(|_tpm| {
        let mut result = Big::empty();
        // SAFETY: as above.
        let done = unsafe {
            BnGcd(
                &raw mut result,
                &Big::of(vectors::BN_GCD_X),
                &Big::of(vectors::BN_GCD_Y),
            )
        };
        assert_eq!(done, 1);
        assert_eq!(result.hex(), canonical(vectors::BN_GCD));
    });
}

#[test]
fn multiplies_and_divides() {
    each_generation(|_tpm| {
        let x = Big::of(vectors::BN_FACTOR_X);
        let y = Big::of(vectors::BN_FACTOR_Y);
        let modulus = Big::of(vectors::BN_MODULUS);

        let mut product = Big::empty();
        // SAFETY: as above.
        let done = unsafe { BnMult(&raw mut product, &raw const x, &raw const y) };
        assert_eq!(done, 1);
        assert_eq!(product.hex(), canonical(vectors::BN_PRODUCT));

        let mut quotient = Big::empty();
        let mut remainder = Big::empty();
        // SAFETY: as above.
        let done = unsafe {
            BnDiv(
                &raw mut quotient,
                &raw mut remainder,
                &raw const product,
                &raw const modulus,
            )
        };
        assert_eq!(done, 1);
        assert_eq!(quotient.hex(), canonical(vectors::BN_QUOTIENT));
        assert_eq!(remainder.hex(), canonical(vectors::BN_REMAINDER));

        let mut reduced = Big::empty();
        // SAFETY: as above.
        let done = unsafe {
            BnModMult(
                &raw mut reduced,
                &raw const x,
                &raw const y,
                &raw const modulus,
            )
        };
        assert_eq!(done, 1);
        assert_eq!(reduced.hex(), canonical(vectors::BN_MODULAR_PRODUCT));
    });
}
