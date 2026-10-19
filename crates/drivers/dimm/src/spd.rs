//! JEDEC DDR3, DDR4 and DDR5 identity layouts and serial-byte overlays.
//!
//! A snapshot identifies a module; native controller reads remain the source
//! of runtime data. The overlay carries only the live serial and DDR3 coverage
//! selector needed to adjust an observed byte without hiding checksum errors.

use bitfield_struct::bitfield;
use crc::{CRC_16_XMODEM, Crc};
use thiserror::Error;

/// The four bytes stored in the module's JEDEC serial field, in SPD order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Serial([u8; SERIAL_BYTES]);

impl Serial {
    /// A serial from its native SPD bytes.
    #[must_use]
    pub const fn new(bytes: [u8; SERIAL_BYTES]) -> Self {
        Self(bytes)
    }

    /// The serial's bytes, in ascending SPD address order.
    #[must_use]
    pub const fn bytes(self) -> [u8; SERIAL_BYTES] {
        self.0
    }

    /// Whether every byte carries an absent or erased identity value.
    #[must_use]
    pub fn is_missing(self) -> bool {
        self.0 == [0; SERIAL_BYTES] || self.0 == [u8::MAX; SERIAL_BYTES]
    }
}

/// The generation of an SPD NVM image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generation {
    /// DDR3's 256-byte SPD EEPROM.
    Ddr3,
    /// DDR4's 512-byte EE1004 SPD EEPROM.
    Ddr4,
    /// DDR5's 1024-byte SPD5118 NVM.
    Ddr5,
}

impl Generation {
    /// The memory-type discriminator stored in SPD NVM byte two.
    #[must_use]
    pub const fn memory_type(self) -> u8 {
        match self {
            Self::Ddr3 => 0x0b,
            Self::Ddr4 => 0x0c,
            Self::Ddr5 => 0x12,
        }
    }

    /// The absolute offset of the first serial byte.
    #[must_use]
    pub const fn serial_offset(self) -> usize {
        match self {
            Self::Ddr3 => 122,
            Self::Ddr4 => 325,
            Self::Ddr5 => 517,
        }
    }

    /// The full size of this generation's SPD NVM.
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::Ddr3 => 256,
            Self::Ddr4 => 512,
            Self::Ddr5 => 1024,
        }
    }

    /// The module manufacturer identifier and part-number field layout.
    const fn manufacturing(self) -> (usize, usize, usize) {
        match self {
            Self::Ddr3 => (117, 128, 18),
            Self::Ddr4 => (320, 329, 20),
            Self::Ddr5 => (512, 521, 30),
        }
    }
}

/// A full SPD NVM snapshot whose generation and encoding level are understood.
///
/// Parsing validates the identity layout, not every timing or module-specific
/// field. Invalid original CRCs remain inspectable and are never repaired.
#[derive(Clone, Copy, Debug)]
pub struct Spd<'a> {
    bytes: &'a [u8],
    generation: Generation,
}

impl<'a> Spd<'a> {
    /// Parses a snapshot of the physical NVM address space.
    ///
    /// DDR5 hub registers are a different address space and must not be passed
    /// as SPD bytes. Encoding level one retains the documented identity layout;
    /// additions within that level do not reinterpret existing bytes.
    ///
    /// # Errors
    ///
    /// Returns [`SpdError`] for a short snapshot, unsupported memory type or
    /// unsupported base encoding level.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, SpdError> {
        let memory_type = bytes.get(MEMORY_TYPE).copied().ok_or(SpdError::Truncated)?;
        let generation = match memory_type {
            0x0b => Generation::Ddr3,
            0x0c => Generation::Ddr4,
            0x12 => Generation::Ddr5,
            _ => return Err(SpdError::MemoryType(memory_type)),
        };
        let bytes = bytes.get(..generation.bytes()).ok_or(SpdError::Truncated)?;
        if Revision::from_bits(bytes[REVISION]).encoding() != ENCODING_LEVEL {
            return Err(SpdError::Revision(bytes[REVISION]));
        }
        Ok(Self { bytes, generation })
    }

    /// The NVM's memory generation.
    #[must_use]
    pub const fn generation(self) -> Generation {
        self.generation
    }

    /// The native serial in ascending SPD byte order.
    #[must_use]
    pub fn serial(self) -> Serial {
        let at = self.generation.serial_offset();
        Serial::new(core::array::from_fn(|lane| self.bytes[at + lane]))
    }

    /// The two raw JEP106 manufacturer bytes, least significant byte first.
    #[must_use]
    pub fn manufacturer_id(self) -> u16 {
        let (at, _, _) = self.generation.manufacturing();
        u16::from_le_bytes([self.bytes[at], self.bytes[at + 1]])
    }

    /// The native fixed-width ASCII module part number, including its padding.
    #[must_use]
    pub fn part_number(self) -> &'a [u8] {
        let (_, at, len) = self.generation.manufacturing();
        &self.bytes[at..at + len]
    }

    /// Usable DRAM capacity, excluding ECC and parity storage.
    ///
    /// Returns `None` for reserved or inconsistent organization encodings or an
    /// unsupported DDR5 module-information encoding level.
    #[must_use]
    pub fn capacity_bytes(self) -> Option<u64> {
        capacity(self.bytes, self.generation)
    }

    /// Whether the base SPD CRC matches the physical covered bytes.
    ///
    /// This checks the generation's base CRC only. DDR4 module-specific CRCs
    /// and optional extension checksums are outside this identity parser.
    #[must_use]
    pub fn base_crc_valid(self) -> bool {
        let (covered, at) = match self.generation {
            Generation::Ddr3 => (ddr3_coverage(self.bytes[HEADER]), DDR3_CRC),
            Generation::Ddr4 => (DDR3_CRC, DDR3_CRC),
            Generation::Ddr5 => (DDR5_CRC, DDR5_CRC),
        };
        CRC.checksum(&self.bytes[..covered])
            == u16::from_le_bytes([self.bytes[at], self.bytes[at + 1]])
    }
}

/// A boot-bound replacement applied to observed physical SPD bytes.
#[derive(Clone, Copy, Debug)]
pub struct Overlay {
    generation: Generation,
    physical: Serial,
    replacement: Serial,
    header: u8,
    crc_delta: [u8; 2],
}

impl Overlay {
    /// Binds the replacement to the original serial and CRC coverage context.
    ///
    /// The caller validates replacement uniqueness and its SMBIOS presentation
    /// before publishing the overlay.
    #[must_use]
    pub fn new(spd: Spd<'_>, replacement: Serial) -> Self {
        let mut overlay = Self {
            generation: spd.generation,
            physical: spd.serial(),
            replacement,
            header: spd.bytes[HEADER],
            crc_delta: [0; 2],
        };
        overlay.update_delta();
        overlay
    }

    /// The identity returned for this module throughout the boot.
    #[must_use]
    pub const fn replacement(self) -> Serial {
        self.replacement
    }

    /// Substitutes an absolute NVM byte with proven physical provenance.
    ///
    /// The native byte is retained outside the serial and affected DDR3 CRC.
    /// Controller registers, block counts and packet PEC are not NVM bytes.
    #[must_use]
    pub fn read_byte(self, offset: usize, physical: u8) -> u8 {
        if let Some(lane) = offset.checked_sub(self.generation.serial_offset())
            && let Some(&replacement) = self.replacement.0.get(lane)
        {
            return replacement;
        }
        if self.generation == Generation::Ddr3
            && let Some(lane) = offset.checked_sub(DDR3_CRC)
            && let Some(&delta) = self.crc_delta.get(lane)
        {
            return physical ^ delta;
        }
        physical
    }

    /// Applies substitution to a fragment of a native NVM read.
    ///
    /// An overflowing absolute offset leaves the remaining bytes untouched.
    pub fn read(self, offset: usize, bytes: &mut [u8]) {
        for (lane, byte) in bytes.iter_mut().enumerate() {
            let Some(at) = offset.checked_add(lane) else {
                break;
            };
            *byte = self.read_byte(at, *byte);
        }
    }

    /// Records bytes proven to have become resident in physical SPD NVM.
    ///
    /// A bus acknowledgement alone is insufficient: write protection, partial
    /// programming and write-cycle errors must be resolved by the caller.
    /// Serial writes change checksum context but never the bound replacement.
    pub fn observe_write(&mut self, offset: usize, bytes: &[u8]) {
        for (lane, &byte) in bytes.iter().enumerate() {
            let Some(at) = offset.checked_add(lane) else {
                break;
            };
            if at == HEADER {
                self.header = byte;
            }
            if let Some(serial_lane) = at.checked_sub(self.generation.serial_offset())
                && let Some(physical) = self.physical.0.get_mut(serial_lane)
            {
                *physical = byte;
            }
        }
        self.update_delta();
    }

    /// Recomputes only the difference introduced into covered serial bytes.
    fn update_delta(&mut self) {
        self.crc_delta =
            if self.generation == Generation::Ddr3 && ddr3_coverage(self.header) == DDR3_CRC {
                let delta: [u8; SERIAL_BYTES] =
                    core::array::from_fn(|lane| self.physical.0[lane] ^ self.replacement.0[lane]);
                // The serial is the final four covered bytes. Leading zero delta
                // bytes leave the zero-initialized CRC unchanged.
                CRC.checksum(&delta).to_le_bytes()
            } else {
                [0; 2]
            };
    }
}

/// Why a snapshot cannot be interpreted as a supported SPD identity layout.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum SpdError {
    /// The snapshot does not contain the generation's full NVM.
    #[error("the SPD NVM snapshot is truncated")]
    Truncated,
    /// NVM byte two identifies another memory generation.
    #[error("unsupported SPD memory type {0:#x}")]
    MemoryType(u8),
    /// The base encoding level does not retain the supported field meanings.
    #[error("unsupported SPD base revision {0:#x}")]
    Revision(u8),
}

/// The DDR3 covered region, selected by NVM byte zero.
fn ddr3_coverage(header: u8) -> usize {
    if Ddr3Header::from_bits(header).short_crc() {
        DDR3_SHORT_COVERAGE
    } else {
        DDR3_CRC
    }
}

/// Computes capacity from the generation's explicit organization encodings.
fn capacity(bytes: &[u8], generation: Generation) -> Option<u64> {
    match generation {
        Generation::Ddr3 => {
            let density = Density::from_bits(bytes[DENSITY]).code();
            if density > DDR3_MAX_DENSITY {
                return None;
            }
            let organization = Organization::from_bits(bytes[DDR3_ORGANIZATION]);
            let ranks = match organization.ranks() {
                code @ 0..=3 => u64::from(code) + 1,
                4 => 8,
                _ => return None,
            };
            let rank = legacy_rank_bytes(
                FIRST_DENSITY_MIBITS << density,
                Bus::from_bits(bytes[DDR3_BUS]).width(),
                organization.width(),
            )?;
            rank.checked_mul(ranks)
        }
        Generation::Ddr4 => ddr4_capacity(bytes),
        Generation::Ddr5 => ddr5_capacity(bytes),
    }
}

/// Capacity of DDR4 package ranks, including mixed density and 3DS stacks.
fn ddr4_capacity(bytes: &[u8]) -> Option<u64> {
    let density = Density::from_bits(bytes[DENSITY]).code();
    let primary = ddr4_density(density)?;
    let organization = Organization::from_bits(bytes[DDR4_ORGANIZATION]);
    let bus = Bus::from_bits(bytes[DDR4_BUS]).width();
    let primary_rank = legacy_rank_bytes(primary, bus, organization.width())?
        .checked_mul(ddr4_logical_ranks(bytes[DDR4_PRIMARY_PACKAGE])?)?;
    let ranks = u64::from(organization.ranks()) + 1;
    if !organization.asymmetric() {
        return primary_rank.checked_mul(ranks);
    }
    let secondary = Ddr4Package::from_bits(bytes[DDR4_SECONDARY_PACKAGE]);
    let ratio = usize::from(secondary.ratio());
    if ratio == RESERVED_DDR4_RATIO || ranks < 2 {
        return None;
    }
    let position = DDR4_DENSITIES.iter().position(|&value| value == primary)?;
    let secondary_density = *DDR4_DENSITIES.get(position.checked_sub(ratio)?)?;
    let secondary_rank = legacy_rank_bytes(secondary_density, bus, organization.width())?
        .checked_mul(ddr4_logical_ranks(bytes[DDR4_SECONDARY_PACKAGE])?)?;
    primary_rank
        .checked_mul(ranks.div_ceil(2))?
        .checked_add(secondary_rank.checked_mul(ranks / 2)?)
}

/// Capacity of the independently described even and odd DDR5 package ranks.
fn ddr5_capacity(bytes: &[u8]) -> Option<u64> {
    if Revision::from_bits(bytes[DDR5_MODULE_REVISION]).encoding() != ENCODING_LEVEL {
        return None;
    }
    let organization = Organization::from_bits(bytes[DDR5_ORGANIZATION]);
    let bus = Bus::from_bits(bytes[DDR5_BUS]);
    if bus.channels() > MAX_WIDTH_CODE {
        return None;
    }
    let primary = ddr5_rank_bytes(
        bytes[DDR5_PRIMARY_PACKAGE],
        bytes[DDR5_PRIMARY_WIDTH],
        bus.width(),
    )?;
    let ranks = u64::from(organization.ranks()) + 1;
    let capacity = if organization.asymmetric() {
        if ranks < 2 || bytes[DDR5_PRIMARY_WIDTH] != bytes[DDR5_SECONDARY_WIDTH] {
            return None;
        }
        let secondary = ddr5_rank_bytes(
            bytes[DDR5_SECONDARY_PACKAGE],
            bytes[DDR5_SECONDARY_WIDTH],
            bus.width(),
        )?;
        primary
            .checked_mul(ranks.div_ceil(2))?
            .checked_add(secondary.checked_mul(ranks / 2)?)?
    } else {
        primary.checked_mul(ranks)?
    };
    capacity.checked_mul(1 << bus.channels())
}

/// The JEDEC DDR4 density code, including the non-power-of-two additions.
fn ddr4_density(code: u8) -> Option<u64> {
    match code {
        0..=7 => Some(FIRST_DENSITY_MIBITS << code),
        8 => Some(12 * MIBITS_PER_GIBIT),
        9 => Some(24 * MIBITS_PER_GIBIT),
        _ => None,
    }
}

/// Logical ranks in one DDR4 package rank; multi-load stacks count once.
fn ddr4_logical_ranks(package: u8) -> Option<u64> {
    let package = Ddr4Package::from_bits(package);
    match (package.stacked(), package.loading()) {
        (false, 0) if package.dies() == 0 => Some(1),
        (true, MULTI_LOAD) => Some(1),
        (true, SINGLE_LOAD) => Some(u64::from(package.dies()) + 1),
        _ => None,
    }
}

/// Capacity of one DDR5 package rank on one sub-channel.
fn ddr5_rank_bytes(package: u8, width: u8, bus: u8) -> Option<u64> {
    let package = Ddr5Package::from_bits(package);
    let density = *DDR5_DENSITIES.get(usize::from(package.density()).checked_sub(1)?)?;
    let dies = match package.dies() {
        0 => 1,
        1 | 2 => 2,
        code @ 3..=5 => 1 << (code - 1),
        _ => return None,
    };
    legacy_rank_bytes(
        density * MIBITS_PER_GIBIT,
        bus,
        Ddr5Width::from_bits(width).width(),
    )?
    .checked_mul(dies)
}

/// Bytes in a rank, excluding ECC and parity lanes.
fn legacy_rank_bytes(density_mibits: u64, bus: u8, width: u8) -> Option<u64> {
    if bus > MAX_WIDTH_CODE || width > MAX_WIDTH_CODE {
        return None;
    }
    let bus_bits = MIN_BUS_BITS << bus;
    let device_bits = MIN_DEVICE_BITS << width;
    if bus_bits < device_bits {
        return None;
    }
    Some(density_mibits * BYTES_PER_MIBIT * bus_bits / device_bits)
}

#[bitfield(u8)]
struct Revision {
    #[bits(4)]
    _additions: u8,
    #[bits(4)]
    encoding: u8,
}

#[bitfield(u8)]
struct Ddr3Header {
    #[bits(7)]
    _size: u8,
    short_crc: bool,
}

#[bitfield(u8)]
struct Density {
    #[bits(4)]
    code: u8,
    #[bits(4)]
    _banks: u8,
}

#[bitfield(u8)]
struct Organization {
    #[bits(3)]
    width: u8,
    #[bits(3)]
    ranks: u8,
    asymmetric: bool,
    _reserved: bool,
}

#[bitfield(u8)]
struct Bus {
    #[bits(3)]
    width: u8,
    #[bits(2)]
    _extension: u8,
    #[bits(3)]
    channels: u8,
}

#[bitfield(u8)]
struct Ddr4Package {
    #[bits(2)]
    loading: u8,
    #[bits(2)]
    ratio: u8,
    #[bits(3)]
    dies: u8,
    stacked: bool,
}

#[bitfield(u8)]
struct Ddr5Package {
    #[bits(5)]
    density: u8,
    #[bits(3)]
    dies: u8,
}

#[bitfield(u8)]
struct Ddr5Width {
    #[bits(5)]
    _reserved: u8,
    #[bits(3)]
    width: u8,
}

const SERIAL_BYTES: usize = 4;
const HEADER: usize = 0;
const REVISION: usize = 1;
const MEMORY_TYPE: usize = 2;
const DENSITY: usize = 4;
const ENCODING_LEVEL: u8 = 1;
const DDR3_CRC: usize = 126;
const DDR3_SHORT_COVERAGE: usize = 117;
const DDR5_CRC: usize = 510;
const DDR3_ORGANIZATION: usize = 7;
const DDR3_BUS: usize = 8;
const DDR3_MAX_DENSITY: u8 = 6;
const DDR4_PRIMARY_PACKAGE: usize = 6;
const DDR4_SECONDARY_PACKAGE: usize = 10;
const DDR4_ORGANIZATION: usize = 12;
const DDR4_BUS: usize = 13;
const DDR5_PRIMARY_PACKAGE: usize = 4;
const DDR5_PRIMARY_WIDTH: usize = 6;
const DDR5_SECONDARY_PACKAGE: usize = 8;
const DDR5_SECONDARY_WIDTH: usize = 10;
const DDR5_MODULE_REVISION: usize = 192;
const DDR5_ORGANIZATION: usize = 234;
const DDR5_BUS: usize = 235;
const MAX_WIDTH_CODE: u8 = 3;
const RESERVED_DDR4_RATIO: usize = 3;
const MULTI_LOAD: u8 = 1;
const SINGLE_LOAD: u8 = 2;
const FIRST_DENSITY_MIBITS: u64 = 256;
const MIBITS_PER_GIBIT: u64 = 1024;
const BYTES_PER_MIBIT: u64 = (1 << 20) / 8;
const MIN_BUS_BITS: u64 = 8;
const MIN_DEVICE_BITS: u64 = 4;
const DDR4_DENSITIES: [u64; 10] = [
    256, 512, 1024, 2048, 4096, 8192, 12_288, 16_384, 24_576, 32_768,
];
const DDR5_DENSITIES: [u64; 8] = [4, 8, 12, 16, 24, 32, 48, 64];
const CRC: Crc<u16> = Crc::<u16>::new(&CRC_16_XMODEM);

#[cfg(test)]
mod tests;
