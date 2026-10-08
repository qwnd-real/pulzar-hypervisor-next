//! RSA, which is where the library's integer arithmetic is worked hardest.

use std::vec::Vec;

use super::{
    support::{self, attributes},
    vectors,
};
use crate::host::{Command, NO_SESSIONS, Reader, SESSIONS, Tpm, algorithm, each_generation, unhex};

/// `TPM2_RSA_Decrypt`.
const RSA_DECRYPT: u32 = 0x159;
/// `TPM2_RSA_Encrypt`.
const RSA_ENCRYPT: u32 = 0x174;

/// What an RSA key from OpenSSL is, and what OpenSSL made with it.
struct Key {
    bits: u16,
    modulus: &'static str,
    prime: &'static str,
    signature: &'static str,
    oaep: &'static str,
}

const KEYS: [Key; 2] = [
    Key {
        bits: 2048,
        modulus: vectors::RSA2048_MODULUS,
        prime: vectors::RSA2048_PRIME,
        signature: vectors::RSA2048_SIGNATURE,
        oaep: vectors::RSA2048_OAEP,
    },
    Key {
        bits: 3072,
        modulus: vectors::RSA3072_MODULUS,
        prime: vectors::RSA3072_PRIME,
        signature: vectors::RSA3072_SIGNATURE,
        oaep: vectors::RSA3072_OAEP,
    },
];

const USE: u32 = attributes::USER_WITH_AUTH | attributes::SIGN | attributes::DECRYPT;

/// Decrypts with OAEP over SHA-256 and returns the response code and, for a
/// success, the message.
fn decrypt(tpm: &mut Tpm, key: u32, ciphertext: &[u8]) -> (u32, Vec<u8>) {
    let response = tpm.run(
        &Command::new(SESSIONS, RSA_DECRYPT)
            .u32(key)
            .password_session()
            .sized(ciphertext)
            .u16(algorithm::OAEP)
            .u16(algorithm::SHA256)
            .sized(&[])
            .build(),
    );
    if response.code() != 0 {
        return (response.code(), Vec::new());
    }
    (0, Reader::new(response.parameters(0)).sized().to_vec())
}

fn encrypt(tpm: &mut Tpm, key: u32, message: &[u8]) -> Vec<u8> {
    let response = tpm.run(
        &Command::new(NO_SESSIONS, RSA_ENCRYPT)
            .u32(key)
            .sized(message)
            .u16(algorithm::OAEP)
            .u16(algorithm::SHA256)
            .sized(&[])
            .build(),
    );
    Reader::new(response.success()).sized().to_vec()
}

#[test]
fn verifies_a_signature_that_openssl_made() {
    each_generation(|tpm| {
        for key in KEYS {
            let public = support::rsa_public(USE, key.bits, &unhex(key.modulus));
            let object = support::load_external(tpm, None, &public);
            let digest = unhex(vectors::MESSAGE_SHA256);
            let signature = support::signature(
                algorithm::RSASSA,
                algorithm::SHA256,
                &[&unhex(key.signature)],
            );
            assert_eq!(
                support::verify(tpm, object, &digest, &signature),
                0,
                "{}",
                key.bits
            );

            let mut other = digest.clone();
            other[0] ^= 1;
            assert_ne!(
                support::verify(tpm, object, &other, &signature),
                0,
                "{}",
                key.bits
            );
            let mut other = unhex(key.signature);
            other[10] ^= 1;
            let signature = support::signature(algorithm::RSASSA, algorithm::SHA256, &[&other]);
            assert_ne!(
                support::verify(tpm, object, &digest, &signature),
                0,
                "{}",
                key.bits
            );
            support::flush(tpm, object);
        }
    });
}

#[test]
fn signs_as_openssl_does() {
    // PKCS#1 v1.5 signatures have one value for a key and a digest, so this is
    // the private-key arithmetic held to a known answer.
    each_generation(|tpm| {
        for key in KEYS {
            let public = support::rsa_public(USE, key.bits, &unhex(key.modulus));
            let secret = support::sensitive_area(algorithm::RSA, &unhex(key.prime));
            let object = support::load_external(tpm, Some(&secret), &public);
            let signature = support::sign(
                tpm,
                object,
                algorithm::RSASSA,
                algorithm::SHA256,
                &unhex(vectors::MESSAGE_SHA256),
            );
            assert_eq!(
                signature,
                support::signature(
                    algorithm::RSASSA,
                    algorithm::SHA256,
                    &[&unhex(key.signature)]
                ),
                "{}",
                key.bits
            );
            support::flush(tpm, object);
        }
    });
}

#[test]
fn decrypts_what_openssl_encrypted() {
    each_generation(|tpm| {
        for key in KEYS {
            let public = support::rsa_public(USE, key.bits, &unhex(key.modulus));
            let secret = support::sensitive_area(algorithm::RSA, &unhex(key.prime));
            let object = support::load_external(tpm, Some(&secret), &public);
            assert_eq!(
                decrypt(tpm, object, &unhex(key.oaep)),
                (0, b"secret".to_vec()),
                "{}",
                key.bits
            );

            let mut damaged = unhex(key.oaep);
            damaged[20] ^= 1;
            assert_ne!(decrypt(tpm, object, &damaged).0, 0, "{}", key.bits);
            support::flush(tpm, object);
        }
    });
}

#[test]
fn makes_a_key_of_its_own_that_signs_and_decrypts() {
    each_generation(|tpm| {
        for bits in [2048, 3072] {
            let object = support::create_primary(tpm, &support::rsa_template(bits));
            let digest = unhex(vectors::MESSAGE_SHA256);

            let signature =
                support::sign(tpm, object, algorithm::RSASSA, algorithm::SHA256, &digest);
            assert_eq!(
                support::verify(tpm, object, &digest, &signature),
                0,
                "{bits}"
            );
            let mut other = digest.clone();
            other[31] ^= 0x80;
            assert_ne!(
                support::verify(tpm, object, &other, &signature),
                0,
                "{bits}"
            );

            let ciphertext = encrypt(tpm, object, b"a message for the key");
            assert_eq!(ciphertext.len(), usize::from(bits) / 8);
            assert_eq!(
                decrypt(tpm, object, &ciphertext),
                (0, b"a message for the key".to_vec()),
                "{bits}"
            );
            support::flush(tpm, object);
        }
    });
}

#[test]
fn makes_the_same_primary_key_from_the_same_seed() {
    // A primary key is a function of the hierarchy's seed and the template, so
    // making it twice gives the key and not a new one.
    each_generation(|tpm| {
        let template = support::rsa_template(2048);
        let first = support::create_primary(tpm, &template);
        let first_public = support::public_of(tpm, first);
        support::flush(tpm, first);
        let second = support::create_primary(tpm, &template);
        assert_eq!(support::public_of(tpm, second), first_public);
        support::flush(tpm, second);
    });
}
