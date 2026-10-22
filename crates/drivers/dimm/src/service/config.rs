//! Guest configuration whose controller addresses stay separate from hardware.

use svm::permissions::IoRange;
use x86_64::PhysAddr;

use crate::amd::{BaseSource, Engine, Family, MuxSource, Profile};

/// Configuration bits which cannot be forwarded to the owned controller.
pub(super) struct Configuration {
    profile: Profile,
    pub(super) pm: [u8; 256],
    pub(super) pci: [u8; 256],
    pub(super) pm_index: u8,
    pub(super) pci_index: u32,
    pub(super) alias: Option<PhysAddr>,
    pub(super) pending_alias: Option<AliasUpdate>,
    pub(super) alias_generation: u64,
}

impl Configuration {
    pub(super) const fn new(profile: Profile, alias: Option<PhysAddr>) -> Self {
        Self {
            profile,
            pm: [0; 256],
            pci: [0; 256],
            pm_index: 0,
            pci_index: 0,
            alias,
            pending_alias: None,
            alias_generation: 0,
        }
    }

    pub(super) fn pm_mask(&self, offset: u8) -> u8 {
        let mut mask = 0;
        for engine in [Engine::Main, Engine::Auxiliary] {
            match self.profile.base_source(engine) {
                BaseSource::Pm { offset: base } if offset == base => mask |= 0xe1,
                BaseSource::Pm { offset: base } if offset == base + 1 => mask = u8::MAX,
                BaseSource::Decode { .. } if offset == 0 => mask |= 0x10,
                BaseSource::Decode { .. } if offset == 1 => mask = u8::MAX,
                _ => {}
            }
        }
        let mux = self.profile.mux();
        if mux.register(self.pm[0x2f]) == Some(offset) {
            mask |= if mux == MuxSource::Decode { 0x18 } else { 0x06 };
        }
        if mux == MuxSource::Selectable {
            if offset == 0x2f {
                mask |= 1;
            }
            if matches!(offset, 0x2c | 0x2e) {
                mask |= 0x06;
            }
        }
        if self.relocatable_alias() && (ACPI_BASE..ACPI_BASE + 4).contains(&offset) {
            mask = u8::MAX;
        }
        if !self.relocatable_alias() && self.profile.family() != Family::Sb600 && offset == 4 {
            mask |= 2;
        }
        mask
    }

    pub(super) fn pci_mask(&self, offset: u16) -> u8 {
        let mut mask = if offset == PCI_COMMAND { 3 } else { 0 };
        for engine in [Engine::Main, Engine::Auxiliary] {
            if let BaseSource::Pci {
                offset: base,
                enable_offset,
            } = self.profile.base_source(engine)
            {
                if offset == u16::from(base) {
                    mask |= if enable_offset.is_some() { 0xf0 } else { 0xf1 };
                }
                if offset == u16::from(base) + 1 {
                    mask = u8::MAX;
                }
                if enable_offset.is_some_and(|enable| u16::from(enable) == offset) {
                    mask |= 1;
                }
            }
        }
        mask
    }

    pub(super) fn base(&self, engine: Engine) -> Option<u16> {
        if self.pci[usize::from(PCI_COMMAND)] & 1 == 0 {
            return None;
        }
        let source = self.profile.base_source(engine);
        let (word, enable) = match source {
            BaseSource::Pci {
                offset,
                enable_offset,
            } => (
                word(&self.pci, offset),
                enable_offset.map(|at| self.pci[usize::from(at)]),
            ),
            BaseSource::Pm { offset } => (word(&self.pm, offset), None),
            BaseSource::Decode { .. } => (word(&self.pm, 0), None),
        };
        source.decode(word, enable).map(crate::amd::PortBase::get)
    }

    pub(super) fn route(&self) -> u8 {
        let mux = self.profile.mux();
        mux.register(self.pm[0x2f])
            .map_or(0, |at| mux.selected(self.pm[usize::from(at)]))
    }

    pub(super) fn write_pm(&mut self, offset: u8, value: u8) {
        self.pm[usize::from(offset)] = value;
        if self.relocatable_alias() && (ACPI_BASE..ACPI_BASE + 4).contains(&offset) {
            let start = usize::from(ACPI_BASE);
            let bytes = [
                self.pm[start],
                self.pm[start + 1],
                self.pm[start + 2],
                self.pm[start + 3],
            ];
            let base = u32::from_le_bytes(bytes) & ALIAS_MASK;
            let requested =
                (base != 0 && bytes[0] & 1 != 0).then(|| PhysAddr::new(u64::from(base)));
            if requested != self.alias || self.pending_alias.is_some() {
                self.alias_generation = self.alias_generation.wrapping_add(1);
                self.pending_alias = Some(AliasUpdate {
                    base: requested,
                    generation: self.alias_generation,
                });
            }
        }
    }

    pub(super) fn relocatable_alias(&self) -> bool {
        self.profile.family() != Family::Sb600
            && matches!(
                self.profile.base_source(Engine::Main),
                BaseSource::Pm { .. }
            )
    }

    pub(super) fn alias_enabled(&self) -> bool {
        self.pci[usize::from(PCI_COMMAND)] & 2 != 0
            && if self.relocatable_alias() {
                self.pm[usize::from(ACPI_BASE)] & 1 != 0
            } else {
                self.pm[4] & 2 != 0
            }
    }

    /// Every engine position the guest can encode, including crossing operands.
    pub(super) fn ranges(&self) -> impl Iterator<Item = IoRange> + '_ {
        let stride = match self.profile.base_source(Engine::Main) {
            BaseSource::Pci { .. } => 16,
            BaseSource::Pm { .. } => 32,
            BaseSource::Decode { .. } => 256,
        };
        (0..=u16::MAX).step_by(stride).flat_map(move |base| {
            let bytes = if stride == 16 { 16 } else { 32 };
            let primary = IoRange::new(base, bytes);
            let auxiliary = (stride == 256)
                .then(|| base.checked_add(0x20))
                .flatten()
                .and_then(|base| IoRange::new(base, bytes));
            primary.into_iter().chain(auxiliary)
        })
    }
}

/// A complete requested alias state, including disabling its decode.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct AliasUpdate {
    pub(super) base: Option<PhysAddr>,
    pub(super) generation: u64,
}

fn word(bytes: &[u8; 256], offset: u8) -> u16 {
    let at = usize::from(offset);
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

pub(super) const PCI_COMMAND: u16 = 4;
pub(super) const ACPI_BASE: u8 = 0x24;
const ALIAS_MASK: u32 = 0xffff_f000;

#[cfg(test)]
mod tests {
    //! Virtual relocation and immutable permission coverage share one profile.

    use svm::permissions::{IoMap, IoRange, IoWidth};

    use super::*;
    use crate::amd::{AMD_VENDOR, ATI_VENDOR, HUDSON_DEVICE, KERNCZ_DEVICE, SBX00_DEVICE};

    #[test]
    fn every_legal_relocated_engine_is_inside_the_prepared_map() {
        for (vendor, device, revision) in [
            (ATI_VENDOR, SBX00_DEVICE, 0x20),
            (AMD_VENDOR, HUDSON_DEVICE, 0x20),
            (AMD_VENDOR, KERNCZ_DEVICE, 0x51),
        ] {
            let profile = Profile::select(vendor, device, revision).unwrap();
            let mut config = Configuration::new(profile, None);
            config.pci[4] = 3;
            let mut map = IoMap::new();
            for range in config.ranges() {
                map.intercept(range);
            }
            for engine in [Engine::Main, Engine::Auxiliary] {
                for high in 1..=u8::MAX {
                    match profile.base_source(engine) {
                        BaseSource::Pci {
                            offset,
                            enable_offset,
                        } => {
                            config.pci[usize::from(offset)] = 1;
                            config.pci[usize::from(offset) + 1] = high;
                            if let Some(at) = enable_offset {
                                config.pci[usize::from(at)] = 1;
                            }
                        }
                        BaseSource::Pm { offset } => {
                            config.pm[usize::from(offset)] = 1;
                            config.pm[usize::from(offset) + 1] = high;
                        }
                        BaseSource::Decode { .. } => {
                            config.pm[0] = 0x10;
                            config.pm[1] = high;
                        }
                    }
                    let base = config.base(engine).unwrap();
                    assert!(map.intercepts(IoRange::operand(base, IoWidth::Byte)));
                    assert!(map.intercepts(IoRange::operand(base + 15, IoWidth::Dword)));
                    assert!(map.intercepts(IoRange::operand(base - 1, IoWidth::Dword)));
                    if profile.semaphore() {
                        assert!(map.intercepts(IoRange::operand(base + 0x14, IoWidth::Byte)));
                    }
                }
            }
        }
    }

    #[test]
    fn decode_and_mux_changes_are_independent_of_physical_addresses() {
        let profile = Profile::select(AMD_VENDOR, KERNCZ_DEVICE, 0x51).unwrap();
        let mut config = Configuration::new(profile, None);
        config.pci[4] = 3;
        config.pm[0] = 0x10;
        config.pm[1] = 0xb;
        assert_eq!(config.base(Engine::Main), Some(0xb00));
        config.write_pm(1, 0x5a);
        config.write_pm(2, 0x08);
        assert_eq!(config.base(Engine::Main), Some(0x5a00));
        assert_eq!(config.base(Engine::Auxiliary), Some(0x5a20));
        assert_eq!(config.route(), 1);
        config.write_pm(0, 0);
        assert_eq!(config.base(Engine::Main), None);
    }

    #[test]
    fn modern_alias_requires_both_memory_and_pm_decode() {
        let profile = Profile::select(AMD_VENDOR, KERNCZ_DEVICE, 0x51).unwrap();
        let mut config = Configuration::new(profile, None);
        assert_eq!(config.pm_mask(4) & 2, 2);
        config.pci[4] = 3;
        assert!(!config.alias_enabled());
        config.write_pm(4, 2);
        assert!(config.alias_enabled());
        config.pci[4] = 1;
        assert!(!config.alias_enabled());
    }

    #[test]
    fn alias_disable_and_reversed_relocation_publish_the_latest_request() {
        let profile = Profile::select(AMD_VENDOR, HUDSON_DEVICE, 0x20).unwrap();
        let base = PhysAddr::new(0xfed8_0000);
        let mut config = Configuration::new(profile, Some(base));
        assert!(config.relocatable_alias());
        config.pci[4] = 3;
        config.pm[0x24..0x28].copy_from_slice(&0xfed8_0001_u32.to_le_bytes());
        assert!(config.alias_enabled());
        config.write_pm(0x24, 0);
        assert_eq!(config.pending_alias.unwrap().base, None);
        assert!(!config.alias_enabled());
        config.write_pm(0x24, 1);
        assert_eq!(config.pending_alias.unwrap().base, Some(base));
        let generation = config.pending_alias.unwrap().generation;
        config.write_pm(0x26, 0xdc);
        assert_eq!(
            config.pending_alias.unwrap().base,
            Some(PhysAddr::new(0xfedc_0000))
        );
        config.write_pm(0x26, 0xd8);
        assert_eq!(config.pending_alias.unwrap().base, Some(base));
        assert!(config.pending_alias.unwrap().generation > generation);
    }
}
