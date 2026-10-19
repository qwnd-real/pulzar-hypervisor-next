//! Identity layouts, physical fragment preservation and live CRC context.

use alloc::vec;

use proptest::prelude::*;

use super::{CRC, Generation, Overlay, Serial, Spd, SpdError};

#[test]
fn each_generation_uses_its_absolute_serial_and_manufacturing_fields() {
    for (generation, serial_at, manufacturer_at, part_at, part_len) in [
        (Generation::Ddr3, 122, 117, 128, 18),
        (Generation::Ddr4, 325, 320, 329, 20),
        (Generation::Ddr5, 517, 512, 521, 30),
    ] {
        let mut bytes = fixture(generation);
        bytes[serial_at..serial_at + 4].copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
        bytes[manufacturer_at..manufacturer_at + 2].copy_from_slice(&[0x80, 0xce]);
        bytes[part_at..part_at + part_len].fill(b'X');
        let spd = Spd::parse(&bytes).unwrap();
        assert_eq!(spd.generation(), generation);
        assert_eq!(spd.serial().bytes(), [0x12, 0x34, 0x56, 0x78]);
        assert_eq!(spd.manufacturer_id(), 0xce80);
        assert_eq!(spd.part_number(), vec![b'X'; part_len]);
    }
}

#[test]
fn malformed_and_unsupported_snapshots_are_rejected() {
    assert_eq!(Spd::parse(&[]).unwrap_err(), SpdError::Truncated);
    assert_eq!(
        Spd::parse(&[0, 0x10, 0xff]).unwrap_err(),
        SpdError::MemoryType(0xff)
    );
    for generation in [Generation::Ddr3, Generation::Ddr4, Generation::Ddr5] {
        let mut bytes = fixture(generation);
        for end in 3..generation.bytes() {
            assert_eq!(Spd::parse(&bytes[..end]).unwrap_err(), SpdError::Truncated);
        }
        for revision in [0, 0x09, 0x20, 0xff] {
            bytes[1] = revision;
            assert_eq!(
                Spd::parse(&bytes).unwrap_err(),
                SpdError::Revision(revision)
            );
        }
        bytes[1] = 0x1f;
        assert!(Spd::parse(&bytes).is_ok());
    }
    assert!(Serial::new([0; 4]).is_missing());
    assert!(Serial::new([0xff; 4]).is_missing());
    assert!(!Serial::new([0, 0, 0, 1]).is_missing());
}

#[test]
fn ddr4_and_ddr5_modify_no_checksum_or_manufacturing_neighbors() {
    for generation in [Generation::Ddr4, Generation::Ddr5] {
        let bytes = fixture(generation);
        let mut observed = bytes.clone();
        let replacement = [0xa1, 0xb2, 0xc3, 0xd4];
        Overlay::new(Spd::parse(&bytes).unwrap(), Serial::new(replacement)).read(0, &mut observed);
        for (offset, (&original, &returned)) in bytes.iter().zip(&observed).enumerate() {
            let within = offset.checked_sub(generation.serial_offset());
            let expected = within
                .and_then(|lane| replacement.get(lane))
                .copied()
                .unwrap_or(original);
            assert_eq!(returned, expected, "{generation:?} byte {offset}");
        }
    }
}

#[test]
fn ddr3_short_coverage_does_not_touch_the_physical_crc() {
    let mut bytes = fixture(Generation::Ddr3);
    bytes[0] |= 0x80;
    let crc = CRC.checksum(&bytes[..117]);
    bytes[126..128].copy_from_slice(&crc.to_le_bytes());
    let spd = Spd::parse(&bytes).unwrap();
    assert!(spd.base_crc_valid());
    let overlay = Overlay::new(spd, Serial::new([0x12, 0x34, 0x56, 0x78]));
    let mut observed = bytes.clone();
    overlay.read(0, &mut observed);
    assert_eq!(&observed[126..128], &bytes[126..128]);
    assert!(Spd::parse(&observed).unwrap().base_crc_valid());
}

#[test]
fn accepted_serial_coverage_and_checksum_writes_update_live_context() {
    let mut bytes = fixture(Generation::Ddr3);
    let replacement = Serial::new([0xa1, 0xb2, 0xc3, 0xd4]);
    let mut overlay = Overlay::new(Spd::parse(&bytes).unwrap(), replacement);
    for (offset, data) in [
        (123, &[9, 8][..]),
        (0, &[0x80][..]),
        (0, &[0][..]),
        (126, &[3, 4][..]),
        (40, &[77][..]),
    ] {
        bytes[offset..offset + data.len()].copy_from_slice(data);
        overlay.observe_write(offset, data);
        let coverage = if bytes[0] & 0x80 != 0 { 117 } else { 126 };
        let physical_syndrome = stored_crc(&bytes) ^ CRC.checksum(&bytes[..coverage]);
        let mut observed = bytes.clone();
        overlay.read(0, &mut observed);
        assert_eq!(&observed[122..126], &replacement.bytes());
        assert_eq!(
            stored_crc(&observed) ^ CRC.checksum(&observed[..coverage]),
            physical_syndrome
        );
        assert_eq!(overlay.replacement(), replacement);
    }
}

#[test]
fn capacity_handles_ddr3_ranks_and_excludes_ecc() {
    let mut bytes = fixture(Generation::Ddr3);
    bytes[4] = 2;
    bytes[7] = 0x08;
    bytes[8] = 0x0b;
    assert_eq!(Spd::parse(&bytes).unwrap().capacity_bytes(), Some(4 << 30));
    bytes[7] = 0x20;
    assert_eq!(Spd::parse(&bytes).unwrap().capacity_bytes(), Some(16 << 30));
    bytes[7] = 0x28;
    assert_eq!(Spd::parse(&bytes).unwrap().capacity_bytes(), None);
}

#[test]
fn capacity_handles_ddr4_3ds_and_non_power_of_two_density_ratios() {
    let mut bytes = fixture(Generation::Ddr4);
    bytes[4] = 3;
    bytes[6] = 0xb2;
    bytes[12] = 0x09;
    bytes[13] = 0x0b;
    assert_eq!(Spd::parse(&bytes).unwrap().capacity_bytes(), Some(16 << 30));
    bytes[4] = 6;
    bytes[6] = 0;
    bytes[10] = 0x04;
    bytes[12] = 0x49;
    assert_eq!(Spd::parse(&bytes).unwrap().capacity_bytes(), Some(28 << 30));
    bytes[10] = 0x08;
    assert_eq!(Spd::parse(&bytes).unwrap().capacity_bytes(), Some(24 << 30));
    bytes[10] = 0x0c;
    assert_eq!(Spd::parse(&bytes).unwrap().capacity_bytes(), None);
}

#[test]
fn capacity_handles_ddr5_subchannels_and_asymmetric_3ds() {
    let mut bytes = fixture(Generation::Ddr5);
    bytes[4] = 4;
    bytes[6] = 0x20;
    bytes[192] = 0x10;
    bytes[234] = 0;
    bytes[235] = 0x32;
    assert_eq!(Spd::parse(&bytes).unwrap().capacity_bytes(), Some(16 << 30));
    bytes[8] = 0x42;
    bytes[10] = 0x20;
    bytes[234] = 0x48;
    assert_eq!(Spd::parse(&bytes).unwrap().capacity_bytes(), Some(32 << 30));
    bytes[10] = 0x40;
    assert_eq!(Spd::parse(&bytes).unwrap().capacity_bytes(), None);
    bytes[192] = 0x20;
    assert_eq!(Spd::parse(&bytes).unwrap().capacity_bytes(), None);
}

#[test]
fn overflowing_fragment_offsets_never_wrap_into_serials() {
    let bytes = fixture(Generation::Ddr3);
    let mut overlay = Overlay::new(Spd::parse(&bytes).unwrap(), Serial::new([1, 2, 3, 4]));
    let mut data = [9; 8];
    overlay.read(usize::MAX - 1, &mut data);
    overlay.observe_write(usize::MAX - 1, &[0x80; 8]);
    assert_eq!(data, [9; 8]);
    assert_eq!(overlay.read_byte(122, 0), 1);
}

proptest! {
    #[test]
    fn crc_delta_preserves_arbitrary_physical_error_syndromes(
        body in any::<[u8; 126]>(), stored in any::<u16>(), replacement in any::<[u8; 4]>()
    ) {
        let mut bytes = fixture(Generation::Ddr3);
        bytes[..126].copy_from_slice(&body);
        bytes[0] &= 0x7f;
        bytes[1] = 0x10;
        bytes[2] = 0x0b;
        bytes[126..128].copy_from_slice(&stored.to_le_bytes());
        let native_syndrome = CRC.checksum(&bytes[..126]) ^ stored;
        let mut observed = bytes.clone();
        Overlay::new(Spd::parse(&bytes).unwrap(), Serial::new(replacement)).read(0, &mut observed);
        prop_assert_eq!(CRC.checksum(&observed[..126]) ^ stored_crc(&observed), native_syndrome);
    }

    #[test]
    fn fragments_equal_full_reads_in_any_order(
        generation in 0_u8..3, start in 0_usize..1050, count in 0_usize..128,
        replacement in any::<[u8; 4]>()
    ) {
        let generation = [Generation::Ddr3, Generation::Ddr4, Generation::Ddr5][usize::from(generation)];
        let bytes = fixture(generation);
        let overlay = Overlay::new(Spd::parse(&bytes).unwrap(), Serial::new(replacement));
        let mut full = bytes.clone();
        overlay.read(0, &mut full);
        let start = start.min(bytes.len());
        let end = (start + count).min(bytes.len());
        let mut fragment = bytes[start..end].to_vec();
        overlay.read(start, &mut fragment);
        prop_assert_eq!(&fragment, &full[start..end]);
        for at in (start..end).rev() {
            prop_assert_eq!(overlay.read_byte(at, bytes[at]), full[at]);
        }
    }

    #[test]
    fn any_full_image_is_safe_to_inspect(mut bytes in prop::collection::vec(any::<u8>(), 1024)) {
        for generation in [Generation::Ddr3, Generation::Ddr4, Generation::Ddr5] {
            bytes[1] = 0x10;
            bytes[2] = generation.memory_type();
            let spd = Spd::parse(&bytes).unwrap();
            let _ = (spd.capacity_bytes(), spd.manufacturer_id(), spd.part_number(), spd.base_crc_valid());
        }
    }
}

fn fixture(generation: Generation) -> alloc::vec::Vec<u8> {
    let mut bytes = vec![0x5a; generation.bytes()];
    bytes[0] = 0;
    bytes[1] = 0x10;
    bytes[2] = generation.memory_type();
    let at = generation.serial_offset();
    bytes[at..at + 4].copy_from_slice(&[0x10, 0x20, 0x30, 0x40]);
    bytes
}

fn stored_crc(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[126], bytes[127]])
}
