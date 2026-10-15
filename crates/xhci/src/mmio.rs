//! The guest's accesses to a controller's registers: what each reaches, and
//! how a 64-bit register written as two Dwords is put together.

use crate::{hc::Geometry, layout::InterrupterTarget};

/// How many bytes an access moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    /// One byte.
    Byte,
    /// Two bytes.
    Word,
    /// Four bytes: the access every register is meant to be reached with.
    Dword,
    /// Eight bytes: the access a register holding an address is meant to be
    /// written with (xHCI §5.1).
    Qword,
}

impl Width {
    /// Bytes the access moves.
    #[must_use]
    pub const fn bytes(self) -> u64 {
        match self {
            Self::Byte => 1,
            Self::Word => 2,
            Self::Dword => 4,
            Self::Qword => 8,
        }
    }

    /// The bits of a value the access moves.
    #[must_use]
    pub const fn mask(self) -> u64 {
        match self {
            Self::Byte => 0xFF,
            Self::Word => 0xFFFF,
            Self::Dword => 0xFFFF_FFFF,
            Self::Qword => u64::MAX,
        }
    }
}

/// What becomes of a guest's write once the layer has seen it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Commit {
    /// The write is performed on the controller, as the guest made it.
    Hardware,
    /// The layer has done what the write asks; nothing more reaches the
    /// controller.
    Done,
}

/// A half of a 64-bit register reached with a Dword access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Half {
    /// Bits 31:0.
    Low,
    /// Bits 63:32.
    High,
}

/// A register of an interrupter's register set (xHCI §5.5.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InterrupterRegister {
    /// IMAN.
    Management,
    /// IMOD.
    Moderation,
    /// ERSTSZ.
    TableSize,
    /// ERSTBA, or half of it.
    TableBase(Option<Half>),
    /// ERDP, or half of it.
    Dequeue(Option<Half>),
}

/// What a guest access at an offset into the BAR reaches, as far as the layer
/// is concerned: a register it virtualizes or watches, or one it forwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Register {
    /// USBCMD.
    UsbCommand,
    /// USBSTS.
    UsbStatus,
    /// CRCR, or half of it.
    CommandRing(Option<Half>),
    /// DCBAAP, or half of it.
    DeviceContextBase(Option<Half>),
    /// CONFIG.
    Config,
    /// A register of an interrupter's set.
    Interrupter(InterrupterTarget, InterrupterRegister),
    /// The doorbell of a slot, 0 being the Host Controller's.
    Doorbell(u8),
    /// Anything else: the capability registers, PAGESIZE, DNCTRL, the port
    /// register sets, MFINDEX and the extended capabilities, which reach the
    /// controller as they are.
    Forwarded,
}

/// Offset of USBCMD in the operational registers (xHCI Table 5-18).
const USBCMD: u64 = 0x00;
/// Offset of USBSTS.
const USBSTS: u64 = 0x04;
/// Offset of CRCR.
const CRCR: u64 = 0x18;
/// Offset of DCBAAP.
const DCBAAP: u64 = 0x30;
/// Offset of CONFIG.
const CONFIG: u64 = 0x38;
/// Bytes between the runtime registers and the first interrupter set (xHCI
/// Table 5-35).
const INTERRUPTERS: u64 = 0x20;
/// Bytes of an interrupter register set.
const INTERRUPTER_BYTES: u64 = 0x20;
/// Bytes of a doorbell register.
const DOORBELL_BYTES: u64 = 4;

/// How much of a 64-bit register an access reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    /// All of it, with a Qword access.
    Whole,
    /// One half, with a Dword access.
    Half(Half),
}

impl Reach {
    /// The half reached, `None` for the whole register.
    const fn half(self) -> Option<Half> {
        match self {
            Self::Whole => None,
            Self::Half(half) => Some(half),
        }
    }
}

/// How much of the 64-bit register at `base` an access at `offset` of
/// `width` reaches. An access that reaches neither half on its own is not
/// one to the register.
fn reach(offset: u64, base: u64, width: Width) -> Option<Reach> {
    match (offset - base, width) {
        (0, Width::Qword) => Some(Reach::Whole),
        (0, Width::Dword) => Some(Reach::Half(Half::Low)),
        (4, Width::Dword) => Some(Reach::Half(Half::High)),
        _ => None,
    }
}

impl Register {
    /// A number that tells registers apart, for a journal: the register in
    /// the low byte, the interrupter or slot above it.
    pub(crate) fn code(self) -> u32 {
        match self {
            Self::UsbCommand => 1,
            Self::UsbStatus => 2,
            Self::CommandRing(_) => 3,
            Self::DeviceContextBase(_) => 4,
            Self::Config => 5,
            Self::Interrupter(index, register) => {
                u32::from(index.get()) * 256
                    + 16
                    + match register {
                        InterrupterRegister::Management => 0,
                        InterrupterRegister::Moderation => 1,
                        InterrupterRegister::TableSize => 2,
                        InterrupterRegister::TableBase(_) => 3,
                        InterrupterRegister::Dequeue(_) => 4,
                    }
            }
            Self::Doorbell(slot) => 0x100_0000 + u32::from(slot),
            Self::Forwarded => 0,
        }
    }

    /// What an access of `width` at `offset` into the BAR of a controller of
    /// `geometry` reaches.
    pub(crate) fn decode(geometry: &Geometry, offset: u64, width: Width) -> Self {
        let dword = width == Width::Dword;
        if let Some(relative) = offset.checked_sub(geometry.operational)
            && relative < 0x400
        {
            let reached = match relative {
                USBCMD if dword => Some(Self::UsbCommand),
                USBSTS if dword => Some(Self::UsbStatus),
                CONFIG if dword => Some(Self::Config),
                CRCR..=0x1F => reach(offset, geometry.operational + CRCR, width)
                    .map(Reach::half)
                    .map(Self::CommandRing),
                DCBAAP..=0x37 => reach(offset, geometry.operational + DCBAAP, width)
                    .map(Reach::half)
                    .map(Self::DeviceContextBase),
                _ => None,
            };
            if let Some(reached) = reached {
                return reached;
            }
        }
        if let Some(relative) = offset.checked_sub(geometry.runtime + INTERRUPTERS) {
            let index = relative / INTERRUPTER_BYTES;
            let set = geometry.runtime + INTERRUPTERS + index * INTERRUPTER_BYTES;
            let target = u16::try_from(index)
                .ok()
                .filter(|index| *index < geometry.max_interrupters)
                .and_then(InterrupterTarget::new);
            if let Some(target) = target {
                let reached = match relative % INTERRUPTER_BYTES {
                    0x00 if dword => Some(InterrupterRegister::Management),
                    0x04 if dword => Some(InterrupterRegister::Moderation),
                    0x08 if dword => Some(InterrupterRegister::TableSize),
                    0x10..=0x17 => reach(offset, set + 0x10, width)
                        .map(Reach::half)
                        .map(InterrupterRegister::TableBase),
                    0x18..=0x1F => reach(offset, set + 0x18, width)
                        .map(Reach::half)
                        .map(InterrupterRegister::Dequeue),
                    _ => None,
                };
                if let Some(reached) = reached {
                    return Self::Interrupter(target, reached);
                }
            }
        }
        if let Some(relative) = offset.checked_sub(geometry.doorbells)
            && dword
            && relative.is_multiple_of(DOORBELL_BYTES)
            && let Ok(index) = u8::try_from(relative / DOORBELL_BYTES)
            && index <= geometry.max_slots
        {
            return Self::Doorbell(index);
        }
        Self::Forwarded
    }
}

/// The value of a Dword's bits in the high half of a 64-bit register.
const HIGH_DWORD: u64 = 0x1_0000_0000;

/// The low Dword of `value`.
pub(crate) fn low(value: u64) -> u32 {
    u32::try_from(value % HIGH_DWORD).unwrap_or(u32::MAX)
}

/// The high Dword of `value`.
pub(crate) fn high(value: u64) -> u32 {
    u32::try_from(value / HIGH_DWORD).unwrap_or(u32::MAX)
}

/// The 64-bit value made of `low` and `high`.
pub(crate) fn join(low: u32, high: u32) -> u64 {
    u64::from(low) + u64::from(high) * HIGH_DWORD
}

/// A 64-bit register the guest writes with two Dword accesses, low first
/// (xHCI §5.1): the low Dword waits for the high one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pair {
    /// The low Dword written, until the high one is.
    low: Option<u32>,
}

impl Pair {
    /// The guest wrote `value` to `half` of the register, all of it for
    /// `None`; `old` is the register's value as the guest last made it.
    /// Returns the register's new value, if the write completes one.
    ///
    /// A controller that addresses 64 bits takes a register written in two
    /// halves when the high one is written; one that addresses 32 bits uses
    /// the low half alone, and the high one is ignored (xHCI §5.1).
    pub(crate) fn write(
        &mut self,
        old: u64,
        half: Option<Half>,
        value: u64,
        addressing_64: bool,
    ) -> Option<u64> {
        match half {
            None => {
                self.low = None;
                Some(if addressing_64 {
                    value
                } else {
                    u64::from(low(value))
                })
            }
            Some(Half::Low) if addressing_64 => {
                self.low = Some(low(value));
                None
            }
            Some(Half::Low) => Some(u64::from(low(value))),
            Some(Half::High) if addressing_64 => {
                let first = self.low.take().unwrap_or_else(|| low(old));
                Some(join(first, low(value)))
            }
            Some(Half::High) => None,
        }
    }
}

/// `value` read from `half` of a 64-bit register, all of it for `None`.
pub(crate) fn part(value: u64, half: Option<Half>) -> u64 {
    match half {
        None => value,
        Some(Half::Low) => u64::from(low(value)),
        Some(Half::High) => u64::from(high(value)),
    }
}

#[cfg(test)]
mod tests {
    use super::{Half, InterrupterRegister, Pair, Register, Width, join};
    use crate::{
        hc::Geometry,
        layout::{ContextStride, InterrupterTarget},
    };

    /// The geometry of the simulator's default controller.
    fn geometry() -> Geometry {
        Geometry {
            operational: 0x20,
            runtime: 0x600,
            doorbells: 0x800,
            max_slots: 16,
            max_interrupters: 4,
            max_ports: 6,
            addressing_64: true,
            context_stride: ContextStride::Bytes32,
        }
    }

    #[test]
    fn an_offset_reaches_the_register_the_specification_puts_there() {
        let geometry = geometry();
        let decode = |offset, width| Register::decode(&geometry, offset, width);
        let one = InterrupterTarget::new(1).expect("an interrupter");
        assert_eq!(decode(0x20, Width::Dword), Register::UsbCommand);
        assert_eq!(decode(0x24, Width::Dword), Register::UsbStatus);
        assert_eq!(decode(0x58, Width::Dword), Register::Config);
        assert_eq!(decode(0x38, Width::Qword), Register::CommandRing(None));
        assert_eq!(
            decode(0x3C, Width::Dword),
            Register::CommandRing(Some(Half::High))
        );
        assert_eq!(
            decode(0x50, Width::Dword),
            Register::DeviceContextBase(Some(Half::Low))
        );
        assert_eq!(
            decode(0x640, Width::Dword),
            Register::Interrupter(one, InterrupterRegister::Management)
        );
        assert_eq!(
            decode(0x650, Width::Qword),
            Register::Interrupter(one, InterrupterRegister::TableBase(None))
        );
        assert_eq!(
            decode(0x65C, Width::Dword),
            Register::Interrupter(one, InterrupterRegister::Dequeue(Some(Half::High)))
        );
        assert_eq!(decode(0x80C, Width::Dword), Register::Doorbell(3));
        // MFINDEX, a port, an interrupter the controller lacks, a doorbell
        // past the last slot, and an access of the wrong width are forwarded.
        for (offset, width) in [
            (0x600, Width::Dword),
            (0x420, Width::Dword),
            (0x6A0, Width::Dword),
            (0x800 + 17 * 4, Width::Dword),
            (0x20, Width::Byte),
        ] {
            assert_eq!(decode(offset, width), Register::Forwarded, "{offset:#x}");
        }
    }

    #[test]
    fn a_register_written_in_halves_takes_effect_as_the_controller_addresses() {
        let old = join(0x1111, 0x2222);
        let mut pair = Pair::default();
        // Addressing 64 bits: the high half completes it.
        assert_eq!(pair.write(old, Some(Half::Low), 0xAAA0, true), None);
        assert_eq!(
            pair.write(old, Some(Half::High), 0xBBBB, true),
            Some(join(0xAAA0, 0xBBBB))
        );
        // A high half alone keeps the low half there was.
        assert_eq!(
            pair.write(old, Some(Half::High), 0xCCCC, true),
            Some(join(0x1111, 0xCCCC))
        );
        // Addressing 32 bits: the low half is all there is.
        assert_eq!(
            pair.write(old, Some(Half::Low), 0xAAA0, false),
            Some(0xAAA0)
        );
        assert_eq!(pair.write(old, Some(Half::High), 0xBBBB, false), None);
        assert_eq!(pair.write(old, None, join(1, 2), false), Some(1));
        assert_eq!(pair.write(old, None, join(1, 2), true), Some(join(1, 2)));
    }
}
