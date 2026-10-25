//! The Memory Mapped Configuration table: where PCI Express configuration
//! space is mapped.
//!
//! PCI Express replaces the two I/O ports that used to reach configuration
//! space with a plain memory aperture, and this table is the only thing that
//! says where that aperture is. One entry per segment group, each covering a
//! contiguous run of bus numbers. An entry's base addresses bus zero; the
//! parsed aperture starts at its first covered bus instead.
//!
//! The table is absent on a machine with no PCI Express at all, which is why
//! nothing here treats its absence as a failure.

use alloc::vec::Vec;

use log::{info, warn};
use x86_64::PhysAddr;

use crate::{AcpiError, raw::Fields};

/// Offset of the first allocation, after the header and the reserved field that
/// follows it.
const FIRST_ENTRY: usize = 44;

/// Bytes in one allocation.
const ENTRY_BYTES: usize = 16;

/// Bytes of configuration space one bus occupies: thirty-two devices of eight
/// functions each, four kilobytes apiece.
const BUS_BYTES: u64 = 32 * 8 * 4096;

/// Every configuration space aperture firmware described.
#[derive(Debug)]
pub struct Mcfg {
    spaces: Vec<ConfigSpace>,
}

impl Mcfg {
    /// The apertures, in the order firmware listed them.
    #[must_use]
    pub fn spaces(&self) -> &[ConfigSpace] {
        &self.spaces
    }

    /// Logs every aperture.
    pub fn describe(&self, who: &str) {
        for space in &self.spaces {
            info!(
                "{who}: mcfg segment {} buses {}..={} at {:#x}, {:#x} bytes",
                space.segment,
                space.first_bus,
                space.last_bus,
                space.base,
                space.bytes(),
            );
        }
    }

    /// Parses the table.
    ///
    /// A ragged tail is tolerated: firmware whose length field does not land on
    /// an allocation boundary exists, and the entries before the remainder are
    /// still sound. So is an entry whose bus range runs backwards, which
    /// describes nothing and is dropped rather than turned into an aperture of
    /// nonsensical size. Both are logged.
    ///
    /// # Errors
    ///
    /// [`AcpiError::Truncated`] if an allocation runs past the end of the
    /// table, or [`AcpiError::BadAddress`] if one names a base this processor
    /// cannot form.
    pub(crate) fn parse(table: &Fields<'_>) -> Result<Self, AcpiError> {
        let listed = table.size().saturating_sub(FIRST_ENTRY);
        if !listed.is_multiple_of(ENTRY_BYTES) {
            warn!(
                "acpi: the mcfg at {:#x} ends {} bytes into an allocation; ignoring the remainder",
                table.at(),
                listed % ENTRY_BYTES,
            );
        }
        let mut spaces = Vec::new();
        for index in 0..listed / ENTRY_BYTES {
            // Base address, segment group, first and last bus, four reserved
            // bytes.
            let entry = table.nested(FIRST_ENTRY + index * ENTRY_BYTES, ENTRY_BYTES)?;
            let mut space = ConfigSpace {
                base: crate::address(entry.u64(0)?)?,
                segment: entry.u16(8)?,
                first_bus: entry.u8(10)?,
                last_bus: entry.u8(11)?,
            };
            if space.last_bus < space.first_bus {
                warn!(
                    "acpi: ignoring mcfg segment {} at {:#x}, whose bus range {}..={} is empty",
                    space.segment, space.base, space.first_bus, space.last_bus,
                );
                continue;
            }
            // MCFG bases address bus zero even when the allocation starts at
            // another bus. Consumers map only the covered range. The parsed
            // physical base plus at most 255 bus strides cannot overflow u64.
            space.base =
                crate::address(space.base.as_u64() + u64::from(space.first_bus) * BUS_BYTES)?;
            spaces.push(space);
        }
        Ok(Self { spaces })
    }
}

/// One segment group's configuration space aperture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfigSpace {
    base: PhysAddr,
    segment: u16,
    first_bus: u8,
    last_bus: u8,
}

impl ConfigSpace {
    /// Physical address the aperture starts at, which is the configuration
    /// space of function zero of device zero on [`ConfigSpace::first_bus`].
    /// The MCFG entry's bus-zero base has already been adjusted.
    #[must_use]
    pub const fn base(&self) -> PhysAddr {
        self.base
    }

    /// The PCI segment group this aperture serves.
    #[must_use]
    pub const fn segment(&self) -> u16 {
        self.segment
    }

    /// Lowest bus number the aperture covers.
    #[must_use]
    pub const fn first_bus(&self) -> u8 {
        self.first_bus
    }

    /// Highest bus number the aperture covers.
    #[must_use]
    pub const fn last_bus(&self) -> u8 {
        self.last_bus
    }

    /// Bytes the aperture occupies, which is what has to be mapped to reach all
    /// of it.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        (u64::from(self.last_bus) - u64::from(self.first_bus) + 1) * BUS_BYTES
    }
}

#[cfg(test)]
mod tests {
    //! MCFG bus-zero bases become bounded, first-bus-relative apertures.

    use super::{BUS_BYTES, ENTRY_BYTES, FIRST_ENTRY, Mcfg};
    use crate::{AcpiError, raw::Fields};

    const BASE: u64 = 0xE000_0000;

    fn allocation(base: u64, first: u8, last: u8) -> Result<Mcfg, AcpiError> {
        let mut table = [0; FIRST_ENTRY + ENTRY_BYTES];
        let entry = &mut table[FIRST_ENTRY..];
        entry[..8].copy_from_slice(&base.to_le_bytes());
        entry[8..10].copy_from_slice(&1_u16.to_le_bytes());
        entry[10] = first;
        entry[11] = last;
        Mcfg::parse(&Fields::new(0, &table))
    }

    #[test]
    fn a_zero_start_preserves_the_firmware_base() {
        let table = allocation(BASE, 0, 255).unwrap();
        let space = &table.spaces()[0];
        assert_eq!(space.base().as_u64(), BASE);
        assert_eq!(space.bytes(), 256 * BUS_BYTES);
    }

    #[test]
    fn a_nonzero_start_maps_only_the_covered_buses() {
        let table = allocation(BASE, 0x80, 0x8F).unwrap();
        let space = &table.spaces()[0];
        assert_eq!(space.base().as_u64(), 0xE800_0000);
        assert_eq!(space.bytes(), 16 * BUS_BYTES);
        assert_eq!(space.segment(), 1);
        assert_eq!((space.first_bus(), space.last_bus()), (0x80, 0x8F));
    }

    #[test]
    fn the_last_bus_still_has_one_megabyte() {
        let table = allocation(BASE, 255, 255).unwrap();
        let space = &table.spaces()[0];
        assert_eq!(space.base().as_u64(), BASE + 255 * BUS_BYTES);
        assert_eq!(space.bytes(), BUS_BYTES);
    }

    #[test]
    fn a_first_bus_beyond_physical_address_space_is_rejected() {
        let limit = 1_u64 << 52;
        assert!(matches!(
            allocation(limit - BUS_BYTES, 1, 1),
            Err(AcpiError::BadAddress { value }) if value == limit
        ));
        assert!(matches!(
            allocation(u64::MAX, 1, 1),
            Err(AcpiError::BadAddress { .. })
        ));
    }

    #[test]
    fn a_backwards_bus_range_is_left_out() {
        assert!(allocation(BASE, 2, 1).unwrap().spaces().is_empty());
    }
}
