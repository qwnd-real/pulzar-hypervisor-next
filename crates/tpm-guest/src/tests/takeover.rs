//! Making the TPM what the machine's own was: its banks of registers, the
//! values firmware measured into them, and its hierarchies, locked as firmware
//! left them.

use core::sync::atomic::{AtomicBool, Ordering};
use std::{vec, vec::Vec};

use super::support;
use crate::host::{
    Command, Generation, NO_SESSIONS, Reader, SESSIONS, Sources, Tpm, algorithm, each_generation,
};

unsafe extern "C" {
    fn TpmPlatformAllocatePcrs(selection: *const u8, size: u32) -> u32;
    fn TpmPlatformImportPcrs(values: *const u8, size: u32) -> u32;
    fn TpmPlatformLockdown(enables: *const u8, size: u32) -> u32;
}

/// `TPM2_GetCapability`.
const GET_CAPABILITY: u32 = 0x17A;
/// `TPM2_PCR_Read`.
const PCR_READ: u32 = 0x17E;
/// `TPM2_HierarchyChangeAuth`.
const HIERARCHY_CHANGE_AUTH: u32 = 0x129;
/// `TPM2_SelfTest`.
const SELF_TEST: u32 = 0x143;

/// The capability of the TPM's PCRs, and of its properties.
const CAP_PCRS: u32 = 5;
const CAP_TPM_PROPERTIES: u32 = 6;
/// The property that says which hierarchies are enabled.
const PT_STARTUP_CLEAR: u32 = 0x201;

/// The bits of `TPMA_STARTUP_CLEAR`.
const PH_ENABLE: u32 = 1 << 0;
const SH_ENABLE: u32 = 1 << 1;
const EH_ENABLE: u32 = 1 << 2;
const PH_ENABLE_NV: u32 = 1 << 3;

/// The platform hierarchy.
const PLATFORM: u32 = 0x4000_000C;

/// Response codes.
const HASH: u32 = 0x083;
const VALUE: u32 = 0x084;
const SIZE: u32 = 0x095;
const PCR: u32 = 0x127;
const FAILURE: u32 = 0x101;
const INITIALIZE: u32 = 0x100;
/// The code of a hierarchy that is disabled, for the first handle.
const HIERARCHY_HANDLE_1: u32 = 0x185;

/// SM3, which this TPM does not implement.
const SM3_256: u16 = 0x0012;

/// A `TPML_PCR_SELECTION` of the banks given, with the registers given in each.
fn selection(banks: &[(u16, &[u8])]) -> Vec<u8> {
    let mut bytes = u32::try_from(banks.len())
        .expect("a count")
        .to_be_bytes()
        .to_vec();
    for (bank, select) in banks {
        bytes.extend_from_slice(&bank.to_be_bytes());
        bytes.push(u8::try_from(select.len()).expect("a size"));
        bytes.extend_from_slice(select);
    }
    bytes
}

/// The parameters of a response to `TPM2_PCR_Read` of the registers selected,
/// with the values given.
fn read_response(banks: &[(u16, &[u8])], values: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = 7_u32.to_be_bytes().to_vec();
    bytes.extend_from_slice(&selection(banks));
    bytes.extend_from_slice(&u32::try_from(values.len()).expect("a count").to_be_bytes());
    for value in values {
        bytes.extend_from_slice(&u16::try_from(value.len()).expect("a size").to_be_bytes());
        bytes.extend_from_slice(value);
    }
    bytes
}

fn allocate(selection: &[u8]) -> u32 {
    // SAFETY: the TPM is held by the caller, and the bytes are live for the call.
    unsafe {
        TpmPlatformAllocatePcrs(
            selection.as_ptr(),
            u32::try_from(selection.len()).expect("a size"),
        )
    }
}

fn import(values: &[u8]) -> u32 {
    // SAFETY: as above.
    unsafe {
        TpmPlatformImportPcrs(
            values.as_ptr(),
            u32::try_from(values.len()).expect("a size"),
        )
    }
}

fn lockdown(enables: u32) -> u32 {
    let bytes = enables.to_be_bytes();
    // SAFETY: as above.
    unsafe { TpmPlatformLockdown(bytes.as_ptr(), 4) }
}

/// The banks the TPM has allocated, with the registers selected in each.
fn allocated(tpm: &mut Tpm) -> Vec<(u16, Vec<u8>)> {
    let response = tpm.run(
        &Command::new(NO_SESSIONS, GET_CAPABILITY)
            .u32(CAP_PCRS)
            .u32(0)
            .u32(1)
            .build(),
    );
    let mut body = Reader::new(response.success());
    body.u8();
    assert_eq!(body.u32(), CAP_PCRS);
    (0..body.u32())
        .map(|_| {
            let bank = body.u16();
            let size = usize::from(body.u8());
            (bank, body.take(size).to_vec())
        })
        .collect()
}

/// The value of register `pcr` in `bank`.
fn value(tpm: &mut Tpm, bank: u16, pcr: u32) -> Vec<u8> {
    let mut select = [0_u8; 3];
    select[(pcr / 8) as usize] = 1 << (pcr % 8);
    let response = tpm.run(
        &Command::new(NO_SESSIONS, PCR_READ)
            .u32(1)
            .u16(bank)
            .u8(3)
            .bytes(&select)
            .build(),
    );
    let mut body = Reader::new(response.success());
    body.u32();
    body.take(4 + 2 + 1 + 3);
    assert_eq!(body.u32(), 1, "digests");
    body.sized().to_vec()
}

/// The hierarchies the TPM has enabled, as `TPMA_STARTUP_CLEAR`.
fn enables(tpm: &mut Tpm) -> u32 {
    let response = tpm.run(
        &Command::new(NO_SESSIONS, GET_CAPABILITY)
            .u32(CAP_TPM_PROPERTIES)
            .u32(PT_STARTUP_CLEAR)
            .u32(1)
            .build(),
    );
    let mut body = Reader::new(response.success());
    body.u8();
    body.take(4 + 4);
    assert_eq!(body.u32(), PT_STARTUP_CLEAR);
    body.u32()
}

/// What the TPM answers an attempt to change the platform's authorization with
/// an empty one.
fn change_platform_auth(tpm: &mut Tpm) -> u32 {
    tpm.run(
        &Command::new(SESSIONS, HIERARCHY_CHANGE_AUTH)
            .u32(PLATFORM)
            .password_session()
            .sized(&[])
            .build(),
    )
    .code()
}

#[test]
fn allocates_exactly_the_banks_it_is_given() {
    each_generation(|tpm| {
        let all = [0xFF_u8; 3];
        let result = allocate(&selection(&[
            (algorithm::SHA256, &all),
            (algorithm::SHA1, &[0, 0, 0]),
            (algorithm::SHA384, &[0xFF, 0xFF, 0xFF, 0]),
            (SM3_256, &[0, 0, 0]),
        ]));
        assert_eq!(result, 0);
        assert_eq!(
            allocated(tpm),
            [
                (algorithm::SHA1, vec![0; 3]),
                (algorithm::SHA256, vec![0xFF; 3]),
                (algorithm::SHA384, vec![0xFF; 3]),
                (algorithm::SHA512, vec![0; 3]),
            ]
        );
        assert_eq!(value(tpm, algorithm::SHA384, 23), vec![0; 48]);
    });
}

#[test]
fn refuses_registers_it_does_not_have() {
    each_generation(|tpm| {
        let before = allocated(tpm);
        assert_eq!(allocate(&selection(&[(SM3_256, &[1, 0, 0])])), HASH);
        assert_eq!(
            allocate(&selection(&[(algorithm::SHA256, &[0, 0, 0, 1])])),
            VALUE
        );
        assert_eq!(allocate(&[0, 0, 0, 1, 0]), SIZE);
        assert_eq!(allocated(tpm), before);
    });
}

#[test]
fn takes_the_values_of_registers_as_they_were_read() {
    each_generation(|tpm| {
        assert_eq!(
            allocate(&selection(&[
                (algorithm::SHA1, &[0xFF; 3]),
                (algorithm::SHA256, &[0xFF; 3]),
                (algorithm::SHA384, &[0; 3]),
                (algorithm::SHA512, &[0; 3]),
            ])),
            0
        );
        // As one response to a read has them: no more than eight values, in the
        // order of the banks and then of the registers.
        let values: Vec<Vec<u8>> = (0..8_u8)
            .map(|at| vec![at + 1; if at < 3 { 20 } else { 32 }])
            .collect();
        let read = read_response(
            &[
                (algorithm::SHA1, &[0b0010_0001, 0, 0b1000_0000]),
                (algorithm::SHA256, &[0, 0b0000_0011, 0b0000_0111]),
            ],
            &values,
        );
        assert_eq!(import(&read), 0);
        for (at, (bank, pcr)) in [
            (algorithm::SHA1, 0),
            (algorithm::SHA1, 5),
            (algorithm::SHA1, 23),
            (algorithm::SHA256, 8),
            (algorithm::SHA256, 9),
            (algorithm::SHA256, 16),
            (algorithm::SHA256, 17),
            (algorithm::SHA256, 18),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(value(tpm, bank, pcr), values[at], "{bank:#x} {pcr}");
        }
        assert_eq!(value(tpm, algorithm::SHA256, 0), vec![0; 32]);
    });
}

#[test]
fn takes_no_value_unless_it_can_take_all() {
    each_generation(|tpm| {
        assert_eq!(
            allocate(&selection(&[
                (algorithm::SHA256, &[0xFF; 3]),
                (algorithm::SHA1, &[0; 3]),
            ])),
            0
        );
        let first = vec![0xAB; 32];
        // A bank that is not allocated.
        let read = read_response(
            &[
                (algorithm::SHA256, &[1, 0, 0]),
                (algorithm::SHA1, &[1, 0, 0]),
            ],
            &[first.clone(), vec![0xCD; 20]],
        );
        assert_eq!(import(&read), PCR);
        // A value of the wrong size.
        let read = read_response(
            &[(algorithm::SHA256, &[3, 0, 0])],
            &[first.clone(), vec![0xCD; 20]],
        );
        assert_eq!(import(&read), SIZE);
        // More values than registers, and fewer.
        let read = read_response(
            &[(algorithm::SHA256, &[1, 0, 0])],
            &[first.clone(), first.clone()],
        );
        assert_eq!(import(&read), SIZE);
        let read = read_response(&[(algorithm::SHA256, &[3, 0, 0])], &[first]);
        assert_eq!(import(&read), SIZE);
        assert_eq!(value(tpm, algorithm::SHA256, 0), vec![0; 32]);
    });
}

#[test]
fn locks_the_platform_hierarchy_and_keeps_the_others_enabled() {
    each_generation(|tpm| {
        let all = PH_ENABLE | SH_ENABLE | EH_ENABLE | PH_ENABLE_NV;
        assert_eq!(lockdown(all), 0);
        assert_ne!(
            change_platform_auth(tpm),
            0,
            "the platform's authorization is known"
        );
        assert_eq!(enables(tpm) & all, all);
        let key = support::create_primary(tpm, &support::ecc_template(support::curve::P256));
        support::flush(tpm, key);
    });
}

#[test]
fn disables_the_hierarchies_that_were_disabled() {
    each_generation(|tpm| {
        assert_eq!(lockdown(EH_ENABLE), 0);
        assert_eq!(enables(tpm) & 0xF, EH_ENABLE);
        let template = support::ecc_template(support::curve::P256);
        assert_eq!(
            tpm.run(&support::create_primary_command(&template)).code(),
            HIERARCHY_HANDLE_1,
            "the owner's hierarchy is disabled"
        );
        assert_eq!(change_platform_auth(tpm), HIERARCHY_HANDLE_1);
        assert_eq!(
            lockdown(0),
            HIERARCHY_HANDLE_1,
            "the platform's hierarchy is gone"
        );
    });
}

/// Whether the entropy the tests hand the TPM has run out.
static EXHAUSTED: AtomicBool = AtomicBool::new(false);

/// Entropy that is no secret, until it runs out.
extern "C" fn exhaustible_entropy(buffer: *mut u8, amount: u32) -> i32 {
    if EXHAUSTED.load(Ordering::SeqCst) {
        return -1;
    }
    for at in 0..amount as usize {
        // SAFETY: the TPM gave `amount` bytes at `buffer` to fill.
        unsafe {
            buffer
                .add(at)
                .write(u8::try_from(at % 251).expect("a byte") ^ 0x3C);
        }
    }
    i32::try_from(amount).expect("a small amount")
}

#[test]
fn reports_a_restart_that_fails() {
    for generation in Generation::supported() {
        EXHAUSTED.store(false, Ordering::SeqCst);
        let mut tpm = Tpm::power_on_from(
            generation,
            &Sources {
                ticks: None,
                ticks_per_second: 1_000_000_000,
                entropy: Some(exhaustible_entropy),
                cancel: core::ptr::null(),
            },
        );
        // Starting the TPM again seeds its generator of random numbers anew.
        EXHAUSTED.store(true, Ordering::SeqCst);
        assert_eq!(
            allocate(&selection(&[(algorithm::SHA256, &[0xFF; 3])])),
            FAILURE,
            "{generation:?}"
        );
        // A TPM that cannot seed it does not start.
        assert_eq!(
            tpm.run(&Command::new(NO_SESSIONS, SELF_TEST).u8(1).build())
                .code(),
            INITIALIZE,
            "{generation:?}"
        );
    }
}
