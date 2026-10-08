//! Checks that both processor generations of the cryptography primitives
//! build, link side by side, and compute what the standards say they do.
//!
//! This talks to the library directly, below anything the TPM does with it:
//! a failure here is the build of the library, not a use of it.

use core::ffi::c_int;
use std::{arch::is_x86_feature_detected, vec, vec::Vec};

/// What the library reports on success.
const NO_ERROR: c_int = 0;

/// NIST FIPS 180-4, SHA-256 of "abc".
const SHA256_ABC: [u8; 32] = [
    0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22, 0x23,
    0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00, 0x15, 0xad,
];

/// NIST SP 800-38A F.1.1, AES-128 in ECB mode, the key.
const AES_KEY: [u8; 16] = [
    0x2b, 0x7e, 0x15, 0x16, 0x28, 0xae, 0xd2, 0xa6, 0xab, 0xf7, 0x15, 0x88, 0x09, 0xcf, 0x4f, 0x3c,
];

/// NIST SP 800-38A F.1.1, the first block of plaintext.
const AES_PLAINTEXT: [u8; 16] = [
    0x6b, 0xc1, 0xbe, 0xe2, 0x2e, 0x40, 0x9f, 0x96, 0xe9, 0x3d, 0x7e, 0x11, 0x73, 0x93, 0x17, 0x2a,
];

/// NIST SP 800-38A F.1.1, the first block of ciphertext.
const AES_CIPHERTEXT: [u8; 16] = [
    0x3a, 0xd7, 0x7b, 0xb4, 0x0d, 0x7a, 0x36, 0x60, 0xa8, 0x9e, 0xca, 0xf3, 0x24, 0x66, 0xef, 0x97,
];

/// A buffer for one of the library's contexts.
///
/// The library aligns a context inside the memory it is given, within the
/// slack its size queries include, so the buffer only has to be that large.
fn context(size: c_int) -> Vec<u8> {
    vec![0; usize::try_from(size).expect("a context has a size")]
}

/// Declares the functions of one generation under that generation's prefix.
macro_rules! generation {
    ($module:ident, $prefix:literal) => {
        mod $module {
            use core::ffi::c_int;

            unsafe extern "C" {
                #[link_name = concat!($prefix, "ippsHashMethod_SHA256_TT")]
                pub fn hash_method_sha256() -> *const u8;
                #[link_name = concat!($prefix, "ippsHashGetSize_rmf")]
                pub fn hash_get_size(size: *mut c_int) -> c_int;
                #[link_name = concat!($prefix, "ippsHashInit_rmf")]
                pub fn hash_init(state: *mut u8, method: *const u8) -> c_int;
                #[link_name = concat!($prefix, "ippsHashUpdate_rmf")]
                pub fn hash_update(source: *const u8, length: c_int, state: *mut u8) -> c_int;
                #[link_name = concat!($prefix, "ippsHashFinal_rmf")]
                pub fn hash_final(digest: *mut u8, state: *mut u8) -> c_int;
                #[link_name = concat!($prefix, "ippsAESGetSize")]
                pub fn aes_get_size(size: *mut c_int) -> c_int;
                #[link_name = concat!($prefix, "ippsAESInit")]
                pub fn aes_init(
                    key: *const u8,
                    length: c_int,
                    state: *mut u8,
                    size: c_int,
                ) -> c_int;
                #[link_name = concat!($prefix, "ippsAESEncryptECB")]
                pub fn aes_encrypt_ecb(
                    source: *const u8,
                    destination: *mut u8,
                    length: c_int,
                    state: *const u8,
                ) -> c_int;
                #[link_name = concat!($prefix, "ippsAESDecryptECB")]
                pub fn aes_decrypt_ecb(
                    source: *const u8,
                    destination: *mut u8,
                    length: c_int,
                    state: *const u8,
                ) -> c_int;
            }
        }
    };
}

generation!(l9, "l9_");
generation!(k1, "k1_");

/// Hashes "abc" and encrypts and decrypts one block, with one generation.
macro_rules! check {
    ($generation:ident) => {{
        // SAFETY: each context is a buffer of the size the library asked for, and
        // the pointers handed over are live for the calls they are handed to.
        unsafe {
            let mut size = 0;
            assert_eq!($generation::hash_get_size(&raw mut size), NO_ERROR);
            let mut state = context(size);
            let method = $generation::hash_method_sha256();
            assert_eq!($generation::hash_init(state.as_mut_ptr(), method), NO_ERROR);
            assert_eq!(
                $generation::hash_update(b"abc".as_ptr(), 3, state.as_mut_ptr()),
                NO_ERROR
            );
            let mut digest = [0; 32];
            assert_eq!(
                $generation::hash_final(digest.as_mut_ptr(), state.as_mut_ptr()),
                NO_ERROR
            );
            assert_eq!(digest, SHA256_ABC);

            assert_eq!($generation::aes_get_size(&raw mut size), NO_ERROR);
            let mut key = context(size);
            assert_eq!(
                $generation::aes_init(AES_KEY.as_ptr(), 16, key.as_mut_ptr(), size),
                NO_ERROR
            );
            let mut block = [0; 16];
            assert_eq!(
                $generation::aes_encrypt_ecb(
                    AES_PLAINTEXT.as_ptr(),
                    block.as_mut_ptr(),
                    16,
                    key.as_ptr()
                ),
                NO_ERROR
            );
            assert_eq!(block, AES_CIPHERTEXT);
            let mut plaintext = [0; 16];
            assert_eq!(
                $generation::aes_decrypt_ecb(
                    block.as_ptr(),
                    plaintext.as_mut_ptr(),
                    16,
                    key.as_ptr()
                ),
                NO_ERROR
            );
            assert_eq!(plaintext, AES_PLAINTEXT);
        }
    }};
}

#[test]
fn avx2_generation_computes() {
    if !is_x86_feature_detected!("avx2") {
        return;
    }
    check!(l9);
}

#[test]
fn avx512_generation_computes() {
    if !(is_x86_feature_detected!("avx512f")
        && is_x86_feature_detected!("avx512cd")
        && is_x86_feature_detected!("avx512vl")
        && is_x86_feature_detected!("avx512bw")
        && is_x86_feature_detected!("avx512dq")
        && is_x86_feature_detected!("avx512ifma")
        && is_x86_feature_detected!("avx512vbmi")
        && is_x86_feature_detected!("avx512vbmi2")
        && is_x86_feature_detected!("gfni")
        && is_x86_feature_detected!("vaes")
        && is_x86_feature_detected!("vpclmulqdq")
        && is_x86_feature_detected!("sha"))
    {
        return;
    }
    check!(k1);
}
