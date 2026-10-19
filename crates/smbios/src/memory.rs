//! Validated memory-device inventory and explicit, complete serial edits.
//!
//! A populated record is never omitted from an edit plan. Every replacement
//! must name its exact original string, and no edit may change another field
//! through a shared string index.

use alloc::vec::Vec;

use crate::{
    Edit, EditPlan, MAX_EDITS, PoolString, SmbiosError, SmbiosTable, Structure, Structures, as_u64,
    plan,
};

const MEMORY_KIND: u8 = 17;
const SIZE_AT: usize = 0x0c;
const LOCATOR_AT: usize = 0x10;
const BANK_AT: usize = 0x11;
const TYPE_AT: usize = 0x12;
const MANUFACTURER_AT: usize = 0x17;
const SERIAL_AT: usize = 0x18;
const PART_AT: usize = 0x1a;
const EXTENDED_SIZE_AT: usize = 0x1c;
const MANUFACTURER_ID_AT: usize = 0x2c;
const STRING_FIELDS: [usize; 7] = [
    LOCATOR_AT,
    BANK_AT,
    MANUFACTURER_AT,
    SERIAL_AT,
    0x19,
    PART_AT,
    0x2b,
];
const LENGTHS: [usize; 8] = [0x15, 0x1b, 0x1c, 0x22, 0x28, 0x54, 0x5c, 0x64];
const EXTENDED_SIZE: u16 = 0x7fff;
const KIBIBYTE_SIZE: u16 = 0x8000;
const MEBIBYTE: u64 = 1 << 20;
const KIBIBYTE: u64 = 1 << 10;

/// The capacity recorded for a memory socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemorySize {
    /// No memory device is installed in this socket.
    Empty,
    /// A device is installed, but firmware does not state its capacity.
    Unknown,
    /// The installed device's capacity in bytes.
    Bytes(u64),
}

impl MemorySize {
    /// Whether the record describes an installed device.
    #[must_use]
    pub const fn is_populated(self) -> bool {
        !matches!(self, Self::Empty)
    }

    /// The known installed capacity, excluding empty and unknown sockets.
    #[must_use]
    pub const fn bytes(self) -> Option<u64> {
        match self {
            Self::Bytes(bytes) => Some(bytes),
            Self::Empty | Self::Unknown => None,
        }
    }
}

/// One Type 17 record with a supported layout and validated string indexes.
#[derive(Clone, Copy, Debug)]
pub struct MemoryDevice<'a> {
    structure: Structure<'a>,
    size: MemorySize,
}

impl<'a> MemoryDevice<'a> {
    /// The handle identifying this record within its table.
    #[must_use]
    pub const fn handle(&self) -> u16 {
        self.structure.handle()
    }

    /// Whether the socket is populated, and the installed capacity if known.
    #[must_use]
    pub const fn size(&self) -> MemorySize {
        self.size
    }

    /// The SMBIOS memory-type code, which is distinct from the SPD type code.
    #[must_use]
    pub fn memory_type(&self) -> u8 {
        self.structure.formatted()[TYPE_AT]
    }

    /// The original serial string, absent only for an empty socket.
    #[must_use]
    pub fn serial(&self) -> Option<&'a [u8]> {
        self.string(SERIAL_AT).map(|string| string.bytes())
    }

    /// The manufacturer string when firmware supplies one.
    #[must_use]
    pub fn manufacturer(&self) -> Option<&'a [u8]> {
        self.string(MANUFACTURER_AT).map(|string| string.bytes())
    }

    /// The part-number string when firmware supplies one.
    #[must_use]
    pub fn part_number(&self) -> Option<&'a [u8]> {
        self.string(PART_AT).map(|string| string.bytes())
    }

    /// The physical socket locator when firmware supplies one.
    #[must_use]
    pub fn locator(&self) -> Option<&'a [u8]> {
        self.string(LOCATOR_AT).map(|string| string.bytes())
    }

    /// The bank locator when firmware supplies one.
    #[must_use]
    pub fn bank_locator(&self) -> Option<&'a [u8]> {
        self.string(BANK_AT).map(|string| string.bytes())
    }

    /// The raw two-byte JEDEC module manufacturer ID, if present and known.
    #[must_use]
    pub fn manufacturer_id(&self) -> Option<u16> {
        let bytes = self
            .structure
            .formatted()
            .get(MANUFACTURER_ID_AT..MANUFACTURER_ID_AT + 2)?;
        let id = u16::from_le_bytes([bytes[0], bytes[1]]);
        (id != 0).then_some(id)
    }

    fn parse(structure: Structure<'a>) -> Result<Self, SmbiosError> {
        let invalid = SmbiosError::InvalidMemoryDevice {
            handle: structure.handle(),
        };
        let formatted = structure.formatted();
        if !LENGTHS.contains(&formatted.len()) {
            return Err(invalid);
        }
        for at in STRING_FIELDS {
            if let Some(&index) = formatted.get(at)
                && index != 0
                && structure
                    .string(index)
                    .is_none_or(|string| string.bytes().is_empty())
            {
                return Err(invalid);
            }
        }
        let size = size(formatted).ok_or(invalid)?;
        let device = Self { structure, size };
        if size.is_populated() && device.serial().is_none() {
            return Err(invalid);
        }
        Ok(device)
    }

    fn string(&self, at: usize) -> Option<PoolString<'a>> {
        self.structure
            .formatted()
            .get(at)
            .and_then(|&index| self.structure.string(index))
    }

    fn edit(&self, serial: &MemorySerial<'_>) -> Result<Edit, SmbiosError> {
        let invalid = SmbiosError::InvalidMemorySerial {
            handle: self.handle(),
        };
        let string = self.string(SERIAL_AT).ok_or(invalid)?;
        let index = self.structure.formatted()[SERIAL_AT];
        if STRING_FIELDS
            .iter()
            .any(|&at| at != SERIAL_AT && self.structure.formatted().get(at) == Some(&index))
        {
            return Err(SmbiosError::SharedMemorySerial {
                handle: self.handle(),
            });
        }
        if string.bytes() != serial.original
            || serial.original == serial.replacement
            || serial.replacement.contains(&0)
        {
            return Err(invalid);
        }
        Edit::from_bytes(string.at(), string.bytes(), serial.replacement).ok_or(invalid)
    }
}

/// An explicit serial replacement derived from the same identity as SPD.
#[derive(Clone, Copy, Debug)]
pub struct MemorySerial<'a> {
    handle: u16,
    original: &'a [u8],
    replacement: &'a [u8],
}

impl<'a> MemorySerial<'a> {
    /// Names a record and its exact original and replacement string bytes.
    ///
    /// The table validates all three before returning an edit plan.
    #[must_use]
    pub const fn new(handle: u16, original: &'a [u8], replacement: &'a [u8]) -> Self {
        Self {
            handle,
            original,
            replacement,
        }
    }
}

impl SmbiosTable {
    /// Reads every memory-device record from a complete, validated table.
    ///
    /// The inventory is allocated during boot, so empty sockets do not use
    /// the fixed capacity reserved for actual edits.
    ///
    /// # Errors
    ///
    /// Rejects truncated tables, incomplete record counts, unsupported Type
    /// 17 layouts, invalid fields, and duplicate memory-device handles.
    pub fn memory_devices<'a>(
        &self,
        bytes: &'a [u8],
    ) -> Result<Vec<MemoryDevice<'a>>, SmbiosError> {
        let mut walk = self.memory_walk(bytes)?;
        inventory(&mut walk)
    }

    /// Prepares exactly one serial edit for every populated memory device.
    ///
    /// All input bytes remain untouched. A caller must prepare every table
    /// view and the matching SPD interception before publishing these edits.
    ///
    /// # Errors
    ///
    /// Rejects an invalid inventory, duplicate or unused requests, unbound
    /// populated devices, shared serial strings, changed originals, unequal
    /// lengths, NUL-containing replacements, and exhausted edit capacity.
    pub fn memory_serial_edits(
        &self,
        bytes: &[u8],
        replacements: &[MemorySerial<'_>],
    ) -> Result<EditPlan, SmbiosError> {
        for (index, serial) in replacements.iter().enumerate() {
            if replacements[..index]
                .iter()
                .any(|other| serial.handle == other.handle)
            {
                return Err(SmbiosError::DuplicateMemoryDevice {
                    handle: serial.handle,
                });
            }
        }
        let mut walk = self.memory_walk(bytes)?;
        let devices = inventory(&mut walk)?;
        let mut edits = heapless::Vec::<Edit, MAX_EDITS>::new();
        for device in devices.iter().filter(|device| device.size.is_populated()) {
            let serial = replacements
                .iter()
                .find(|serial| serial.handle == device.handle())
                .ok_or(SmbiosError::UnboundMemoryDevice {
                    handle: device.handle(),
                })?;
            plan::record(&mut edits, device.edit(serial)?)?;
        }
        for serial in replacements {
            if !devices
                .iter()
                .any(|device| device.handle() == serial.handle && device.size.is_populated())
            {
                return Err(SmbiosError::UnknownMemoryDevice {
                    handle: serial.handle,
                });
            }
        }
        Ok(EditPlan::new(edits, walk.walked()))
    }

    fn memory_walk<'a>(&self, bytes: &'a [u8]) -> Result<Structures<'a>, SmbiosError> {
        let bytes = bytes.get(..self.limit()).ok_or(SmbiosError::CorruptTable {
            at: as_u64(bytes.len()),
        })?;
        Ok(Structures::strict(bytes, self.count()))
    }
}

fn inventory<'a>(walk: &mut Structures<'a>) -> Result<Vec<MemoryDevice<'a>>, SmbiosError> {
    let mut devices = Vec::<MemoryDevice<'a>>::new();
    for structure in walk {
        let structure = structure?;
        if structure.kind() != MEMORY_KIND {
            continue;
        }
        if devices
            .iter()
            .any(|device| device.handle() == structure.handle())
        {
            return Err(SmbiosError::DuplicateMemoryDevice {
                handle: structure.handle(),
            });
        }
        devices.push(MemoryDevice::parse(structure)?);
    }
    Ok(devices)
}

fn size(formatted: &[u8]) -> Option<MemorySize> {
    let size = u16::from_le_bytes([formatted[SIZE_AT], formatted[SIZE_AT + 1]]);
    match size {
        0 => Some(MemorySize::Empty),
        u16::MAX => Some(MemorySize::Unknown),
        EXTENDED_SIZE => {
            let bytes = formatted.get(EXTENDED_SIZE_AT..EXTENDED_SIZE_AT + 4)?;
            let size = u32::from_le_bytes(bytes.try_into().ok()?);
            (size >= u32::from(EXTENDED_SIZE) && size <= i32::MAX.unsigned_abs())
                .then_some(MemorySize::Bytes(u64::from(size) * MEBIBYTE))
        }
        KIBIBYTE_SIZE => None,
        _ if size & KIBIBYTE_SIZE != 0 => Some(MemorySize::Bytes(
            u64::from(size & !KIBIBYTE_SIZE) * KIBIBYTE,
        )),
        _ => Some(MemorySize::Bytes(u64::from(size) * MEBIBYTE)),
    }
}

#[cfg(test)]
mod tests {
    //! Complete inventory and edit preparation against malformed and shared
    //! firmware records; no test writes a firmware table.

    use alloc::vec::Vec;

    use x86_64::PhysAddr;

    use super::{
        EXTENDED_SIZE_AT, MANUFACTURER_ID_AT, MEMORY_KIND, MemorySerial, MemorySize, SERIAL_AT,
        SIZE_AT, STRING_FIELDS,
    };
    use crate::{MAX_EDITS, SmbiosError, SmbiosTable, testdata, v2_entry, v3_entry};

    const ORIGINAL: &[u8] = b"0123ABCD";
    const REPLACEMENT: &[u8] = b"9876FEDC";
    const POINT: PhysAddr = PhysAddr::new(0x1000);

    fn device(handle: u16, size: u16, serial: &[u8]) -> Vec<u8> {
        let mut formatted = [0; 0x54 - 4];
        formatted[SIZE_AT - 4..SIZE_AT - 2].copy_from_slice(&size.to_le_bytes());
        formatted[0x12 - 4] = 0x1a;
        for (at, index) in [
            (0x10, 4),
            (0x11, 5),
            (0x17, 2),
            (SERIAL_AT, 1),
            (0x1a, 3),
            (0x2b, 6),
        ] {
            formatted[at - 4] = index;
        }
        formatted[MANUFACTURER_ID_AT - 4..MANUFACTURER_ID_AT - 2]
            .copy_from_slice(&0x2c80_u16.to_le_bytes());
        testdata::record(
            MEMORY_KIND,
            handle,
            &formatted,
            &[serial, b"Vendor", b"Part", b"DIMM0", b"Bank0", b"1.0"],
        )
        .to_vec()
    }

    fn table(records: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes: Vec<u8> = records.iter().flatten().copied().collect();
        bytes.extend_from_slice(&testdata::record(127, u16::MAX, &[], &[]));
        bytes
    }

    fn named(bytes: &[u8]) -> SmbiosTable {
        v3_entry(
            &testdata::entry3((3, 8), u32::try_from(bytes.len()).unwrap(), 0x2000),
            POINT,
        )
        .unwrap()
    }

    fn request(handle: u16) -> MemorySerial<'static> {
        MemorySerial::new(handle, ORIGINAL, REPLACEMENT)
    }

    #[test]
    fn inventory_preserves_identity_and_capacity_fields() {
        let bytes = table(&[device(17, 8192, ORIGINAL), device(18, 0, ORIGINAL)]);
        let devices = named(&bytes).memory_devices(&bytes).unwrap();
        assert_eq!(devices.len(), 2);
        let memory = &devices[0];
        assert_eq!(memory.handle(), 17);
        assert_eq!(memory.size(), MemorySize::Bytes(8 << 30));
        assert_eq!(memory.memory_type(), 0x1a);
        assert_eq!(memory.serial(), Some(ORIGINAL));
        assert_eq!(memory.part_number(), Some(b"Part".as_slice()));
        assert_eq!(memory.manufacturer(), Some(b"Vendor".as_slice()));
        assert_eq!(memory.manufacturer_id(), Some(0x2c80));
        assert_eq!(memory.locator(), Some(b"DIMM0".as_slice()));
        assert_eq!(memory.bank_locator(), Some(b"Bank0".as_slice()));
        assert_eq!(devices[1].size(), MemorySize::Empty);
        assert!(!devices[1].size().is_populated());
    }

    #[test]
    fn size_encodings_distinguish_unknown_empty_and_extended_capacity() {
        for (encoded, expected) in [
            (0, MemorySize::Empty),
            (u16::MAX, MemorySize::Unknown),
            (0x8100, MemorySize::Bytes(256 << 10)),
            (0x7fff, MemorySize::Bytes(64 << 30)),
        ] {
            let mut record = device(17, encoded, ORIGINAL);
            record[EXTENDED_SIZE_AT..EXTENDED_SIZE_AT + 4]
                .copy_from_slice(&65536_u32.to_le_bytes());
            let bytes = table(&[record]);
            assert_eq!(
                named(&bytes).memory_devices(&bytes).unwrap()[0].size(),
                expected
            );
        }
        for extended in [0_u32, 0x7ffe, 0x8000_0000] {
            let mut record = device(17, 0x7fff, ORIGINAL);
            record[EXTENDED_SIZE_AT..EXTENDED_SIZE_AT + 4].copy_from_slice(&extended.to_le_bytes());
            let bytes = table(&[record]);
            assert!(named(&bytes).memory_devices(&bytes).is_err());
        }
    }

    #[test]
    fn explicit_edits_only_change_the_named_serial_bytes() {
        let bytes = table(&[device(17, 8192, ORIGINAL), device(18, 0, ORIGINAL)]);
        let plan = named(&bytes)
            .memory_serial_edits(&bytes, &[request(17)])
            .unwrap();
        assert_eq!(plan.edits().len(), 1);
        assert_eq!(plan.walked_len(), bytes.len());
        let edit = &plan.edits()[0];
        assert_eq!(edit.original(), ORIGINAL);
        assert_eq!(edit.replacement(), REPLACEMENT);
        let mut changed = bytes.clone();
        changed[edit.at()..edit.at() + edit.replacement().len()]
            .copy_from_slice(edit.replacement());
        for (at, (&before, &after)) in bytes.iter().zip(&changed).enumerate() {
            if !(edit.at()..edit.at() + ORIGINAL.len()).contains(&at) {
                assert_eq!(before, after);
            }
        }
    }

    #[test]
    fn a_later_unbound_device_refuses_the_whole_plan() {
        let bytes = table(&[device(17, 8192, ORIGINAL), device(18, 8192, ORIGINAL)]);
        assert_eq!(
            named(&bytes).memory_serial_edits(&bytes, &[request(17)]),
            Err(SmbiosError::UnboundMemoryDevice { handle: 18 })
        );
        assert!(
            named(&bytes)
                .memory_serial_edits(&bytes, &[request(17), request(18)])
                .is_ok()
        );
    }

    #[test]
    fn duplicate_handles_and_duplicate_requests_are_refused() {
        let duplicate = table(&[device(17, 8192, ORIGINAL), device(17, 8192, ORIGINAL)]);
        assert!(matches!(
            named(&duplicate).memory_devices(&duplicate),
            Err(SmbiosError::DuplicateMemoryDevice { handle: 17 })
        ));
        let bytes = table(&[device(17, 8192, ORIGINAL)]);
        assert_eq!(
            named(&bytes).memory_serial_edits(&bytes, &[request(17), request(17)]),
            Err(SmbiosError::DuplicateMemoryDevice { handle: 17 })
        );
    }

    #[test]
    fn unknown_handles_and_empty_socket_requests_are_refused() {
        let bytes = table(&[device(17, 8192, ORIGINAL), device(18, 0, ORIGINAL)]);
        for handle in [18, 19] {
            assert_eq!(
                named(&bytes).memory_serial_edits(&bytes, &[request(17), request(handle)]),
                Err(SmbiosError::UnknownMemoryDevice { handle })
            );
        }
    }

    #[test]
    fn every_other_string_field_is_checked_for_serial_sharing() {
        for at in STRING_FIELDS.into_iter().filter(|&at| at != SERIAL_AT) {
            let mut record = device(17, 8192, ORIGINAL);
            record[at] = record[SERIAL_AT];
            let bytes = table(&[record]);
            assert_eq!(
                named(&bytes).memory_serial_edits(&bytes, &[request(17)]),
                Err(SmbiosError::SharedMemorySerial { handle: 17 })
            );
        }
    }

    #[test]
    fn replacement_requires_the_exact_original_and_preserves_pool_shape() {
        let bytes = table(&[device(17, 8192, ORIGINAL)]);
        for (original, replacement) in [
            (b"0123abcd".as_slice(), REPLACEMENT),
            (ORIGINAL, b"short".as_slice()),
            (ORIGINAL, b"9876\0EDC".as_slice()),
            (ORIGINAL, ORIGINAL),
        ] {
            assert_eq!(
                named(&bytes)
                    .memory_serial_edits(&bytes, &[MemorySerial::new(17, original, replacement)],),
                Err(SmbiosError::InvalidMemorySerial { handle: 17 })
            );
        }
        let long = [b'A'; 65];
        let bytes = table(&[device(17, 8192, &long)]);
        assert_eq!(
            named(&bytes)
                .memory_serial_edits(&bytes, &[MemorySerial::new(17, &long, &[b'B'; 65])],),
            Err(SmbiosError::InvalidMemorySerial { handle: 17 })
        );
    }

    #[test]
    fn invalid_string_indexes_and_populated_records_without_serials_are_refused() {
        for index in [0, 7, u8::MAX] {
            let mut record = device(17, 8192, ORIGINAL);
            record[SERIAL_AT] = index;
            let bytes = table(&[record]);
            assert!(matches!(
                named(&bytes).memory_devices(&bytes),
                Err(SmbiosError::InvalidMemoryDevice { handle: 17 })
            ));
        }
        let mut empty = device(17, 0, ORIGINAL);
        empty[SERIAL_AT] = 0;
        let bytes = table(&[empty]);
        assert!(named(&bytes).memory_devices(&bytes).is_ok());
    }

    #[test]
    fn missing_record_terminators_and_end_markers_are_corruption() {
        let complete_record = device(17, 8192, ORIGINAL);
        for remove in [0, 1, 2] {
            let bytes = &complete_record[..complete_record.len() - remove];
            assert!(matches!(
                named(bytes).memory_devices(bytes),
                Err(SmbiosError::CorruptTable { .. })
            ));
        }
        let bytes = table(&[device(17, 8192, ORIGINAL)]);
        assert!(
            named(&bytes)
                .memory_devices(&bytes[..bytes.len() - 1])
                .is_err()
        );
    }

    #[test]
    fn legacy_declared_count_must_be_complete() {
        let bytes = device(17, 8192, ORIGINAL);
        let entry = testdata::entry2(
            Some((2, 8)),
            u16::try_from(bytes.len()).unwrap(),
            0x2000,
            2,
            0x28,
        );
        let named = v2_entry(&entry, POINT).unwrap();
        assert!(matches!(
            named.memory_devices(&bytes),
            Err(SmbiosError::CorruptTable { .. })
        ));
        assert_eq!(named.structures(&bytes).count(), 1);
    }

    #[test]
    fn legacy_count_cannot_hide_a_populated_record_within_the_table_extent() {
        let records = [device(17, 8192, ORIGINAL), device(18, 8192, ORIGINAL)];
        let bytes: Vec<_> = records.iter().flatten().copied().collect();
        let entry = testdata::entry2(
            Some((2, 8)),
            u16::try_from(bytes.len()).unwrap(),
            0x2000,
            1,
            0x28,
        );
        let named = v2_entry(&entry, POINT).unwrap();
        assert!(matches!(
            named.memory_serial_edits(&bytes, &[request(17)]),
            Err(SmbiosError::CorruptTable { .. })
        ));
        assert_eq!(named.structures(&bytes).count(), 1);
    }

    #[test]
    fn edit_capacity_never_drops_a_populated_record() {
        let records: Vec<_> = (0..=MAX_EDITS)
            .map(|index| device(u16::try_from(index).unwrap(), 8192, ORIGINAL))
            .collect();
        let requests: Vec<_> = (0..=MAX_EDITS)
            .map(|index| request(u16::try_from(index).unwrap()))
            .collect();
        let bytes = table(&records[..MAX_EDITS]);
        assert_eq!(
            named(&bytes)
                .memory_serial_edits(&bytes, &requests[..MAX_EDITS])
                .unwrap()
                .edits()
                .len(),
            MAX_EDITS
        );
        let bytes = table(&records);
        assert!(matches!(
            named(&bytes).memory_serial_edits(&bytes, &requests),
            Err(SmbiosError::PlansExhausted { .. })
        ));
    }
}
