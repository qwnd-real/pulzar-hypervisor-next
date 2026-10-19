//! The bytes the test modules read their entry points and tables out of: a
//! builder for each of the shapes the encodings state, shared so that every
//! module builds on the same bytes rather than a second reading of them.
//!
//! The builders stand on the encodings' own word for their layouts — anchor,
//! length, the fields between, and the checksum that makes the signed span
//! sum to nothing — so that a broken fixture is the test's to blame and not
//! the walk's.

use heapless::Vec;

/// The checksum byte that makes `header` sum to nothing with the byte
/// standing at `at` excluded: how the encodings build their own.
pub fn checksum(header: &[u8], at: usize) -> u8 {
    let sum: u32 = header.iter().enumerate().fold(0, |sum, (place, byte)| {
        if place == at {
            sum
        } else {
            sum + u32::from(*byte)
        }
    });
    u8::try_from((256 - sum % 256) % 256).unwrap()
}

/// A 3.0 entry point's bytes, signed: the anchor and length where the
/// encoding puts them, the version named, and the table's stated extent and
/// address.
pub fn entry3(version: (u8, u8), maximum: u32, table: u64) -> [u8; 32] {
    let mut bytes = [0; 32];
    bytes[..5].copy_from_slice(b"_SM3_");
    bytes[0x06] = 0x18;
    bytes[0x07] = version.0;
    bytes[0x08] = version.1;
    bytes[0x0c..0x10].copy_from_slice(&maximum.to_le_bytes());
    bytes[0x10..0x18].copy_from_slice(&table.to_le_bytes());
    bytes[0x05] = checksum(&bytes, 0x05);
    bytes
}

/// A 2.x entry point's bytes, signed in both halves: the interim anchor and
/// the extent, address and count it guards always — the packed version at
/// its end — and the surrounding `_SM_` half with its version when
/// `present`.
pub fn entry2(
    present: Option<(u8, u8)>,
    limit: u16,
    table: u32,
    count: u16,
    packed: u8,
) -> [u8; 32] {
    let mut bytes = [0; 32];
    bytes[0x10..0x15].copy_from_slice(b"_DMI_");
    bytes[0x16..0x18].copy_from_slice(&limit.to_le_bytes());
    bytes[0x18..0x1c].copy_from_slice(&table.to_le_bytes());
    bytes[0x1c..0x1e].copy_from_slice(&count.to_le_bytes());
    bytes[0x1e] = packed;
    bytes[0x15] = checksum(&bytes, 0x15);
    if let Some(version) = present {
        bytes[..4].copy_from_slice(b"_SM_");
        bytes[0x05] = 0x20;
        bytes[0x06] = version.0;
        bytes[0x07] = version.1;
        bytes[0x04] = checksum(&bytes, 0x04);
    }
    bytes
}

/// One record's bytes: its kind, the formatted length it claims over header
/// and area, its handle, the area, then each string with the NUL that ends
/// it and the further NUL that ends the set — with one more, for the pair a
/// reader walks to, when the record names no string at all.
pub fn record(kind: u8, handle: u16, formatted: &[u8], strings: &[&[u8]]) -> Vec<u8, 256> {
    let mut bytes = Vec::new();
    bytes.push(kind).unwrap();
    bytes
        .push(u8::try_from(4 + formatted.len()).unwrap())
        .unwrap();
    bytes.extend_from_slice(&handle.to_le_bytes()).unwrap();
    bytes.extend_from_slice(formatted).unwrap();
    for string in strings {
        bytes.extend_from_slice(string).unwrap();
        bytes.push(0).unwrap();
    }
    bytes.push(0).unwrap();
    if strings.is_empty() {
        bytes.push(0).unwrap();
    }
    bytes
}

/// A table from records serialized in the order they are listed.
pub fn table(records: &[&[u8]]) -> Vec<u8, 256> {
    let mut table = Vec::new();
    for record in records {
        table.extend_from_slice(record).unwrap();
    }
    table
}
