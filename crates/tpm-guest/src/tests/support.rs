//! The commands the tests are made of, and the keys they load.

use std::vec::Vec;

use crate::host::{Command, NO_SESSIONS, Reader, SESSIONS, Tpm, algorithm, handle};

/// The commands the tests run.
pub mod code {
    /// `TPM2_CreatePrimary`.
    pub const CREATE_PRIMARY: u32 = 0x131;
    /// `TPM2_FlushContext`.
    pub const FLUSH_CONTEXT: u32 = 0x165;
    /// `TPM2_LoadExternal`.
    pub const LOAD_EXTERNAL: u32 = 0x167;
    /// `TPM2_ReadPublic`.
    pub const READ_PUBLIC: u32 = 0x173;
    /// `TPM2_Sign`.
    pub const SIGN: u32 = 0x15D;
    /// `TPM2_VerifySignature`.
    pub const VERIFY_SIGNATURE: u32 = 0x177;
    /// `TPM2_Hash`.
    pub const HASH: u32 = 0x17D;
}

/// What a key may be used for, as the attributes of its public area say.
pub mod attributes {
    /// The key and its parent never leave this TPM, which makes a key of the
    /// TPM's own.
    pub const FIXED: u32 = 0x0000_0012;
    /// The key's secrets are made by the TPM.
    pub const SENSITIVE_DATA_ORIGIN: u32 = 0x0000_0020;
    /// The key is used with its password.
    pub const USER_WITH_AUTH: u32 = 0x0000_0040;
    /// The key decrypts.
    pub const DECRYPT: u32 = 0x0002_0000;
    /// The key signs.
    pub const SIGN: u32 = 0x0004_0000;
}

/// The curves.
pub mod curve {
    /// NIST P-256.
    pub const P256: u16 = 0x0003;
    /// NIST P-384.
    pub const P384: u16 = 0x0004;
}

/// The digest of `data` under `hash`, as the TPM computes it.
pub fn digest(tpm: &mut Tpm, hash: u16, data: &[u8]) -> Vec<u8> {
    let response = tpm.run(
        &Command::new(NO_SESSIONS, code::HASH)
            .sized(data)
            .u16(hash)
            .u32(handle::NULL)
            .build(),
    );
    Reader::new(response.success()).sized().to_vec()
}

/// The public area of a key that is only used to verify and encrypt: `kind`,
/// the `parameters` that follow its name algorithm and attributes, and its
/// `unique` part.
fn public_area(kind: u16, attributes: u32, parameters: &[u8], unique: &[u8]) -> Vec<u8> {
    let mut body = kind.to_be_bytes().to_vec();
    body.extend_from_slice(&algorithm::SHA256.to_be_bytes());
    body.extend_from_slice(&attributes.to_be_bytes());
    body.extend_from_slice(&sized(&[]));
    body.extend_from_slice(parameters);
    body.extend_from_slice(unique);
    sized(&body)
}

/// The `2B` of `bytes`.
fn sized(bytes: &[u8]) -> Vec<u8> {
    let mut out = u16::try_from(bytes.len())
        .expect("a 2B has a size")
        .to_be_bytes()
        .to_vec();
    out.extend_from_slice(bytes);
    out
}

/// The seed of the keys of a kind that is not asymmetric, which the TPM
/// demands to be as long as a digest of the name algorithm, since the public
/// part of such a key is a digest of the seed and the secret.
const SEED: [u8; 32] = [0x5A; 32];

/// The sensitive area of a key of `kind` whose secret is `secret`, with no
/// authorization value, as the `TPM2B_SENSITIVE` that is sized. A key that is
/// not asymmetric has the seed it needs.
pub fn sensitive_area(kind: u16, secret: &[u8]) -> Vec<u8> {
    let asymmetric = kind == algorithm::RSA || kind == algorithm::ECC;
    let mut body = kind.to_be_bytes().to_vec();
    body.extend_from_slice(&sized(&[]));
    body.extend_from_slice(&sized(if asymmetric { &[] } else { &SEED }));
    body.extend_from_slice(&sized(secret));
    sized(&body)
}

/// The unique part of the public area of a key that is not asymmetric.
fn symmetric_unique(tpm: &mut Tpm, secret: &[u8]) -> Vec<u8> {
    let mut seeded = SEED.to_vec();
    seeded.extend_from_slice(secret);
    sized(&digest(tpm, algorithm::SHA256, &seeded))
}

/// The public area of an RSA key.
pub fn rsa_public(attributes: u32, bits: u16, modulus: &[u8]) -> Vec<u8> {
    let mut parameters = algorithm::NULL.to_be_bytes().to_vec();
    parameters.extend_from_slice(&algorithm::NULL.to_be_bytes());
    parameters.extend_from_slice(&bits.to_be_bytes());
    parameters.extend_from_slice(&0_u32.to_be_bytes());
    public_area(algorithm::RSA, attributes, &parameters, &sized(modulus))
}

/// The public area of an elliptic curve key.
pub fn ecc_public(attributes: u32, curve: u16, x: &[u8], y: &[u8]) -> Vec<u8> {
    let mut parameters = algorithm::NULL.to_be_bytes().to_vec();
    parameters.extend_from_slice(&algorithm::NULL.to_be_bytes());
    parameters.extend_from_slice(&curve.to_be_bytes());
    parameters.extend_from_slice(&algorithm::NULL.to_be_bytes());
    let mut unique = sized(x);
    unique.extend_from_slice(&sized(y));
    public_area(algorithm::ECC, attributes, &parameters, &unique)
}

/// The public area of a key that computes MACs with `hash`. The key's `unique`
/// part is a digest of its seed and secret, which the TPM computes.
pub fn hmac_public(tpm: &mut Tpm, hash: u16, secret: &[u8]) -> Vec<u8> {
    let mut parameters = algorithm::HMAC.to_be_bytes().to_vec();
    parameters.extend_from_slice(&hash.to_be_bytes());
    let unique = symmetric_unique(tpm, secret);
    public_area(
        algorithm::KEYED_HASH,
        attributes::SIGN | attributes::USER_WITH_AUTH,
        &parameters,
        &unique,
    )
}

/// The public area of a key that encrypts with AES in cipher feedback mode.
pub fn aes_public(tpm: &mut Tpm, secret: &[u8]) -> Vec<u8> {
    let mut parameters = algorithm::AES.to_be_bytes().to_vec();
    parameters.extend_from_slice(&u16::try_from(secret.len() * 8).expect("bits").to_be_bytes());
    parameters.extend_from_slice(&algorithm::CFB.to_be_bytes());
    let unique = symmetric_unique(tpm, secret);
    public_area(
        algorithm::SYM_CIPHER,
        attributes::DECRYPT | attributes::SIGN | attributes::USER_WITH_AUTH,
        &parameters,
        &unique,
    )
}

/// Loads a key that was made outside the TPM, with its secret if it has one,
/// and returns its handle.
#[track_caller]
pub fn load_external(tpm: &mut Tpm, sensitive: Option<&[u8]>, public: &[u8]) -> u32 {
    let mut command = Command::new(NO_SESSIONS, code::LOAD_EXTERNAL);
    command
        .bytes(sensitive.unwrap_or(&[0, 0]))
        .bytes(public)
        .u32(handle::NULL);
    tpm.run(&command.build()).handle()
}

/// Makes a key under the owner hierarchy from `public`, a template that is
/// sized, and returns its handle.
#[track_caller]
pub fn create_primary(tpm: &mut Tpm, public: &[u8]) -> u32 {
    tpm.run(&create_primary_command(public)).handle()
}

/// The command that makes a key under the owner hierarchy from `public`, a
/// template that is sized.
pub fn create_primary_command(public: &[u8]) -> Vec<u8> {
    Command::new(SESSIONS, code::CREATE_PRIMARY)
        .u32(handle::OWNER)
        .password_session()
        .sized(&[0, 0, 0, 0])
        .bytes(public)
        .sized(&[])
        .u32(0)
        .build()
}

/// Signs `digest` with `key`, which is authorized with an empty password, in
/// the way `scheme` over `hash` says, and returns the signature as the TPM
/// encodes it.
#[track_caller]
pub fn sign(tpm: &mut Tpm, key: u32, scheme: u16, hash: u16, digest: &[u8]) -> Vec<u8> {
    let mut command = Command::new(SESSIONS, code::SIGN);
    command
        .u32(key)
        .password_session()
        .sized(digest)
        .u16(scheme)
        .u16(hash)
        .u16(0x8024)
        .u32(handle::NULL)
        .sized(&[]);
    tpm.run(&command.build()).parameters(0).to_vec()
}

/// What the TPM answers when asked whether `signature`, as it is encoded, is
/// `key`'s over `digest`: zero if it is.
pub fn verify(tpm: &mut Tpm, key: u32, digest: &[u8], signature: &[u8]) -> u32 {
    let mut command = Command::new(NO_SESSIONS, code::VERIFY_SIGNATURE);
    command.u32(key).sized(digest).bytes(signature);
    tpm.run(&command.build()).code()
}

/// A signature in the way the TPM encodes it: the algorithm, the hash, and
/// the numbers.
pub fn signature(scheme: u16, hash: u16, numbers: &[&[u8]]) -> Vec<u8> {
    let mut out = scheme.to_be_bytes().to_vec();
    out.extend_from_slice(&hash.to_be_bytes());
    for number in numbers {
        out.extend_from_slice(&sized(number));
    }
    out
}

/// The point that is the public key of an elliptic curve key the TPM holds.
#[track_caller]
pub fn public_point(tpm: &mut Tpm, key: u32) -> (Vec<u8>, Vec<u8>) {
    let response = tpm.run(
        &Command::new(NO_SESSIONS, code::READ_PUBLIC)
            .u32(key)
            .build(),
    );
    let mut body = Reader::new(response.success());
    let mut area = Reader::new(body.sized());
    assert_eq!(area.u16(), algorithm::ECC);
    area.take(2 + 4);
    area.sized();
    area.take(2 * 4);
    let x = area.sized().to_vec();
    let y = area.sized().to_vec();
    (x, y)
}

/// The public area of a key the TPM holds, as it answers `TPM2_ReadPublic`.
#[track_caller]
pub fn public_of(tpm: &mut Tpm, key: u32) -> Vec<u8> {
    let response = tpm.run(
        &Command::new(NO_SESSIONS, code::READ_PUBLIC)
            .u32(key)
            .build(),
    );
    response.success().to_vec()
}

/// A point as a `TPM2B_ECC_POINT`.
pub fn point(x: &[u8], y: &[u8]) -> Vec<u8> {
    let mut coordinates = sized(x);
    coordinates.extend_from_slice(&sized(y));
    sized(&coordinates)
}

/// Lets go of a handle.
#[track_caller]
pub fn flush(tpm: &mut Tpm, object: u32) {
    tpm.run(
        &Command::new(NO_SESSIONS, code::FLUSH_CONTEXT)
            .u32(object)
            .build(),
    )
    .success();
}

/// The template for a key of the TPM's own that signs and decrypts, in
/// RSA of `bits`.
pub fn rsa_template(bits: u16) -> Vec<u8> {
    rsa_public(
        attributes::FIXED
            | attributes::SENSITIVE_DATA_ORIGIN
            | attributes::USER_WITH_AUTH
            | attributes::SIGN
            | attributes::DECRYPT,
        bits,
        &[],
    )
}

/// The template for a key of the TPM's own that signs and decrypts, on `curve`.
pub fn ecc_template(curve: u16) -> Vec<u8> {
    ecc_public(
        attributes::FIXED
            | attributes::SENSITIVE_DATA_ORIGIN
            | attributes::USER_WITH_AUTH
            | attributes::SIGN
            | attributes::DECRYPT,
        curve,
        &[],
        &[],
    )
}
