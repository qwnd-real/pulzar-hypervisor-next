//! Where each register is: xHCI Tables 5-9, 5-18, 5-19, 5-35, 5-37.

use super::config::{EXTENDED_BYTES, SimConfig};

/// A half of a 64-bit register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Half {
    /// Bits 31:0.
    Low,
    /// Bits 63:32.
    High,
}

/// How much of a 64-bit register an access writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    /// All of it, with a Qword access.
    Whole,
    /// One Dword of it.
    Half(Half),
}

/// A register of a port's register set (xHCI Table 5-19).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PortRegister {
    /// PORTSC.
    Status,
    /// PORTPMSC, PORTLI or PORTHLPMC, none of which the controller models.
    Other,
}

/// A register of an interrupter's register set (xHCI Table 5-37).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InterrupterRegister {
    /// IMAN.
    Management,
    /// IMOD.
    Moderation,
    /// ERSTSZ.
    TableSize,
    /// ERSTBA, a half of it.
    TableBase(Half),
    /// ERDP, a half of it.
    Dequeue(Half),
}

/// A register or a reserved Dword, found from its offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Register {
    /// A capability register or an extended capability Dword, read-only, at
    /// this offset.
    ReadOnly(u64),
    /// USBCMD.
    UsbCommand,
    /// USBSTS.
    UsbStatus,
    /// PAGESIZE.
    PageSize,
    /// DNCTRL.
    DeviceNotification,
    /// CRCR, a half of it.
    CommandRing(Half),
    /// DCBAAP, a half of it.
    DeviceContextBase(Half),
    /// CONFIG.
    Config,
    /// A port's register, the port numbered from 1.
    Port(u8, PortRegister),
    /// MFINDEX.
    MicroframeIndex,
    /// An interrupter's register.
    Interrupter(u16, InterrupterRegister),
    /// A doorbell.
    Doorbell(u8),
    /// A reserved Dword, which reads as zero and ignores writes.
    Reserved,
}

impl Register {
    /// The half of a 64-bit register this is, if it is.
    pub(super) const fn half(self) -> Option<Half> {
        match self {
            Self::CommandRing(half)
            | Self::DeviceContextBase(half)
            | Self::Interrupter(
                _,
                InterrupterRegister::TableBase(half) | InterrupterRegister::Dequeue(half),
            ) => Some(half),
            _ => None,
        }
    }

    /// Whether this is an operational register, including a port's.
    pub(super) const fn is_operational(self) -> bool {
        matches!(
            self,
            Self::UsbCommand
                | Self::UsbStatus
                | Self::PageSize
                | Self::DeviceNotification
                | Self::CommandRing(_)
                | Self::DeviceContextBase(_)
                | Self::Config
                | Self::Port(..)
        )
    }
}

/// Bytes from the operational registers to the first port register set (xHCI
/// Table 5-18).
const PORT_SETS: u64 = 0x400;

/// Bytes in a port register set (xHCI Table 5-19).
const PORT_SET_BYTES: u64 = 0x10;

/// Bytes from the runtime registers to the first interrupter register set
/// (xHCI Table 5-35).
const INTERRUPTER_SETS: u64 = 0x20;

/// Bytes in an interrupter register set (xHCI Table 5-37).
const INTERRUPTER_SET_BYTES: u64 = 0x20;

/// Finds the register at the Dword-aligned `offset`.
pub(super) fn decode(config: &SimConfig, offset: u64) -> Register {
    let operational = u64::from(config.capability_length);
    let runtime = u64::from(config.runtime_offset);
    let doorbells = u64::from(config.doorbell_offset);
    let extended = u64::from(config.extended_offset());
    let ports = operational + PORT_SETS;
    if offset < operational || (extended..extended + EXTENDED_BYTES).contains(&offset) {
        return Register::ReadOnly(offset);
    }
    if let Some(offset) = offset.checked_sub(ports)
        && offset < u64::from(config.ports()) * PORT_SET_BYTES
    {
        let port = u8::try_from(offset / PORT_SET_BYTES + 1).expect("a port number");
        return Register::Port(
            port,
            match offset % PORT_SET_BYTES {
                0 => PortRegister::Status,
                _ => PortRegister::Other,
            },
        );
    }
    if (operational..ports).contains(&offset) {
        return match offset - operational {
            0x00 => Register::UsbCommand,
            0x04 => Register::UsbStatus,
            0x08 => Register::PageSize,
            0x14 => Register::DeviceNotification,
            0x18 => Register::CommandRing(Half::Low),
            0x1C => Register::CommandRing(Half::High),
            0x30 => Register::DeviceContextBase(Half::Low),
            0x34 => Register::DeviceContextBase(Half::High),
            0x38 => Register::Config,
            _ => Register::Reserved,
        };
    }
    if offset == runtime {
        return Register::MicroframeIndex;
    }
    if let Some(offset) = offset.checked_sub(runtime + INTERRUPTER_SETS) {
        let index = offset / INTERRUPTER_SET_BYTES;
        if index < u64::from(config.max_interrupters) {
            let register = match offset % INTERRUPTER_SET_BYTES {
                0x00 => InterrupterRegister::Management,
                0x04 => InterrupterRegister::Moderation,
                0x08 => InterrupterRegister::TableSize,
                0x10 => InterrupterRegister::TableBase(Half::Low),
                0x14 => InterrupterRegister::TableBase(Half::High),
                0x18 => InterrupterRegister::Dequeue(Half::Low),
                0x1C => InterrupterRegister::Dequeue(Half::High),
                _ => return Register::Reserved,
            };
            return Register::Interrupter(u16::try_from(index).expect("an interrupter"), register);
        }
    }
    if let Some(offset) = offset.checked_sub(doorbells) {
        let index = offset / 4;
        if index <= u64::from(config.max_slots) {
            return Register::Doorbell(u8::try_from(index).expect("a doorbell"));
        }
    }
    Register::Reserved
}

/// The low Dword of `value`.
pub(super) fn low(value: u64) -> u32 {
    u32::try_from(value % 0x1_0000_0000).expect("below 2^32")
}

/// The high Dword of `value`.
pub(super) fn high(value: u64) -> u32 {
    u32::try_from(value / 0x1_0000_0000).expect("below 2^32")
}

/// A 64-bit register `old` after `new` is written to `part` of it. A
/// controller that addresses 32 bits has only the low Dword: the high one is
/// ignored (xHCI §5.1.1, Table 5-13).
pub(super) fn merge(old: u64, new: u64, part: Part, addressing_64: bool) -> u64 {
    match part {
        Part::Whole if addressing_64 => new,
        Part::Whole | Part::Half(Half::Low) => {
            u64::from(low(new)) + u64::from(high(old)) * 0x1_0000_0000
        }
        Part::Half(Half::High) if addressing_64 => {
            u64::from(low(old)) + u64::from(low(new)) * 0x1_0000_0000
        }
        Part::Half(Half::High) => old,
    }
}
