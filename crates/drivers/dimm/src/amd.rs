//! Revision-dependent AMD `SMBus` configuration layouts.
//!
//! These descriptions follow the PCI identities and revision transitions used
//! by the PIIX4-compatible AMD host controllers. Discovering a base neither
//! enables a disabled controller nor establishes exclusive bus ownership.

use bitfield_struct::bitfield;

/// The ATI vendor identifier used by the SB600/SB700/SB800 controllers.
pub const ATI_VENDOR: u16 = 0x1002;
/// The AMD vendor identifier used by Hudson and `KernCZ` controllers.
pub const AMD_VENDOR: u16 = 0x1022;
/// The PCI device identifier shared by the SB600/SB700/SB800 controllers.
pub const SBX00_DEVICE: u16 = 0x4385;
/// The PCI device identifier of Hudson/Bolton controllers.
pub const HUDSON_DEVICE: u16 = 0x780b;
/// The PCI device identifier of `KernCZ` and compatible controllers.
pub const KERNCZ_DEVICE: u16 = 0x790b;
/// The PM register selector port; its following port carries data.
pub const PM_INDEX_PORT: u16 = 0xcd6;
/// The physical base of the FCH PM register alias.
pub const PM_MMIO_BASE: u64 = 0xfed8_0300;

/// One physical host engine, before any main-engine bus mux.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    /// The main engine, with a bus mux on SB800 and newer controllers.
    Main,
    /// The auxiliary engine, which must not be indiscriminately SPD-probed.
    Auxiliary,
}

/// The AMD silicon family controlling the configuration layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// SB600/SB700 generation, whose bases are in PCI configuration space.
    Sb600,
    /// SB800 generation, whose bases and bus mux are in PM registers.
    Sb800,
    /// Hudson/Bolton generation.
    Hudson,
    /// `KernCZ` and descendants retaining its PCI identifier.
    Kerncz,
}

/// The PM configuration access mechanism preferred for this revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PmAccess {
    /// Indexed byte access through the PM selector/data ports.
    Ports,
    /// The FCH PM MMIO alias; indexed ports may have been disabled.
    Mmio,
}

/// Where the engine's base and enable state are encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BaseSource {
    /// A PCI base word; the main engine's enable bit is in a separate byte.
    Pci {
        /// PCI configuration offset of the base word.
        offset: u8,
        /// Separate enable-byte offset, or `None` for bit zero of the word.
        enable_offset: Option<u8>,
    },
    /// An aligned base word in PM space, with enable in bit zero.
    Pm {
        /// PM offset of the low byte of the base word.
        offset: u8,
    },
    /// PM decode-enable word: enable at bit four and base in the high byte.
    Decode {
        /// Whether this engine lives at the auxiliary offset from that base.
        auxiliary: bool,
    },
}

impl BaseSource {
    /// Decodes a native register value without changing the hardware.
    ///
    /// `enable` is the separately read PCI enable byte, if one is required.
    /// Disabled and uninitialized bases return `None`.
    #[must_use]
    pub fn decode(self, word: u16, enable: Option<u8>) -> Option<PortBase> {
        let base = match self {
            Self::Pci { enable_offset, .. } => {
                let enabled = if enable_offset.is_some() {
                    LegacyEnable::from_bits(enable?).enabled()
                } else {
                    LegacyBase::from_bits(word).enabled()
                };
                if !enabled {
                    return None;
                }
                word & PCI_BASE_MASK
            }
            Self::Pm { .. } => {
                if !LegacyBase::from_bits(word).enabled() {
                    return None;
                }
                word & PM_BASE_MASK
            }
            Self::Decode { auxiliary } => {
                let decoded = DecodeBase::from_bits(word);
                if !decoded.enabled() || decoded.high() == 0 {
                    return None;
                }
                (u16::from(decoded.high()) << 8) + if auxiliary { AUXILIARY_OFFSET } else { 0 }
            }
        };
        (base != 0).then_some(PortBase(base))
    }
}

/// An enabled host engine's aligned I/O base.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortBase(u16);

impl PortBase {
    /// The first port of the host engine's register block.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

/// How the main engine selects its bus segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MuxSource {
    /// The controller has one main bus segment.
    None,
    /// PM register 2Fh bit zero selects between PM 2Ch and 2Eh.
    Selectable,
    /// The selector is bits 2:1 of PM register 2Eh.
    Legacy,
    /// The selector is bits 4:3 of PM register 02h.
    Decode,
}

impl MuxSource {
    /// Resolves the selector register using a native PM 2Fh value.
    #[must_use]
    pub const fn register(self, selection: u8) -> Option<u8> {
        match self {
            Self::None => None,
            Self::Selectable if selection & MUX_ALTERNATE != 0 => Some(PM_MUX_ALTERNATE),
            Self::Selectable => Some(PM_MAIN_BASE),
            Self::Legacy => Some(PM_MUX_ALTERNATE),
            Self::Decode => Some(PM_MUX_DECODE),
        }
    }

    /// The selected bus index from the native selector register.
    #[must_use]
    pub fn selected(self, value: u8) -> u8 {
        match self {
            Self::None => 0,
            Self::Selectable | Self::Legacy => LegacyMux::from_bits(value).port(),
            Self::Decode => DecodeMux::from_bits(value).port(),
        }
    }

    /// Replaces only the selector bits, preserving every unrelated bit.
    ///
    /// Returns `None` for a selector which does not fit. The caller must also
    /// check the profile's implemented bus count before accessing that bus.
    #[must_use]
    pub fn replace(self, value: u8, port: u8) -> Option<u8> {
        if port >= MAX_MUX_PORTS {
            return None;
        }
        match self {
            Self::None => (port == 0).then_some(value),
            Self::Selectable | Self::Legacy => {
                Some(LegacyMux::from_bits(value).with_port(port).into_bits())
            }
            Self::Decode => Some(DecodeMux::from_bits(value).with_port(port).into_bits()),
        }
    }
}

/// The configuration policy selected from a controller's PCI identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    family: Family,
    revision: u8,
}

impl Profile {
    /// Selects the AMD compatibility family; unknown identities return `None`.
    #[must_use]
    pub const fn select(vendor: u16, device: u16, revision: u8) -> Option<Self> {
        let family = match (vendor, device) {
            (ATI_VENDOR, SBX00_DEVICE) if revision < SB800_REVISION => Family::Sb600,
            (ATI_VENDOR, SBX00_DEVICE) => Family::Sb800,
            (AMD_VENDOR, HUDSON_DEVICE) => Family::Hudson,
            (AMD_VENDOR, KERNCZ_DEVICE) => Family::Kerncz,
            _ => return None,
        };
        Some(Self { family, revision })
    }

    /// The selected chipset family.
    #[must_use]
    pub const fn family(self) -> Family {
        self.family
    }

    /// The controller's PCI revision.
    #[must_use]
    pub const fn revision(self) -> u8 {
        self.revision
    }

    /// The configuration registers required to discover an engine.
    #[must_use]
    pub const fn base_source(self, engine: Engine) -> BaseSource {
        let auxiliary = matches!(engine, Engine::Auxiliary);
        match self.family {
            Family::Sb600 => BaseSource::Pci {
                offset: if auxiliary {
                    PCI_AUX_BASE
                } else {
                    PCI_MAIN_BASE
                },
                enable_offset: if auxiliary {
                    None
                } else {
                    Some(PCI_HOST_ENABLE)
                },
            },
            Family::Hudson if self.revision >= HUDSON_DECODE_REVISION => {
                BaseSource::Decode { auxiliary }
            }
            Family::Kerncz if self.revision >= KERNCZ_DECODE_REVISION => {
                BaseSource::Decode { auxiliary }
            }
            _ => BaseSource::Pm {
                offset: if auxiliary { PM_AUX_BASE } else { PM_MAIN_BASE },
            },
        }
    }

    /// The preferred PM access mechanism, if the family uses PM registers.
    #[must_use]
    pub const fn pm_access(self) -> Option<PmAccess> {
        match self.family {
            Family::Sb600 => None,
            Family::Kerncz if self.revision >= KERNCZ_MMIO_REVISION => Some(PmAccess::Mmio),
            _ => Some(PmAccess::Ports),
        }
    }

    /// The main engine's bus selector layout.
    #[must_use]
    pub const fn mux(self) -> MuxSource {
        match self.family {
            Family::Sb600 => MuxSource::None,
            Family::Sb800 => MuxSource::Selectable,
            Family::Hudson if self.revision < HUDSON_DECODE_MUX_REVISION => MuxSource::Legacy,
            Family::Hudson | Family::Kerncz => MuxSource::Decode,
        }
    }

    /// The number of implemented main-engine bus selectors.
    #[must_use]
    pub const fn buses(self) -> u8 {
        match self.mux() {
            MuxSource::None => 1,
            MuxSource::Selectable | MuxSource::Legacy => MAX_MUX_PORTS,
            MuxSource::Decode => 2,
        }
    }

    /// Whether main-engine access uses the native `SMBus` ownership semaphore.
    #[must_use]
    pub const fn semaphore(self) -> bool {
        !matches!(self.family, Family::Sb600)
    }

    /// Whether an active IMC requires mailbox coordination for block transfers.
    ///
    /// `lpc_control` is PCI 00:14.3 register 40h, read by the caller. A false
    /// result says nothing about other firmware or external bus owners.
    #[must_use]
    pub fn notify_imc(self, lpc_control: u8) -> bool {
        matches!(self.family, Family::Kerncz) && ImcControl::from_bits(lpc_control).active()
    }
}

#[bitfield(u8)]
struct LegacyEnable {
    enabled: bool,
    #[bits(7)]
    _reserved: u8,
}

#[bitfield(u16)]
struct LegacyBase {
    enabled: bool,
    #[bits(15)]
    _other: u16,
}

#[bitfield(u16)]
struct DecodeBase {
    #[bits(4)]
    _low: u8,
    enabled: bool,
    #[bits(3)]
    _middle: u8,
    high: u8,
}

#[bitfield(u8)]
struct LegacyMux {
    #[bits(1)]
    _low: u8,
    #[bits(2)]
    port: u8,
    #[bits(5)]
    _high: u8,
}

#[bitfield(u8)]
struct DecodeMux {
    #[bits(3)]
    _low: u8,
    #[bits(2)]
    port: u8,
    #[bits(3)]
    _high: u8,
}

#[bitfield(u8)]
struct ImcControl {
    #[bits(7)]
    _low: u8,
    active: bool,
}

const PCI_MAIN_BASE: u8 = 0x90;
const PCI_AUX_BASE: u8 = 0x58;
const PCI_HOST_ENABLE: u8 = 0xd2;
const PM_MAIN_BASE: u8 = 0x2c;
const PM_AUX_BASE: u8 = 0x28;
const PM_MUX_ALTERNATE: u8 = 0x2e;
const PM_MUX_DECODE: u8 = 0x02;
const MUX_ALTERNATE: u8 = 1;
const PCI_BASE_MASK: u16 = 0xfff0;
const PM_BASE_MASK: u16 = 0xffe0;
const AUXILIARY_OFFSET: u16 = 0x20;
const MAX_MUX_PORTS: u8 = 4;
const SB800_REVISION: u8 = 0x40;
const HUDSON_DECODE_MUX_REVISION: u8 = 0x1f;
const HUDSON_DECODE_REVISION: u8 = 0x41;
const KERNCZ_DECODE_REVISION: u8 = 0x49;
const KERNCZ_MMIO_REVISION: u8 = 0x51;

#[cfg(test)]
mod tests {
    //! Revision boundaries and bit-preserving native configuration decoding.

    use super::{
        AMD_VENDOR, ATI_VENDOR, BaseSource, Engine, Family, HUDSON_DEVICE, KERNCZ_DEVICE,
        MuxSource, PmAccess, Profile, SBX00_DEVICE,
    };

    #[test]
    fn revision_boundaries_select_independent_layouts() {
        let cases = [
            (
                ATI_VENDOR,
                SBX00_DEVICE,
                0x3f,
                Family::Sb600,
                MuxSource::None,
                1,
            ),
            (
                ATI_VENDOR,
                SBX00_DEVICE,
                0x40,
                Family::Sb800,
                MuxSource::Selectable,
                4,
            ),
            (
                AMD_VENDOR,
                HUDSON_DEVICE,
                0x1e,
                Family::Hudson,
                MuxSource::Legacy,
                4,
            ),
            (
                AMD_VENDOR,
                HUDSON_DEVICE,
                0x1f,
                Family::Hudson,
                MuxSource::Decode,
                2,
            ),
            (
                AMD_VENDOR,
                KERNCZ_DEVICE,
                0,
                Family::Kerncz,
                MuxSource::Decode,
                2,
            ),
        ];
        for (vendor, device, revision, family, mux, buses) in cases {
            let profile = Profile::select(vendor, device, revision).unwrap();
            assert_eq!(profile.family(), family);
            assert_eq!(profile.revision(), revision);
            assert_eq!(profile.mux(), mux);
            assert_eq!(profile.buses(), buses);
        }
        assert!(Profile::select(AMD_VENDOR, SBX00_DEVICE, 0x50).is_none());
        assert!(Profile::select(ATI_VENDOR, KERNCZ_DEVICE, 0x50).is_none());
    }

    #[test]
    fn pm_base_and_access_boundaries_do_not_conflate_revisions() {
        for (device, boundary) in [(HUDSON_DEVICE, 0x41), (KERNCZ_DEVICE, 0x49)] {
            let before = Profile::select(AMD_VENDOR, device, boundary - 1).unwrap();
            let after = Profile::select(AMD_VENDOR, device, boundary).unwrap();
            assert_eq!(
                before.base_source(Engine::Main),
                BaseSource::Pm { offset: 0x2c }
            );
            assert_eq!(
                before.base_source(Engine::Auxiliary),
                BaseSource::Pm { offset: 0x28 }
            );
            assert_eq!(
                after.base_source(Engine::Main),
                BaseSource::Decode { auxiliary: false }
            );
            assert_eq!(
                after.base_source(Engine::Auxiliary),
                BaseSource::Decode { auxiliary: true }
            );
        }
        assert_eq!(
            Profile::select(AMD_VENDOR, KERNCZ_DEVICE, 0x50)
                .unwrap()
                .pm_access(),
            Some(PmAccess::Ports)
        );
        assert_eq!(
            Profile::select(AMD_VENDOR, KERNCZ_DEVICE, 0x51)
                .unwrap()
                .pm_access(),
            Some(PmAccess::Mmio)
        );
    }

    #[test]
    fn base_decoding_requires_native_enable_and_nonzero_base() {
        let legacy = Profile::select(ATI_VENDOR, SBX00_DEVICE, 0x20).unwrap();
        let main = legacy.base_source(Engine::Main);
        let auxiliary = legacy.base_source(Engine::Auxiliary);
        assert!(main.decode(0xb01, None).is_none());
        assert!(main.decode(0xb01, Some(0)).is_none());
        assert_eq!(main.decode(0xb01, Some(1)).unwrap().get(), 0xb00);
        assert!(auxiliary.decode(0xb00, None).is_none());
        assert_eq!(auxiliary.decode(0xb21, None).unwrap().get(), 0xb20);
        for source in [
            BaseSource::Pm { offset: 0x2c },
            BaseSource::Decode { auxiliary: false },
            BaseSource::Decode { auxiliary: true },
        ] {
            assert!(source.decode(0, None).is_none());
            assert!(source.decode(0x11, None).is_none());
        }
        assert_eq!(
            BaseSource::Pm { offset: 0x2c }
                .decode(0xb1f, None)
                .unwrap()
                .get(),
            0xb00
        );
        assert_eq!(
            BaseSource::Decode { auxiliary: true }
                .decode(0xb10, None)
                .unwrap()
                .get(),
            0xb20
        );
    }

    #[test]
    fn mux_updates_preserve_every_other_bit() {
        for mux in [
            MuxSource::None,
            MuxSource::Selectable,
            MuxSource::Legacy,
            MuxSource::Decode,
        ] {
            let mask = match mux {
                MuxSource::None => 0,
                MuxSource::Decode => 0x18,
                _ => 0x06,
            };
            for value in 0..=u8::MAX {
                for port in 0..4 {
                    if let Some(updated) = mux.replace(value, port) {
                        assert_eq!(updated & !mask, value & !mask);
                        assert_eq!(mux.selected(updated), port);
                    } else {
                        assert_eq!(mux, MuxSource::None);
                        assert_ne!(port, 0);
                    }
                }
                assert!(mux.replace(value, 4).is_none());
            }
        }
        assert_eq!(MuxSource::Selectable.register(0), Some(0x2c));
        assert_eq!(MuxSource::Selectable.register(1), Some(0x2e));
    }

    #[test]
    fn imc_notification_requires_kerncz_and_active_firmware() {
        let kerncz = Profile::select(AMD_VENDOR, KERNCZ_DEVICE, 0x51).unwrap();
        let hudson = Profile::select(AMD_VENDOR, HUDSON_DEVICE, 0x51).unwrap();
        assert!(!kerncz.notify_imc(0x7f));
        assert!(kerncz.notify_imc(0x80));
        assert!(!hudson.notify_imc(0x80));
        assert!(kerncz.semaphore());
        assert!(
            !Profile::select(ATI_VENDOR, SBX00_DEVICE, 0x3f)
                .unwrap()
                .semaphore()
        );
    }
}
