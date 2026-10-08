//! The TPM comes up, says what it is, and tests itself.

use crate::host::{Command, NO_SESSIONS, Reader, algorithm, each_generation};

/// `TPM2_GetCapability`.
const GET_CAPABILITY: u32 = 0x17A;

/// `TPM2_SelfTest`.
const SELF_TEST: u32 = 0x143;

/// `TPM2_GetTestResult`.
const GET_TEST_RESULT: u32 = 0x17C;

/// The capability of the TPM's properties, and of its PCRs.
const CAP_TPM_PROPERTIES: u32 = 6;
const CAP_PCRS: u32 = 5;

/// The property that holds which family of TPM it is.
const PT_FAMILY_INDICATOR: u32 = 0x100;

#[test]
fn reports_that_it_is_a_tpm_2() {
    each_generation(|tpm| {
        let response = tpm.run(
            &Command::new(NO_SESSIONS, GET_CAPABILITY)
                .u32(CAP_TPM_PROPERTIES)
                .u32(PT_FAMILY_INDICATOR)
                .u32(1)
                .build(),
        );
        let mut body = Reader::new(response.success());
        body.u8();
        assert_eq!(body.u32(), CAP_TPM_PROPERTIES);
        assert_eq!(body.u32(), 1, "properties");
        assert_eq!(body.u32(), PT_FAMILY_INDICATOR);
        assert_eq!(body.take(4), b"2.0\0");
    });
}

#[test]
fn has_every_register_in_every_bank_the_profile_implements() {
    each_generation(|tpm| {
        let response = tpm.run(
            &Command::new(NO_SESSIONS, GET_CAPABILITY)
                .u32(CAP_PCRS)
                .u32(0)
                .u32(1)
                .build(),
        );
        let mut body = Reader::new(response.success());
        assert_eq!(body.u8(), 0, "more data");
        assert_eq!(body.u32(), CAP_PCRS);
        assert_eq!(body.u32(), 4, "banks");
        for bank in [
            algorithm::SHA1,
            algorithm::SHA256,
            algorithm::SHA384,
            algorithm::SHA512,
        ] {
            assert_eq!(body.u16(), bank);
            assert_eq!(body.u8(), 3, "bytes of selection");
            assert_eq!(body.take(3), [0xFF; 3], "registers of {bank:#x}");
        }
        assert!(body.rest().is_empty());
    });
}

#[test]
fn passes_its_full_self_test() {
    each_generation(|tpm| {
        tpm.run(&Command::new(NO_SESSIONS, SELF_TEST).u8(1).build())
            .success();
        let response = tpm.run(&Command::new(NO_SESSIONS, GET_TEST_RESULT).build());
        let mut body = Reader::new(response.success());
        body.sized();
        assert_eq!(body.u32(), 0, "test result");
        assert!(!tpm.failed());
    });
}
