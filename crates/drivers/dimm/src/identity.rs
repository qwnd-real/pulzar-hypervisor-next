//! One boot-bound serial per physical module and verified SMBIOS formatting.
//!
//! Identity generation is independent of bus addresses and table handles.
//! Each table must bind its complete populated inventory to those same
//! identities before either presentation is published.

use alloc::{format, vec, vec::Vec};

use smbios::{MemoryDevice, MemorySerial};
use spoof::Seed;
use thiserror::Error;

use crate::spd::{Generation, Serial, Spd};

const HEX_DIGITS: usize = 8;

/// A physical module's position in the prepared endpoint inventory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleIndex(usize);

impl ModuleIndex {
    /// The index used by the caller's controller/route/address inventory.
    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}

/// The native SPD metadata and the single replacement chosen for it.
#[derive(Clone, Copy, Debug)]
pub struct ModuleIdentity<'a> {
    spd: Spd<'a>,
    replacement: Serial,
}

impl<'a> ModuleIdentity<'a> {
    /// The native metadata used to corroborate SMBIOS records.
    #[must_use]
    pub const fn spd(&self) -> Spd<'a> {
        self.spd
    }

    /// The original serial in ascending SPD byte order.
    #[must_use]
    pub fn original(&self) -> Serial {
        self.spd.serial()
    }

    /// The replacement shared by direct SPD reads and every table view.
    #[must_use]
    pub const fn replacement(&self) -> Serial {
        self.replacement
    }
}

/// All physical module identities prepared from one seed.
#[derive(Debug)]
pub struct Identities<'a> {
    modules: Vec<ModuleIdentity<'a>>,
}

impl<'a> Identities<'a> {
    /// Generates each replacement exactly once from the native serial.
    ///
    /// # Errors
    ///
    /// Rejects an empty inventory, absent/duplicate originals, unchanged or
    /// reserved replacements, and collisions with any visible identity.
    pub fn new(spds: &[Spd<'a>], seed: &Seed) -> Result<Self, IdentityError> {
        if spds.is_empty() {
            return Err(IdentityError::EmptyInventory);
        }
        for (index, spd) in spds.iter().enumerate() {
            let module = ModuleIndex(index);
            if spd.serial().is_missing() {
                return Err(IdentityError::MissingSerial { module });
            }
            if spds[..index]
                .iter()
                .any(|other| other.serial() == spd.serial())
            {
                return Err(IdentityError::DuplicateSerial { module });
            }
        }
        let modules: Vec<_> = spds
            .iter()
            .map(|&spd| ModuleIdentity {
                spd,
                replacement: Serial::new(spoof::bytes(&spd.serial().bytes(), seed)),
            })
            .collect();
        validate_replacements(&modules)?;
        Ok(Self { modules })
    }

    /// The identities in the same order as the physical endpoint inventory.
    #[must_use]
    pub fn modules(&self) -> &[ModuleIdentity<'a>] {
        &self.modules
    }

    /// Binds a complete Type 17 inventory to the prepared physical modules.
    ///
    /// The supported formatter is eight hexadecimal digits in ascending SPD
    /// byte order, with original letter case and surrounding ASCII whitespace
    /// preserved. Digit-only strings borrow case only from a consistent
    /// demonstrated convention in the same table. A reversal-invariant serial
    /// needs another module to demonstrate the byte order.
    ///
    /// # Errors
    ///
    /// Rejects unsupported or ambiguous formatting, conflicting metadata,
    /// missing modules, and multiple records bound to the same endpoint.
    pub fn bind(&self, devices: &[MemoryDevice<'_>]) -> Result<Vec<MemoryBinding>, IdentityError> {
        let mut matched = vec![false; self.modules.len()];
        let mut records = Vec::new();
        let mut demonstrated_order = false;
        let mut demonstrated_case = None;
        let mut conflicting_case = false;
        for device in devices.iter().filter(|device| device.size().is_populated()) {
            let handle = device.handle();
            let original = device
                .serial()
                .ok_or(IdentityError::UnsupportedFormat { handle })?;
            let parsed = ParsedSerial::parse(original, handle)?;
            let index = self
                .modules
                .iter()
                .position(|module| module.original() == parsed.serial)
                .ok_or(IdentityError::UnmatchedDevice { handle })?;
            if matched[index] {
                return Err(IdentityError::DuplicateBinding { handle });
            }
            corroborate(self.modules[index].spd, device)?;
            matched[index] = true;
            let reverse = reversed(parsed.serial);
            let reverse_matches = self.modules.iter().any(|candidate| {
                candidate.original() == reverse && corroborate(candidate.spd, device).is_ok()
            });
            demonstrated_order |= !reverse_matches;
            if let Some(case) = parsed.case {
                if demonstrated_case.is_some_and(|previous| case != previous) {
                    conflicting_case = true;
                }
                demonstrated_case = Some(case);
            }
            records.push((device, parsed, ModuleIndex(index)));
        }
        if let Some(index) = matched.iter().position(|matched| !matched) {
            return Err(IdentityError::UnboundModule {
                module: ModuleIndex(index),
            });
        }
        let common_case = (!conflicting_case).then_some(demonstrated_case).flatten();
        records
            .into_iter()
            .map(|(device, parsed, module)| {
                let handle = device.handle();
                if !demonstrated_order {
                    return Err(IdentityError::AmbiguousFormat { handle });
                }
                let case = parsed
                    .case
                    .or(common_case)
                    .ok_or(IdentityError::AmbiguousFormat { handle })?;
                let replacement = self.modules[module.get()].replacement;
                Ok(MemoryBinding {
                    module,
                    handle,
                    original: parsed.original.to_vec(),
                    replacement: parsed.replace(replacement, case),
                })
            })
            .collect()
    }
}

/// A verified table record and its exact length-preserving serial edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryBinding {
    module: ModuleIndex,
    handle: u16,
    original: Vec<u8>,
    replacement: Vec<u8>,
}

impl MemoryBinding {
    /// The physical endpoint that this table record represents.
    #[must_use]
    pub const fn module(&self) -> ModuleIndex {
        self.module
    }

    /// The SMBIOS handle in this particular table view.
    #[must_use]
    pub const fn handle(&self) -> u16 {
        self.handle
    }

    /// The explicit input to the table's all-or-none edit preparation.
    #[must_use]
    pub fn edit(&self) -> MemorySerial<'_> {
        MemorySerial::new(self.handle, &self.original, &self.replacement)
    }
}

/// Why the two serial presentations cannot be published consistently.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum IdentityError {
    /// No physical modules were supplied.
    #[error("the DIMM inventory is empty")]
    EmptyInventory,
    /// A module's original serial is an absent or erased sentinel.
    #[error("module {module:?} has no usable serial")]
    MissingSerial {
        /// The physical inventory entry that was refused.
        module: ModuleIndex,
    },
    /// Two modules have the same original serial.
    #[error("module {module:?} repeats an original serial")]
    DuplicateSerial {
        /// The later physical inventory entry.
        module: ModuleIndex,
    },
    /// The transform returned the original identity.
    #[error("module {module:?} has an unchanged replacement")]
    UnchangedSerial {
        /// The physical inventory entry that was refused.
        module: ModuleIndex,
    },
    /// The transform returned an absent or erased sentinel.
    #[error("module {module:?} has a reserved replacement")]
    ReservedSerial {
        /// The physical inventory entry that was refused.
        module: ModuleIndex,
    },
    /// A replacement equals another original or replacement serial.
    #[error("module {module:?} has a colliding replacement")]
    SerialCollision {
        /// The physical inventory entry that was refused.
        module: ModuleIndex,
    },
    /// The string does not use the supported hexadecimal formatter.
    #[error("memory device {handle:#x} uses an unsupported serial format")]
    UnsupportedFormat {
        /// The table record that was refused.
        handle: u16,
    },
    /// Original strings do not demonstrate case or byte order.
    #[error("memory device {handle:#x} has ambiguous serial formatting")]
    AmbiguousFormat {
        /// The table record that cannot be formatted without guessing.
        handle: u16,
    },
    /// No physical serial matches the record in ascending SPD byte order.
    #[error("memory device {handle:#x} matches no physical serial")]
    UnmatchedDevice {
        /// The table record that could not be bound.
        handle: u16,
    },
    /// Serial agreement contradicts generation, part, manufacturer or size.
    #[error("memory device {handle:#x} contradicts the physical DIMM metadata")]
    ConflictingMetadata {
        /// The table record whose other identity evidence disagrees.
        handle: u16,
    },
    /// More than one populated record names the same physical endpoint.
    #[error("memory device {handle:#x} repeats a physical DIMM binding")]
    DuplicateBinding {
        /// The later table record.
        handle: u16,
    },
    /// A physical module is absent from the populated table inventory.
    #[error("module {module:?} has no memory-device record")]
    UnboundModule {
        /// The physical inventory entry missing from the table.
        module: ModuleIndex,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LetterCase {
    Upper,
    Lower,
}

struct ParsedSerial<'a> {
    original: &'a [u8],
    serial: Serial,
    case: Option<LetterCase>,
    first: usize,
}

impl<'a> ParsedSerial<'a> {
    fn parse(original: &'a [u8], handle: u16) -> Result<Self, IdentityError> {
        let invalid = IdentityError::UnsupportedFormat { handle };
        let digits = original.trim_ascii();
        if digits.len() != HEX_DIGITS || !digits.iter().all(u8::is_ascii_hexdigit) {
            return Err(invalid);
        }
        let upper = digits.iter().any(u8::is_ascii_uppercase);
        let lower = digits.iter().any(u8::is_ascii_lowercase);
        let case = match (upper, lower) {
            (true, false) => Some(LetterCase::Upper),
            (false, true) => Some(LetterCase::Lower),
            (false, false) => None,
            (true, true) => return Err(invalid),
        };
        let text = core::str::from_utf8(digits).map_err(|_| invalid)?;
        let number = u32::from_str_radix(text, 16).map_err(|_| invalid)?;
        Ok(Self {
            original,
            serial: Serial::new(number.to_be_bytes()),
            case,
            first: original.len() - original.trim_ascii_start().len(),
        })
    }

    fn replace(&self, serial: Serial, case: LetterCase) -> Vec<u8> {
        let value = u32::from_be_bytes(serial.bytes());
        let digits = match case {
            LetterCase::Upper => format!("{value:08X}"),
            LetterCase::Lower => format!("{value:08x}"),
        };
        let mut replaced = self.original.to_vec();
        replaced[self.first..self.first + HEX_DIGITS].copy_from_slice(digits.as_bytes());
        replaced
    }
}

fn corroborate(spd: Spd<'_>, device: &MemoryDevice<'_>) -> Result<(), IdentityError> {
    let memory_type = match spd.generation() {
        Generation::Ddr3 => 0x18,
        Generation::Ddr4 => 0x1a,
        Generation::Ddr5 => 0x22,
    };
    let part = spd.part_number().trim_ascii();
    let part_matches = !part.is_empty()
        && device
            .part_number()
            .is_some_and(|named| named.trim_ascii() == part);
    let manufacturer_matches = device
        .manufacturer_id()
        .is_none_or(|id| id == spd.manufacturer_id());
    let capacity_matches = device
        .size()
        .bytes()
        .zip(spd.capacity_bytes())
        .is_none_or(|(named, physical)| named == physical);
    if device.memory_type() != memory_type
        || !part_matches
        || !manufacturer_matches
        || !capacity_matches
    {
        return Err(IdentityError::ConflictingMetadata {
            handle: device.handle(),
        });
    }
    Ok(())
}

fn validate_replacements(modules: &[ModuleIdentity<'_>]) -> Result<(), IdentityError> {
    for (index, identity) in modules.iter().enumerate() {
        let module = ModuleIndex(index);
        if identity.original() == identity.replacement {
            return Err(IdentityError::UnchangedSerial { module });
        }
        if identity.replacement.is_missing() {
            return Err(IdentityError::ReservedSerial { module });
        }
        if modules
            .iter()
            .any(|other| other.original() == identity.replacement)
            || modules[..index]
                .iter()
                .any(|other| other.replacement == identity.replacement)
        {
            return Err(IdentityError::SerialCollision { module });
        }
    }
    Ok(())
}

fn reversed(serial: Serial) -> Serial {
    let mut bytes = serial.bytes();
    bytes.reverse();
    Serial::new(bytes)
}

#[cfg(test)]
mod tests {
    //! Serial agreement across table layouts, formatting evidence, inventory
    //! failures, and rejected transform outputs.

    use alloc::{format, vec, vec::Vec};

    use smbios::{ENTRY_BYTES, SmbiosTable, v3_entry};
    use spoof::Seed;
    use x86_64::PhysAddr;

    use super::{Identities, IdentityError, ModuleIdentity, ModuleIndex, validate_replacements};
    use crate::spd::{Serial, Spd};

    const SEED: Seed = Seed::new([7; 16]);
    const ORIGINAL: [u8; 4] = [0x01, 0x23, 0xab, 0xcd];
    const SECOND: [u8; 4] = [0xa1, 0xb2, 0xc3, 0xd4];

    fn spd(serial: [u8; 4]) -> Vec<u8> {
        let mut bytes = vec![0; 512];
        bytes[1] = 0x10;
        bytes[2] = 0x0c;
        bytes[3] = 2;
        bytes[4] = 5;
        bytes[12] = 1;
        bytes[13] = 3;
        bytes[320..322].copy_from_slice(&[0x80, 0x2c]);
        bytes[325..329].copy_from_slice(&serial);
        bytes[329..349].fill(b' ');
        bytes[329..337].copy_from_slice(b"PART-123");
        bytes
    }

    fn device(handle: u16, serial: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0; 0x54];
        bytes[0] = 17;
        bytes[1] = 0x54;
        bytes[2..4].copy_from_slice(&handle.to_le_bytes());
        bytes[0x0c..0x0e].copy_from_slice(&8192_u16.to_le_bytes());
        bytes[0x12] = 0x1a;
        bytes[0x18] = 1;
        bytes[0x1a] = 2;
        bytes[0x2c..0x2e].copy_from_slice(&[0x80, 0x2c]);
        bytes.extend_from_slice(serial);
        bytes.push(0);
        bytes.extend_from_slice(b"PART-123\0\0");
        bytes
    }

    fn table(records: &[Vec<u8>]) -> (SmbiosTable, Vec<u8>) {
        let mut bytes: Vec<_> = records.iter().flatten().copied().collect();
        bytes.extend_from_slice(&[127, 4, 0xff, 0xff, 0, 0]);
        let mut entry = [0; ENTRY_BYTES];
        entry[..5].copy_from_slice(b"_SM3_");
        entry[6] = 0x18;
        entry[7..9].copy_from_slice(&[3, 8]);
        entry[12..16].copy_from_slice(&u32::try_from(bytes.len()).unwrap().to_le_bytes());
        entry[16..24].copy_from_slice(&0x2000_u64.to_le_bytes());
        entry[5] = 0_u8.wrapping_sub(
            entry[..0x18]
                .iter()
                .fold(0_u8, |sum, &n| sum.wrapping_add(n)),
        );
        (v3_entry(&entry, PhysAddr::new(0x1000)).unwrap(), bytes)
    }

    #[test]
    fn one_transform_drives_every_distinct_table_view() {
        let physical = spd(ORIGINAL);
        let identities = Identities::new(&[Spd::parse(&physical).unwrap()], &SEED).unwrap();
        let replacement = identities.modules()[0].replacement().bytes();
        assert_eq!(replacement, spoof::bytes(&ORIGINAL, &SEED));
        for (handle, original, uppercase) in [
            (17, b" 0123ABCD ".as_slice(), true),
            (42, b"0123abcd".as_slice(), false),
        ] {
            let (named, bytes) = table(&[device(handle, original)]);
            let devices = named.memory_devices(&bytes).unwrap();
            let bindings = identities.bind(&devices).unwrap();
            assert_eq!(bindings[0].module().get(), 0);
            assert_eq!(bindings[0].handle(), handle);
            let plan = named
                .memory_serial_edits(&bytes, &[bindings[0].edit()])
                .unwrap();
            let value = u32::from_be_bytes(replacement);
            let expected = if uppercase {
                format!(" {value:08X} ")
            } else {
                format!("{value:08x}")
            };
            assert_eq!(plan.edits()[0].replacement(), expected.as_bytes());
        }
    }

    #[test]
    fn table_order_and_handles_do_not_define_physical_endpoints() {
        let first = spd(ORIGINAL);
        let second = spd(SECOND);
        let identities = Identities::new(
            &[Spd::parse(&first).unwrap(), Spd::parse(&second).unwrap()],
            &SEED,
        )
        .unwrap();
        let (named, bytes) = table(&[device(900, b"A1B2C3D4"), device(12, b"0123ABCD")]);
        let bindings = identities
            .bind(&named.memory_devices(&bytes).unwrap())
            .unwrap();
        assert_eq!(bindings[0].module().get(), 1);
        assert_eq!(bindings[1].module().get(), 0);
    }

    #[test]
    fn missing_and_duplicate_originals_are_rejected_before_binding() {
        assert!(matches!(
            Identities::new(&[], &SEED),
            Err(IdentityError::EmptyInventory)
        ));
        for serial in [[0; 4], [0xff; 4]] {
            let physical = spd(serial);
            assert!(matches!(
                Identities::new(&[Spd::parse(&physical).unwrap()], &SEED),
                Err(IdentityError::MissingSerial { .. })
            ));
        }
        let physical = spd(ORIGINAL);
        let parsed = Spd::parse(&physical).unwrap();
        assert!(matches!(
            Identities::new(&[parsed, parsed], &SEED),
            Err(IdentityError::DuplicateSerial { .. })
        ));
    }

    #[test]
    fn rejected_outputs_include_originals_reserved_values_and_collisions() {
        let first = spd(ORIGINAL);
        let second = spd(SECOND);
        let identity = ModuleIdentity {
            spd: Spd::parse(&first).unwrap(),
            replacement: Serial::new(ORIGINAL),
        };
        assert!(matches!(
            validate_replacements(&[identity]),
            Err(IdentityError::UnchangedSerial { .. })
        ));
        for serial in [[0; 4], [0xff; 4]] {
            let reserved = ModuleIdentity {
                replacement: Serial::new(serial),
                ..identity
            };
            assert!(matches!(
                validate_replacements(&[reserved]),
                Err(IdentityError::ReservedSerial { .. })
            ));
        }
        let another = ModuleIdentity {
            spd: Spd::parse(&second).unwrap(),
            replacement: Serial::new([1, 2, 3, 4]),
        };
        for serial in [SECOND, another.replacement.bytes()] {
            let colliding = ModuleIdentity {
                replacement: Serial::new(serial),
                ..identity
            };
            assert!(matches!(
                validate_replacements(&[colliding, another]),
                Err(IdentityError::SerialCollision { .. })
            ));
        }
    }

    #[test]
    fn unsupported_or_reversed_text_is_not_guessed() {
        let physical = spd(ORIGINAL);
        let identities = Identities::new(&[Spd::parse(&physical).unwrap()], &SEED).unwrap();
        for original in [
            b"01:23:AB:CD".as_slice(),
            b"0123AbCd",
            b"19088743",
            b"CDAB2301",
        ] {
            let (named, bytes) = table(&[device(17, original)]);
            assert!(
                identities
                    .bind(&named.memory_devices(&bytes).unwrap())
                    .is_err()
            );
        }
    }

    #[test]
    fn digit_only_case_needs_consistent_evidence_from_another_module() {
        let digits = spd([0x12, 0x34, 0x56, 0x78]);
        let first = Spd::parse(&digits).unwrap();
        let (named, bytes) = table(&[device(17, b"12345678")]);
        let devices = named.memory_devices(&bytes).unwrap();
        let identities = Identities::new(&[first], &SEED).unwrap();
        assert_eq!(
            identities.bind(&devices),
            Err(IdentityError::AmbiguousFormat { handle: 17 })
        );
        let physical = spd(SECOND);
        let identities = Identities::new(&[first, Spd::parse(&physical).unwrap()], &SEED).unwrap();
        let (named, bytes) = table(&[device(17, b"12345678"), device(18, b"a1b2c3d4")]);
        let bindings = identities
            .bind(&named.memory_devices(&bytes).unwrap())
            .unwrap();
        let plan = named
            .memory_serial_edits(
                &bytes,
                &bindings
                    .iter()
                    .map(super::MemoryBinding::edit)
                    .collect::<Vec<_>>(),
            )
            .unwrap();
        assert!(
            plan.edits()[0]
                .replacement()
                .iter()
                .all(|byte| !byte.is_ascii_uppercase())
        );
    }

    #[test]
    fn palindromic_serial_needs_independent_byte_order_evidence() {
        let palindrome = spd([0x12, 0xab, 0xab, 0x12]);
        let first = Spd::parse(&palindrome).unwrap();
        let identities = Identities::new(&[first], &SEED).unwrap();
        let (named, bytes) = table(&[device(17, b"12ABAB12")]);
        assert_eq!(
            identities.bind(&named.memory_devices(&bytes).unwrap()),
            Err(IdentityError::AmbiguousFormat { handle: 17 })
        );
        let physical = spd(SECOND);
        let identities = Identities::new(&[first, Spd::parse(&physical).unwrap()], &SEED).unwrap();
        let (named, bytes) = table(&[device(17, b"12ABAB12"), device(18, b"A1B2C3D4")]);
        assert!(
            identities
                .bind(&named.memory_devices(&bytes).unwrap())
                .is_ok()
        );
    }

    #[test]
    fn reversed_serial_pairs_do_not_demonstrate_the_board_byte_order() {
        let first = spd(ORIGINAL);
        let second = spd([0xcd, 0xab, 0x23, 0x01]);
        let identities = Identities::new(
            &[Spd::parse(&first).unwrap(), Spd::parse(&second).unwrap()],
            &SEED,
        )
        .unwrap();
        let (named, bytes) = table(&[device(17, b"CDAB2301"), device(18, b"0123ABCD")]);
        assert!(matches!(
            identities.bind(&named.memory_devices(&bytes).unwrap()),
            Err(IdentityError::AmbiguousFormat { .. })
        ));
    }

    #[test]
    fn contradictory_metadata_refuses_an_exact_serial_match() {
        let physical = spd(ORIGINAL);
        let identities = Identities::new(&[Spd::parse(&physical).unwrap()], &SEED).unwrap();
        for at in [0x0d, 0x12, 0x2c, 0x54 + 9] {
            let mut record = device(17, b"0123ABCD");
            record[at] ^= 1;
            let (named, bytes) = table(&[record]);
            assert_eq!(
                identities.bind(&named.memory_devices(&bytes).unwrap()),
                Err(IdentityError::ConflictingMetadata { handle: 17 })
            );
        }
    }

    #[test]
    fn incomplete_and_duplicate_table_inventories_are_rejected() {
        let physical = spd(ORIGINAL);
        let identities = Identities::new(&[Spd::parse(&physical).unwrap()], &SEED).unwrap();
        assert_eq!(
            identities.bind(&[]),
            Err(IdentityError::UnboundModule {
                module: ModuleIndex(0)
            })
        );
        let (named, bytes) = table(&[device(17, b"0123ABCD"), device(18, b"0123ABCD")]);
        assert_eq!(
            identities.bind(&named.memory_devices(&bytes).unwrap()),
            Err(IdentityError::DuplicateBinding { handle: 18 })
        );
    }

    #[test]
    fn seed_changes_are_consistent_without_bus_or_table_keys() {
        let physical = spd(ORIGINAL);
        let spd = Spd::parse(&physical).unwrap();
        let first = Identities::new(&[spd], &SEED).unwrap();
        let same = Identities::new(&[spd], &SEED).unwrap();
        let other = Identities::new(&[spd], &Seed::new([11; 16])).unwrap();
        assert_eq!(
            first.modules()[0].replacement(),
            same.modules()[0].replacement()
        );
        assert_ne!(
            first.modules()[0].replacement(),
            other.modules()[0].replacement()
        );
    }
}
