//! The platform configuration registers, and the way a register is set that
//! no command sets.

use std::vec::Vec;

use super::{support, vectors};
use crate::host::{Command, NO_SESSIONS, Reader, SESSIONS, Tpm, algorithm, each_generation, unhex};

/// `TPM2_PCR_Extend`.
const PCR_EXTEND: u32 = 0x182;
/// `TPM2_PCR_Read`.
const PCR_READ: u32 = 0x17E;

/// The registers' banks, with the digest of "abc" in each and how long it is.
const BANKS: [(u16, &str, usize); 4] = [
    (algorithm::SHA1, vectors::ABC_SHA1, 20),
    (algorithm::SHA256, vectors::ABC_SHA256, 32),
    (algorithm::SHA384, vectors::ABC_SHA384, 48),
    (algorithm::SHA512, vectors::ABC_SHA512, 64),
];

unsafe extern "C" {
    /// The reference's accessor of the bytes of a register.
    fn GetPcrPointer(algorithm: u16, pcr: u32) -> *mut u8;
}

/// What `pcr` holds in each of the banks, in the order of `BANKS`, and how many
/// times a register has been changed.
fn read(tpm: &mut Tpm, pcr: u32) -> (u32, Vec<Vec<u8>>) {
    let mut command = Command::new(NO_SESSIONS, PCR_READ);
    command.u32(u32::try_from(BANKS.len()).expect("a count"));
    for (bank, _, _) in BANKS {
        let mut select = [0_u8; 3];
        select[(pcr / 8) as usize] = 1 << (pcr % 8);
        command.u16(bank).u8(3).bytes(&select);
    }
    let response = tpm.run(&command.build());
    let mut body = Reader::new(response.success());
    let counter = body.u32();
    assert_eq!(body.u32(), 4, "banks selected");
    for _ in BANKS {
        body.u16();
        assert_eq!(body.u8(), 3);
        body.take(3);
    }
    assert_eq!(body.u32(), 4, "digests");
    let digests = BANKS.iter().map(|_| body.sized().to_vec()).collect();
    (counter, digests)
}

#[test]
fn starts_every_register_that_firmware_measures_into_at_zero() {
    each_generation(|tpm| {
        let (_, digests) = read(tpm, 5);
        for ((_, _, length), digest) in BANKS.iter().zip(digests) {
            assert_eq!(digest, std::vec![0; *length]);
        }
    });
}

#[test]
fn extends_a_register_in_every_bank_it_is_given() {
    each_generation(|tpm| {
        let (counter, _) = read(tpm, 5);
        let mut command = Command::new(SESSIONS, PCR_EXTEND);
        command.u32(5).password_session().u32(4);
        for (bank, digest, _) in BANKS {
            command.u16(bank).bytes(&unhex(digest));
        }
        tpm.run(&command.build()).success();

        let (extended, extended_digests) = read(tpm, 5);
        assert_eq!(
            extended,
            counter + 4,
            "the counter counts a change for each bank"
        );
        for ((bank, abc, length), digest) in BANKS.iter().zip(extended_digests.clone()) {
            let mut old_and_new = std::vec![0_u8; *length];
            old_and_new.extend_from_slice(&unhex(abc));
            assert_eq!(
                digest,
                support::digest(tpm, *bank, &old_and_new),
                "{bank:#x}"
            );
        }

        // Extending again chains from the value the register has.
        tpm.run(&command.build()).success();
        let (_, chained) = read(tpm, 5);
        for (((bank, abc, _), before), after) in BANKS.iter().zip(extended_digests).zip(chained) {
            let mut old_and_new = before;
            old_and_new.extend_from_slice(&unhex(abc));
            assert_eq!(
                after,
                support::digest(tpm, *bank, &old_and_new),
                "{bank:#x}"
            );
        }
    });
}

#[test]
fn shows_what_is_written_to_a_register_through_its_pointer() {
    // This is how the registers the physical TPM holds are made the virtual
    // TPM's own: the bytes are written where the TPM keeps them, with no
    // command.
    each_generation(|tpm| {
        for (bank, _, length) in BANKS {
            // SAFETY: the TPM is held, and the pointer is to the register in
            // the bank, which has `length` bytes.
            let register =
                unsafe { core::slice::from_raw_parts_mut(GetPcrPointer(bank, 7), length) };
            for (at, byte) in register.iter_mut().enumerate() {
                *byte = u8::try_from(at).expect("a small index") ^ 0xA5;
            }
        }
        let (_, digests) = read(tpm, 7);
        for ((_, _, length), digest) in BANKS.iter().zip(digests) {
            let expected: Vec<u8> = (0..*length)
                .map(|at| u8::try_from(at).expect("a small index") ^ 0xA5)
                .collect();
            assert_eq!(digest, expected);
        }
    });
}

#[test]
fn has_no_pointer_to_a_register_in_a_bank_that_does_not_exist() {
    each_generation(|_tpm| {
        // SAFETY: the TPM is held; the function only looks up the register.
        assert!(unsafe { GetPcrPointer(algorithm::NULL, 0) }.is_null());
        // SAFETY: as above.
        assert!(unsafe { GetPcrPointer(algorithm::SHA256, 24) }.is_null());
    });
}
