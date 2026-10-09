//! What the TPM takes from the platform it runs on: time, entropy, and the
//! way out when it fails.

use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use super::support;
use crate::host::{Command, Generation, NO_SESSIONS, Reader, Sources, Tpm, algorithm};

/// `TPM2_ReadClock`.
const READ_CLOCK: u32 = 0x181;
/// `TPM2_GetTestResult`.
const GET_TEST_RESULT: u32 = 0x17C;
/// `TPM2_SelfTest`.
const SELF_TEST: u32 = 0x143;

/// `TPM_RC_FAILURE`, which is what a TPM that has failed answers with.
const FAILURE: u32 = 0x101;
/// `TPM_RC_CANCELED`, which is what a command that was stopped answers with.
const CANCELED: u32 = 0x909;

static TICKS: AtomicU64 = AtomicU64::new(0);

extern "C" fn ticks() -> u64 {
    TICKS.load(Ordering::SeqCst)
}

/// The time the TPM reports, in milliseconds since it was powered on.
fn time(tpm: &mut Tpm) -> u64 {
    let response = tpm.run(&Command::new(NO_SESSIONS, READ_CLOCK).build());
    let mut body = Reader::new(response.success());
    u64::from_be_bytes(body.take(8).try_into().expect("a time"))
}

#[test]
fn counts_time_in_the_ticks_it_is_given() {
    for generation in Generation::supported() {
        // A thousand ticks a second makes a tick of a millisecond.
        TICKS.store(1_000_000, Ordering::SeqCst);
        let mut tpm = Tpm::power_on_from(
            generation,
            &Sources {
                ticks: Some(ticks),
                ticks_per_second: 1000,
                entropy: None,
                cancel: core::ptr::null(),
            },
        );
        let start = time(&mut tpm);
        TICKS.fetch_add(5000, Ordering::SeqCst);
        let later = time(&mut tpm);
        assert_eq!(later - start, 5000, "{generation:?}");
        TICKS.fetch_add(60_000, Ordering::SeqCst);
        assert_eq!(time(&mut tpm) - later, 60_000, "{generation:?}");
    }
}

/// The state of the generator of the entropy the tests hand the TPM.
static SEED: AtomicU64 = AtomicU64::new(0);

/// Entropy that is a function of how much has been taken, so that a TPM given
/// it behaves the same every time.
extern "C" fn counted_entropy(buffer: *mut u8, amount: u32) -> i32 {
    for at in 0..amount as usize {
        let mut state = SEED.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::SeqCst);
        state = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        state = (state ^ (state >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        // SAFETY: the TPM gave `amount` bytes at `buffer` to fill.
        unsafe {
            buffer
                .add(at)
                .write((state ^ (state >> 31)).to_le_bytes()[0]);
        }
    }
    i32::try_from(amount).expect("a small amount")
}

#[test]
fn makes_the_same_keys_from_the_same_entropy_on_either_generation() {
    // The keys of the primary hierarchy come from the entropy the TPM was
    // manufactured from, so with entropy that is the same the keys are, and
    // since the generations compute the same thing they are the same in both.
    let mut keys = std::vec::Vec::new();
    for generation in Generation::supported() {
        SEED.store(7, Ordering::SeqCst);
        let mut tpm = Tpm::power_on_from(
            generation,
            &Sources {
                ticks: None,
                ticks_per_second: 1_000_000_000,
                entropy: Some(counted_entropy),
                cancel: core::ptr::null(),
            },
        );
        let mut publics = std::vec::Vec::new();
        for template in [
            support::ecc_template(support::curve::P256),
            support::rsa_template(2048),
        ] {
            let key = support::create_primary(&mut tpm, &template);
            publics.push(support::public_of(&mut tpm, key));
            support::flush(&mut tpm, key);
        }
        keys.push((generation, publics));
    }
    for (generation, publics) in &keys {
        assert_eq!(publics, &keys[0].1, "{generation:?}");
    }
}

/// An entropy source that has failed.
pub extern "C" fn no_entropy(_buffer: *mut u8, _amount: u32) -> i32 {
    -1
}

#[test]
fn fails_if_the_entropy_source_does() {
    for generation in Generation::supported() {
        let (mut tpm, status) = Tpm::try_power_on_from(
            generation,
            &Sources {
                ticks: None,
                ticks_per_second: 1_000_000_000,
                entropy: Some(no_entropy),
                cancel: core::ptr::null(),
            },
        );
        // A TPM that cannot get entropy cannot be manufactured.
        assert_eq!(status, 2, "{generation:?}");
        assert!(tpm.failed(), "{generation:?}");

        // In failure mode it answers, and what it answers is that it failed.
        assert_eq!(
            tpm.run(&Command::new(NO_SESSIONS, SELF_TEST).u8(1).build())
                .code(),
            FAILURE
        );
        let result = tpm.run(&Command::new(NO_SESSIONS, GET_TEST_RESULT).build());
        let mut body = Reader::new(result.success());
        body.sized();
        assert_ne!(body.u32(), 0, "{generation:?}");
    }
}

#[test]
fn runs_again_once_it_is_powered_on_again() {
    for generation in Generation::supported() {
        let (tpm, status) = Tpm::try_power_on_from(
            generation,
            &Sources {
                ticks: None,
                ticks_per_second: 1_000_000_000,
                entropy: Some(no_entropy),
                cancel: core::ptr::null(),
            },
        );
        assert_eq!(status, 2);
        drop(tpm);
        let mut tpm = Tpm::power_on(generation);
        assert!(!tpm.failed());
        assert_eq!(support::digest(&mut tpm, algorithm::SHA1, b"abc").len(), 20);
    }
}

/// The flag the tests stop commands with.
static CANCEL: AtomicU32 = AtomicU32::new(0);

#[test]
fn stops_a_command_while_its_flag_is_set() {
    for generation in Generation::supported() {
        let mut tpm = Tpm::power_on_from(
            generation,
            &Sources {
                ticks: None,
                ticks_per_second: 1_000_000_000,
                entropy: None,
                cancel: &raw const CANCEL,
            },
        );
        // Making an RSA key looks at the flag as it searches for each prime.
        let command = support::create_primary_command(&support::rsa_template(2048));
        CANCEL.store(1, Ordering::SeqCst);
        assert_eq!(tpm.run(&command).code(), CANCELED, "{generation:?}");
        CANCEL.store(0, Ordering::SeqCst);
        let key = tpm.run(&command).handle();
        support::flush(&mut tpm, key);
    }
}
