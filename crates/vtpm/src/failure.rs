//! What the machine's guest is answered once the TPM's guest has failed.

/// The response every command gets once the TPM's guest has failed: one with
/// no sessions and no parameters whose code, `TPM_RC_FAILURE`, says the TPM is
/// in failure mode.
///
/// That is what a TPM that can no longer run commands answers, and a driver
/// waiting on one is better told so than left to time out.
pub const FAILURE_RESPONSE: [u8; HEADER] = response(TPM_ST_NO_SESSIONS, TPM_RC_FAILURE);

/// Bytes in a response's header: its tag, its size and its code.
const HEADER: usize = 10;

/// The tag of a response with no sessions.
const TPM_ST_NO_SESSIONS: u16 = 0x8001;

/// The code of a response from a TPM in failure mode.
const TPM_RC_FAILURE: u32 = 0x101;

/// A response that is a header alone, with `tag` and `code`, in the byte order
/// the TPM writes, most significant first.
const fn response(tag: u16, code: u32) -> [u8; HEADER] {
    let tag = tag.to_be_bytes();
    let size = SIZE.to_be_bytes();
    let code = code.to_be_bytes();
    [
        tag[0], tag[1], size[0], size[1], size[2], size[3], code[0], code[1], code[2], code[3],
    ]
}

/// The size field of a response that is a header alone.
const SIZE: u32 = 10;

const _: () = assert!(
    SIZE as usize == HEADER,
    "a response that is a header alone is as long as a header"
);

#[cfg(test)]
mod tests {
    //! The response's fields, as a driver reads them.

    use super::FAILURE_RESPONSE;

    #[test]
    fn the_response_is_a_whole_header_saying_failure() {
        let tag = u16::from_be_bytes([FAILURE_RESPONSE[0], FAILURE_RESPONSE[1]]);
        let size = u32::from_be_bytes(FAILURE_RESPONSE[2..6].try_into().expect("a size"));
        let code = u32::from_be_bytes(FAILURE_RESPONSE[6..10].try_into().expect("a code"));
        assert_eq!(tag, 0x8001, "TPM_ST_NO_SESSIONS");
        assert_eq!(
            usize::try_from(size).expect("a size"),
            FAILURE_RESPONSE.len()
        );
        assert_eq!(code, 0x101, "TPM_RC_FAILURE");
    }
}
