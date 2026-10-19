//! Replacing the strings and byte fields that identify a device with ones
//! that identify it just as uniquely and nothing else about it.
#![no_std]

/// The key every replacement is chosen by.
///
/// Two machines given the same seed present the same relationship between
/// their devices' real and changed identities; two machines given different
/// seeds present no relationship at all. What the seed should be is the
/// machine owner's decision, recorded where machine-wide decisions live.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seed([u8; 16]);

impl Seed {
    /// A seed from its sixteen bytes.
    #[must_use]
    pub const fn new(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// The word the decision stream starts from: the seed's bytes folded
    /// through the mixer, so every seed byte touches the start.
    fn start(self) -> u64 {
        let mut start = 0_u64;
        let mut byte = 0;
        while byte < self.0.len() {
            start = mix(start ^ u64::from(self.0[byte]));
            byte += 1;
        }
        start
    }
}

/// Replaces an ASCII field with the same field in another identity.
///
/// Every character is replaced within its class as the crate documentation
/// describes: digits by digits, hexadecimal letters by hexadecimal letters of
/// the same case, other letters by other letters of the same case, zero and
/// every non-alphanumeric character by themselves.
#[must_use]
pub fn text<const N: usize>(original: &[u8; N], seed: &Seed) -> [u8; N] {
    let mut stream = Stream::new(seed, original);
    let mut replaced = *original;
    for byte in &mut replaced {
        *byte = substitute(*byte, stream.next());
    }
    replaced
}

/// Replaces a fragment of a UTF-16LE serial, starting at byte `offset`.
///
/// Each low byte is keyed independently by its position and original value,
/// so a short read and a full read agree, including a read ending halfway
/// through a code unit. High bytes stay intact, preserving surrogate pairs.
/// ASCII character classes and punctuation follow [`text`], but the digit
/// zero changes too so an all-zero serial is replaced. Zero code units stay
/// zero; low bytes outside ASCII change within their high-bit-set range.
pub fn serial_fragment(fragment: &mut [u8], offset: usize, seed: &Seed) {
    for (position, byte) in (offset..).zip(fragment) {
        if !position.is_multiple_of(2) {
            continue;
        }
        let mut stream = Stream::new(seed, &position.to_le_bytes());
        stream.0 = mix(stream.0 ^ u64::from(*byte));
        let choice = stream.next();
        let replacement = substitute(*byte, choice);
        *byte = if *byte == b'0' {
            b'1' + within(choice, 9)
        } else if *byte >= 0x80 {
            *byte ^ (low_byte(choice) % 127 + 1)
        } else if replacement == *byte && byte.is_ascii_alphanumeric() && *byte != b'0' {
            substitute(*byte, choice.wrapping_add(1))
        } else {
            replacement
        };
    }
}

/// Replaces a binary field with the same field in another identity.
///
/// Each byte is mixed with its own decision from the stream, so the
/// replacement is as long as the original and unrelated to it byte for byte.
/// A field of all zeroes — the encoding of "no identifier here" — is
/// returned untouched.
#[must_use]
pub fn bytes<const N: usize>(original: &[u8; N], seed: &Seed) -> [u8; N] {
    if original.iter().all(|&byte| byte == 0) {
        return *original;
    }
    let mut stream = Stream::new(seed, original);
    let mut replaced = *original;
    for byte in &mut replaced {
        *byte ^= low_byte(stream.next());
    }
    replaced
}

/// Replaces an RFC 4122 UUID with the same UUID in another identity.
///
/// Sixteen keyed bytes are drawn for `original`, then shaped into a
/// version-4, variant-1 UUID by setting those two nibbles over them. The
/// identity is keyed by the original rather than drawn fresh each run — the
/// same choice [`text`] and [`bytes`] make — so the same firmware renders one
/// UUID on every boot and two machines with different seeds render unrelated
/// ones. Nibbles wholly above the keyed bytes decide the shape, so the answer
/// is never the nil or all-ones value: a field firmware deliberately blanked
/// renders as an ordinary UUID, not as "absent".
///
/// The bytes returned are in the canonical RFC order — version at octet 6,
/// variant at octet 8. Transport that reverses the first fields, such as the
/// GUID byte order a firmware identity table carries, reorders first and then
/// stamps over those bytes, which leaves the nibbles where the order puts
/// them; replacing the table's field starts from this value just the same.
#[must_use]
pub fn uuid(original: &[u8; 16], seed: &Seed) -> [u8; 16] {
    let mut stream = Stream::new(seed, original);
    let mut replaced = [0; 16];
    for byte in &mut replaced {
        *byte = low_byte(stream.next());
    }
    replaced[6] = replaced[6] & 0x0f | 0x40;
    replaced[8] = replaced[8] & 0x3f | 0x80;
    replaced
}

/// The decisions one replacement is driven by.
struct Stream(u64);

impl Stream {
    /// A stream keyed by the seed and varied by the whole input, so that two
    /// fields differing anywhere are replaced by unrelated values.
    fn new(seed: &Seed, input: &[u8]) -> Self {
        let mut state = seed.start();
        for &byte in input {
            state = mix(state ^ u64::from(byte));
        }
        Self(state)
    }

    /// The next decision.
    fn next(&mut self) -> u64 {
        self.0 = mix(self.0);
        self.0
    }
}

/// Replaces `original` with another member of its character class, chosen by
/// `choice`.
const fn substitute(original: u8, choice: u64) -> u8 {
    match original {
        b'0' => b'0',
        b'1'..=b'9' => b'1' + within(choice, 9),
        b'A'..=b'F' => b'A' + within(choice, 6),
        b'a'..=b'f' => b'a' + within(choice, 6),
        b'G'..=b'Z' => b'G' + within(choice, 20),
        b'g'..=b'z' => b'g' + within(choice, 20),
        other => other,
    }
}

/// `choice` reduced below `size`, as a byte.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a remainder below `size` is below 20, so it always fits a byte"
)]
const fn within(choice: u64, size: u64) -> u8 {
    (choice % size) as u8
}

/// The low eight bits of `value`, as a byte. The mask keeps the cast exact:
/// nothing outside the byte's eight bits survives to be truncated.
const fn low_byte(value: u64) -> u8 {
    (value & 0xff) as u8
}

/// The splitmix64 finalizer: one round of shifts and multiplies that spreads
/// a word over the whole word. Chosen because it is short, constant, and
/// free of tables, not because it is cryptographic.
const fn mix(value: u64) -> u64 {
    let mut mixed = value;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^ (mixed >> 31)
}

#[cfg(test)]
mod tests {
    use super::{Seed, bytes, serial_fragment, text, uuid};

    /// A seed nothing in the tests shares with another.
    const SEED: Seed = Seed::new([
        0x0e, 0x55, 0x99, 0x2c, 0x7a, 0x41, 0xd8, 0x63, 0xb7, 0x10, 0xf4, 0x3d, 0x86, 0x29, 0xc5,
        0x58,
    ]);

    /// Another seed, differing from [`SEED`] everywhere.
    const OTHER: Seed = Seed::new([0x91; 16]);

    #[test]
    fn serial_fragments_agree_at_every_byte_boundary() {
        let original = *b"S\0N\0-\0A\xD8\x81\xDC9\0\0\0";
        let mut whole = original;
        serial_fragment(&mut whole, 0, &SEED);
        assert_ne!(whole, original);
        for split in 0..=original.len() {
            let mut pieces = original;
            serial_fragment(&mut pieces[..split], 0, &SEED);
            serial_fragment(&mut pieces[split..], split, &SEED);
            assert_eq!(pieces, whole);
        }
        for (index, (original, replaced)) in original.iter().zip(whole).enumerate() {
            if index % 2 == 1 {
                assert_eq!(*original, replaced);
            }
        }
    }

    #[test]
    fn an_all_zero_digit_serial_changes() {
        let original = *b"0\0\x30\0\x30\0";
        let mut replaced = original;
        serial_fragment(&mut replaced, 0, &SEED);
        assert_ne!(replaced, original);
        assert!(replaced.iter().step_by(2).all(u8::is_ascii_digit));
    }

    #[test]
    fn zero_and_specials_are_fixed() {
        let original = b"0-0 0_0.0\0";
        assert_eq!(&text(original, &SEED), original);
    }

    #[test]
    fn digits_stay_digits() {
        let replaced = text(b"123456789", &SEED);
        for (original, replaced) in b"123456789".iter().zip(replaced.iter()) {
            assert!(
                replaced.is_ascii_digit(),
                "{replaced} replaced the digit {original}"
            );
        }
    }

    #[test]
    fn hex_stays_hex_in_its_case() {
        let replaced = text(b"ABCDEFabcdef", &SEED);
        for (original, replaced) in b"ABCDEFabcdef".iter().zip(replaced.iter()) {
            assert_eq!(
                original.is_ascii_uppercase(),
                replaced.is_ascii_uppercase(),
                "{replaced} replaced {original}"
            );
            assert!(
                replaced.is_ascii_hexdigit(),
                "{replaced} replaced the hex digit {original}"
            );
        }
    }

    #[test]
    fn letters_outside_hex_stay_outside_it() {
        let replaced = text(b"GHIJKLMNOPQRSTUVWXYZ", &SEED);
        for (original, replaced) in b"GHIJKLMNOPQRSTUVWXYZ".iter().zip(replaced.iter()) {
            assert!(
                (b'G'..=b'Z').contains(replaced),
                "{replaced} replaced the letter {original}"
            );
        }
        let replaced = text(b"ghijklmnopqrstuvwxyz", &SEED);
        for (original, replaced) in b"ghijklmnopqrstuvwxyz".iter().zip(replaced.iter()) {
            assert!(
                (b'g'..=b'z').contains(replaced),
                "{replaced} replaced the letter {original}"
            );
        }
    }

    #[test]
    fn a_replacement_actually_replaces() {
        // A class preserved is not a field preserved: with every class this
        // shape holds, some character of it has to move.
        let original = b"S4XPNV0K8123456";
        let replaced = text(original, &SEED);
        assert_ne!(
            &replaced, original,
            "no character of a fully-replaceable serial moved"
        );
    }

    #[test]
    fn length_is_preserved() {
        let replaced = text(b"an-identifier", &SEED);
        assert_eq!(replaced.len(), b"an-identifier".len());
    }

    #[test]
    fn the_same_field_and_seed_agree_with_themselves() {
        assert_eq!(
            text(b"S3X9NX0K123456", &SEED),
            text(b"S3X9NX0K123456", &SEED)
        );
        assert_eq!(
            bytes(&[1, 2, 3, 4, 5, 6, 7, 8], &SEED),
            bytes(&[1, 2, 3, 4, 5, 6, 7, 8], &SEED)
        );
    }

    #[test]
    fn another_seed_makes_another_identity() {
        assert_ne!(
            text(b"S3X9NX0K123456", &SEED),
            text(b"S3X9NX0K123456", &OTHER)
        );
        assert_ne!(
            bytes(&[1, 2, 3, 4, 5, 6, 7, 8], &SEED),
            bytes(&[1, 2, 3, 4, 5, 6, 7, 8], &OTHER)
        );
    }

    #[test]
    fn a_real_serial_actually_changes() {
        let replaced = text(b"S3X9NX0K123456", &SEED);
        assert_ne!(&replaced, b"S3X9NX0K123456");
    }

    #[test]
    fn a_field_of_zeroes_is_untouched() {
        assert_eq!(bytes(&[0; 16], &SEED), [0; 16]);
    }

    #[test]
    fn a_real_identifier_actually_changes() {
        let original = [0x4c, 0x55, 0xa3, 0x71, 0x00, 0x22, 0x19, 0xf0];
        assert_ne!(bytes(&original, &SEED), original);
    }

    #[test]
    fn differing_fields_differ_in_their_replacements() {
        // Two identifiers one byte apart, replaced under the same seed: the
        // whole input varies the stream, so the replacements are unrelated
        // rather than off by the one byte.
        let near = [0x4c, 0x55, 0xa3, 0x71, 0x00, 0x22, 0x19, 0xf0];
        let far = [0x4c, 0x55, 0xa3, 0x71, 0x00, 0x22, 0x19, 0xf1];
        assert_ne!(bytes(&near, &SEED), bytes(&far, &SEED));
    }

    /// A firmware-issued UUID, as a real machine's identity table carries it:
    /// version 1, time-based, with the node field set.
    const ISSUED: [u8; 16] = [
        0x4c, 0x4c, 0x45, 0x44, 0x00, 0x4f, 0x11, 0xd9, 0x8e, 0x41, 0x00, 0xc0, 0x4f, 0xd4, 0xb0,
        0x68,
    ];

    #[test]
    fn a_uuid_looks_version_four_and_variant_one() {
        for original in [ISSUED, [0; 16], [0xff; 16]] {
            let replaced = uuid(&original, &SEED);
            // The version is the nibble exactly; the rest of the byte is left
            // to the keyed stream, which is what keeps a nil or max original
            // from rendering as the anchor value a reader keys on.
            assert_eq!(replaced[6] & 0xf0, 0x40, "version nibble of {replaced:?}");
            assert_eq!(replaced[8] >> 6, 0b10, "variant bits of {replaced:?}");
        }
    }

    #[test]
    fn a_firmware_blank_is_not_rendered_as_a_blank_again() {
        // An all-zero or all-ones field is how the table's reader is told the
        // identity is absent or unset, so the replacement must not be one.
        assert_ne!(uuid(&[0; 16], &SEED), [0; 16]);
        assert_ne!(uuid(&[0xff; 16], &SEED), [0xff; 16]);
    }

    #[test]
    fn an_issued_uuid_actually_changes() {
        assert_ne!(uuid(&ISSUED, &SEED), ISSUED);
    }

    #[test]
    fn the_same_uuid_and_seed_agree_with_themselves() {
        assert_eq!(uuid(&ISSUED, &SEED), uuid(&ISSUED, &SEED));
    }

    #[test]
    fn another_seed_makes_another_uuid() {
        assert_ne!(uuid(&ISSUED, &SEED), uuid(&ISSUED, &OTHER));
    }

    #[test]
    fn differing_uuids_differ_in_their_replacements() {
        // Two fields one byte apart, replaced under the same seed: the whole
        // input varies the stream, so the replacements are unrelated rather
        // than off by the one byte.
        let mut far = ISSUED;
        far[7] ^= 0x01;
        assert_ne!(uuid(&ISSUED, &SEED), uuid(&far, &SEED));
    }
}
