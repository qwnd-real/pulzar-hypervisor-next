//! AES in cipher feedback mode, which is the mode a TPM must have.

use super::{support, vectors};
use crate::host::{Command, Reader, SESSIONS, algorithm, each_generation, unhex};

/// `TPM2_EncryptDecrypt2`.
const ENCRYPT_DECRYPT_2: u32 = 0x193;

#[test]
fn encrypts_and_decrypts_in_cipher_feedback_mode() {
    each_generation(|tpm| {
        let plaintext = unhex(vectors::AES_PLAINTEXT);
        let iv = unhex(vectors::AES_IV);
        for (key, ciphertext) in [
            (vectors::AES128_KEY, vectors::AES128_CFB),
            (vectors::AES256_KEY, vectors::AES256_CFB),
        ] {
            let key = unhex(key);
            let ciphertext = unhex(ciphertext);
            let public = support::aes_public(tpm, &key);
            let object = support::load_external(
                tpm,
                Some(&support::sensitive_area(algorithm::SYM_CIPHER, &key)),
                &public,
            );
            for (decrypt, input, output) in
                [(0, &plaintext, &ciphertext), (1, &ciphertext, &plaintext)]
            {
                let response = tpm.run(
                    &Command::new(SESSIONS, ENCRYPT_DECRYPT_2)
                        .u32(object)
                        .password_session()
                        .sized(input)
                        .u8(decrypt)
                        .u16(algorithm::NULL)
                        .sized(&iv)
                        .build(),
                );
                let mut body = Reader::new(response.parameters(0));
                assert_eq!(
                    body.sized(),
                    output.as_slice(),
                    "a key of {} bytes, decrypting: {decrypt}",
                    key.len()
                );
                // The IV that comes back, for a next call to carry on with, is
                // the last block of ciphertext, whichever way the data went.
                let last = if decrypt == 0 { output } else { input };
                assert_eq!(body.sized(), &last[last.len() - 16..]);
            }
            support::flush(tpm, object);
        }
    });
}
