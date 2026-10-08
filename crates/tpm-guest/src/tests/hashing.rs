//! Hashes, MACs and the key derivations built on them.

use super::{
    support::{self, code},
    vectors,
};
use crate::host::{Command, NO_SESSIONS, Reader, SESSIONS, algorithm, each_generation, unhex};

/// `TPM2_HMAC`.
const HMAC: u32 = 0x155;
/// `TPM2_HashSequenceStart`.
const HASH_SEQUENCE_START: u32 = 0x186;
/// `TPM2_SequenceUpdate`.
const SEQUENCE_UPDATE: u32 = 0x15C;
/// `TPM2_SequenceComplete`.
const SEQUENCE_COMPLETE: u32 = 0x13E;

/// A hash, with what it computes of the data the tests share.
struct Hash {
    algorithm: u16,
    abc: &'static str,
    long: &'static str,
    hmac: [(&'static str, &'static str, &'static str); 3],
}

fn hashes() -> [Hash; 4] {
    [
        Hash {
            algorithm: algorithm::SHA1,
            abc: vectors::ABC_SHA1,
            long: vectors::LONG_SHA1,
            hmac: [
                (
                    vectors::HMAC_RFC4231_1_KEY,
                    vectors::HMAC_RFC4231_1_DATA,
                    vectors::HMAC_RFC4231_1_SHA1,
                ),
                (
                    vectors::HMAC_RFC4231_2_KEY,
                    vectors::HMAC_RFC4231_2_DATA,
                    vectors::HMAC_RFC4231_2_SHA1,
                ),
                (
                    vectors::HMAC_BLOCK_KEY_KEY,
                    vectors::HMAC_BLOCK_KEY_DATA,
                    vectors::HMAC_BLOCK_KEY_SHA1,
                ),
            ],
        },
        Hash {
            algorithm: algorithm::SHA256,
            abc: vectors::ABC_SHA256,
            long: vectors::LONG_SHA256,
            hmac: [
                (
                    vectors::HMAC_RFC4231_1_KEY,
                    vectors::HMAC_RFC4231_1_DATA,
                    vectors::HMAC_RFC4231_1_SHA256,
                ),
                (
                    vectors::HMAC_RFC4231_2_KEY,
                    vectors::HMAC_RFC4231_2_DATA,
                    vectors::HMAC_RFC4231_2_SHA256,
                ),
                (
                    vectors::HMAC_BLOCK_KEY_KEY,
                    vectors::HMAC_BLOCK_KEY_DATA,
                    vectors::HMAC_BLOCK_KEY_SHA256,
                ),
            ],
        },
        Hash {
            algorithm: algorithm::SHA384,
            abc: vectors::ABC_SHA384,
            long: vectors::LONG_SHA384,
            hmac: [
                (
                    vectors::HMAC_RFC4231_1_KEY,
                    vectors::HMAC_RFC4231_1_DATA,
                    vectors::HMAC_RFC4231_1_SHA384,
                ),
                (
                    vectors::HMAC_RFC4231_2_KEY,
                    vectors::HMAC_RFC4231_2_DATA,
                    vectors::HMAC_RFC4231_2_SHA384,
                ),
                (
                    vectors::HMAC_BLOCK_KEY_KEY,
                    vectors::HMAC_BLOCK_KEY_DATA,
                    vectors::HMAC_BLOCK_KEY_SHA384,
                ),
            ],
        },
        Hash {
            algorithm: algorithm::SHA512,
            abc: vectors::ABC_SHA512,
            long: vectors::LONG_SHA512,
            hmac: [
                (
                    vectors::HMAC_RFC4231_1_KEY,
                    vectors::HMAC_RFC4231_1_DATA,
                    vectors::HMAC_RFC4231_1_SHA512,
                ),
                (
                    vectors::HMAC_RFC4231_2_KEY,
                    vectors::HMAC_RFC4231_2_DATA,
                    vectors::HMAC_RFC4231_2_SHA512,
                ),
                (
                    vectors::HMAC_BLOCK_KEY_KEY,
                    vectors::HMAC_BLOCK_KEY_DATA,
                    vectors::HMAC_BLOCK_KEY_SHA512,
                ),
            ],
        },
    ]
}

#[test]
fn hashes_what_it_is_given_in_one_command() {
    each_generation(|tpm| {
        for hash in hashes() {
            assert_eq!(
                support::digest(tpm, hash.algorithm, b"abc"),
                unhex(hash.abc),
                "abc under {:#x}",
                hash.algorithm
            );
            assert_eq!(
                support::digest(tpm, hash.algorithm, &unhex(vectors::LONG_DATA)),
                unhex(hash.long),
                "a thousand bytes under {:#x}",
                hash.algorithm
            );
        }
    });
}

#[test]
fn hashes_what_it_is_given_in_pieces() {
    // The state of a hash is kept in the TPM between commands, which makes the
    // library save it and restore it.
    each_generation(|tpm| {
        let data = unhex(vectors::LONG_DATA);
        for hash in hashes() {
            let sequence = tpm
                .run(
                    &Command::new(NO_SESSIONS, HASH_SEQUENCE_START)
                        .sized(&[])
                        .u16(hash.algorithm)
                        .build(),
                )
                .handle();
            for piece in data[..800].chunks(100) {
                tpm.run(
                    &Command::new(SESSIONS, SEQUENCE_UPDATE)
                        .u32(sequence)
                        .password_session()
                        .sized(piece)
                        .build(),
                )
                .success();
            }
            let response = tpm.run(
                &Command::new(SESSIONS, SEQUENCE_COMPLETE)
                    .u32(sequence)
                    .password_session()
                    .sized(&data[800..])
                    .u32(crate::host::handle::NULL)
                    .build(),
            );
            assert_eq!(
                Reader::new(response.parameters(0)).sized(),
                unhex(hash.long),
                "under {:#x}",
                hash.algorithm
            );
        }
    });
}

#[test]
fn computes_macs_as_standards_define_them() {
    each_generation(|tpm| {
        for hash in hashes() {
            for (key, data, mac) in hash.hmac {
                let key = unhex(key);
                let public = support::hmac_public(tpm, hash.algorithm, &key);
                let object = support::load_external(
                    tpm,
                    Some(&support::sensitive_area(algorithm::KEYED_HASH, &key)),
                    &public,
                );
                let response = tpm.run(
                    &Command::new(SESSIONS, HMAC)
                        .u32(object)
                        .password_session()
                        .sized(&unhex(data))
                        .u16(algorithm::NULL)
                        .build(),
                );
                assert_eq!(
                    Reader::new(response.parameters(0)).sized(),
                    unhex(mac),
                    "a key of {} bytes under {:#x}",
                    key.len(),
                    hash.algorithm
                );
                support::flush(tpm, object);
            }
        }
    });
}

/// A `TPM2B` big enough for what the tests give the key derivations.
#[repr(C)]
struct Tpm2b {
    size: u16,
    buffer: [u8; 64],
}

impl Tpm2b {
    fn of(bytes: &[u8]) -> Self {
        let mut tpm2b = Self {
            size: u16::try_from(bytes.len()).expect("a size"),
            buffer: [0; 64],
        };
        tpm2b.buffer[..bytes.len()].copy_from_slice(bytes);
        tpm2b
    }
}

unsafe extern "C" {
    fn CryptKDFa(
        hash: u16,
        key: *const Tpm2b,
        label: *const Tpm2b,
        context_u: *const Tpm2b,
        context_v: *const Tpm2b,
        size_in_bits: u32,
        key_stream: *mut u8,
        counter: *mut u32,
        blocks: u16,
    ) -> u16;
    fn CryptKDFe(
        hash: u16,
        z: *mut Tpm2b,
        label: *const Tpm2b,
        party_u: *mut Tpm2b,
        party_v: *mut Tpm2b,
        size_in_bits: u32,
        key_stream: *mut u8,
    ) -> u16;
}

#[test]
fn derives_keys_as_the_specification_defines() {
    each_generation(|_tpm| {
        let mut key = Tpm2b::of(&unhex(vectors::KDF_KEY));
        let label = Tpm2b::of(b"TESTLABEL");
        let mut u = Tpm2b::of(&unhex(vectors::KDF_U));
        let mut v = Tpm2b::of(&unhex(vectors::KDF_V));
        let derived = [
            (algorithm::SHA1, vectors::KDFA_SHA1, vectors::KDFE_SHA1),
            (
                algorithm::SHA256,
                vectors::KDFA_SHA256,
                vectors::KDFE_SHA256,
            ),
            (
                algorithm::SHA384,
                vectors::KDFA_SHA384,
                vectors::KDFE_SHA384,
            ),
            (
                algorithm::SHA512,
                vectors::KDFA_SHA512,
                vectors::KDFE_SHA512,
            ),
        ];
        for (hash, kdfa, kdfe) in derived {
            let mut stream = [0_u8; 80];
            let mut counter = 0;
            // SAFETY: the TPM is held, and every pointer is to a live `TPM2B`
            // or to a buffer of the 80 bytes that 640 bits are.
            let written = unsafe {
                CryptKDFa(
                    hash,
                    &raw const key,
                    &raw const label,
                    &raw const u,
                    &raw const v,
                    640,
                    stream.as_mut_ptr(),
                    &raw mut counter,
                    0,
                )
            };
            assert_eq!(written, 80);
            assert_eq!(stream.as_slice(), unhex(kdfa), "KDFa under {hash:#x}");

            let mut stream = [0_u8; 80];
            // SAFETY: as above.
            let written = unsafe {
                CryptKDFe(
                    hash,
                    &raw mut key,
                    &raw const label,
                    &raw mut u,
                    &raw mut v,
                    640,
                    stream.as_mut_ptr(),
                )
            };
            assert_eq!(written, 80);
            assert_eq!(stream.as_slice(), unhex(kdfe), "KDFe under {hash:#x}");
        }
    });
}

#[test]
fn does_not_hash_with_an_algorithm_it_does_not_implement() {
    each_generation(|tpm| {
        // SM3 is not in the profile.
        let response = tpm.run(
            &Command::new(NO_SESSIONS, code::HASH)
                .sized(b"abc")
                .u16(0x0012)
                .u32(crate::host::handle::NULL)
                .build(),
        );
        assert_ne!(response.code(), 0);
    });
}
