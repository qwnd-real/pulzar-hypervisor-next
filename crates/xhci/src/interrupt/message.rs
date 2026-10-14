//! What a message address and data say: the vector, and which processor the
//! interrupt lands on, as far as the layer can tell.
//!
//! The compatibility format of the x86 message (Intel SDM Vol. 3, "Message
//! Signalled Interrupts"): the address is `0xFEE` in its top twelve bits, the
//! destination in bits 19:12, the redirection hint in bit 3 and the
//! destination mode in bit 2; the data carries the vector in bits 7:0 and the
//! delivery mode in bits 10:8. The remappable format and extended destination
//! identifiers use address bits this format keeps clear.
//!
//! A processor is *confirmed* only when the message provably names one: a
//! physical destination other than the broadcast, no hint, fixed delivery, in
//! the compatibility format. Everything else may land on any processor, as far
//! as the layer is concerned.

use bitfield_struct::bitfield;

/// The top twelve bits of every message address in the compatibility format.
const BASE: u16 = 0xFEE;

/// The delivery mode that names the processor.
const FIXED: u8 = 0;

/// The delivery mode that names a set.
const LOWEST_PRIORITY: u8 = 1;

/// The destination that names every processor.
const BROADCAST: u8 = u8::MAX;

/// The least vector an interrupt can have: the architecture reserves the
/// first sixteen.
const FIRST_VECTOR: u8 = 0x10;

/// A message address, in the compatibility format.
#[bitfield(u32)]
#[derive(PartialEq, Eq)]
struct Address {
    /// Ignored.
    #[bits(2)]
    __: u8,
    /// Whether the destination is a logical identifier.
    logical: bool,
    /// The redirection hint.
    hint: bool,
    /// Reserved in this format.
    #[bits(8)]
    reserved: u8,
    /// The destination identifier.
    #[bits(8)]
    destination: u8,
    /// `0xFEE`.
    #[bits(12)]
    base: u16,
}

/// Message data.
#[bitfield(u32)]
#[derive(PartialEq, Eq)]
struct Data {
    /// The vector.
    #[bits(8)]
    vector: u8,
    /// The delivery mode.
    #[bits(3)]
    delivery: u8,
    /// The rest: trigger mode and reserved bits.
    #[bits(21)]
    __: u32,
}

/// The message a function writes: where, and what.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Message {
    /// The message address.
    pub address: u64,
    /// The message data.
    pub data: u32,
}

/// Which processors an interrupt can land on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// This processor, the roster's index of it.
    Cpu(u16),
    /// Any of them, as far as the layer can tell.
    Anywhere,
}

/// What a message comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    /// The vector the interrupt arrives on.
    pub vector: u8,
    /// Where it lands.
    pub reach: Reach,
    /// Whether `reach` is provably the one processor it names.
    pub confirmed: bool,
}

/// The machine's processors, by the identifier a message names them with.
pub trait Roster: Send + Sync {
    /// The index of the processor whose identifier is `destination`, if the
    /// machine has one.
    fn cpu_of(&self, destination: u8) -> Option<u16>;
}

impl Message {
    /// What the message comes to, or `None` if it is no interrupt a vector
    /// carries: a delivery mode that is not fixed or lowest priority, or a
    /// vector the architecture reserves.
    #[must_use]
    pub fn target(self, roster: &dyn Roster) -> Option<Target> {
        let data = Data::from_bits(self.data);
        let delivery = data.delivery();
        if !matches!(delivery, FIXED | LOWEST_PRIORITY) || data.vector() < FIRST_VECTOR {
            return None;
        }
        let anywhere = Some(Target {
            vector: data.vector(),
            reach: Reach::Anywhere,
            confirmed: false,
        });
        let Ok(low) = u32::try_from(self.address) else {
            return anywhere;
        };
        let address = Address::from_bits(low);
        if address.base() != BASE
            || address.reserved() != 0
            || delivery != FIXED
            || address.logical()
            || address.hint()
            || address.destination() == BROADCAST
        {
            return anywhere;
        }
        match roster.cpu_of(address.destination()) {
            Some(cpu) => Some(Target {
                vector: data.vector(),
                reach: Reach::Cpu(cpu),
                confirmed: true,
            }),
            None => anywhere,
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::{Message, Reach, Roster, Target};

    /// Four processors whose identifiers are their indices.
    pub(in crate::interrupt) struct Four;

    impl Roster for Four {
        fn cpu_of(&self, destination: u8) -> Option<u16> {
            (destination < 4).then_some(u16::from(destination))
        }
    }

    /// A physical fixed message to destination `destination`, vector `vector`.
    pub(in crate::interrupt) fn physical(destination: u8, vector: u8) -> Message {
        Message {
            address: 0xFEE0_0000 + u64::from(destination) * 0x1000,
            data: u32::from(vector),
        }
    }

    #[test]
    fn a_physical_fixed_message_to_a_processor_is_confirmed() {
        assert_eq!(
            physical(2, 0x41).target(&Four),
            Some(Target {
                vector: 0x41,
                reach: Reach::Cpu(2),
                confirmed: true
            })
        );
    }

    #[test]
    fn whatever_may_land_on_any_processor_is_not_confirmed() {
        let anywhere = |message: Message| {
            assert_eq!(
                message.target(&Four),
                Some(Target {
                    vector: 0x41,
                    reach: Reach::Anywhere,
                    confirmed: false
                }),
                "{message:?}"
            );
        };
        // The broadcast, a destination the machine has no processor for,
        // logical mode, the redirection hint, lowest priority, an address
        // outside the compatibility format and one with a bit it reserves.
        anywhere(physical(0xFF, 0x41));
        anywhere(physical(9, 0x41));
        anywhere(Message {
            address: 0xFEE0_0004,
            ..physical(0, 0x41)
        });
        anywhere(Message {
            address: 0xFEE0_0008,
            ..physical(0, 0x41)
        });
        anywhere(Message {
            data: 0x141,
            ..physical(0, 0x41)
        });
        anywhere(Message {
            address: 0xFED0_0000,
            ..physical(0, 0x41)
        });
        anywhere(Message {
            address: 0x1_FEE0_0000,
            ..physical(0, 0x41)
        });
        anywhere(Message {
            address: 0xFEE0_0010,
            ..physical(0, 0x41)
        });
    }

    #[test]
    fn what_no_vector_carries_is_no_target() {
        for data in [0x0, 0x0F, 0x241, 0x441, 0x541, 0x741] {
            assert_eq!(
                Message {
                    data,
                    ..physical(0, 0)
                }
                .target(&Four),
                None,
                "{data:#x}"
            );
        }
    }

    #[test]
    fn the_trigger_mode_does_not_change_where_an_interrupt_lands() {
        let edge = physical(1, 0x50);
        let level = Message {
            data: 0xC050,
            ..edge
        };
        assert_eq!(edge.target(&Four), level.target(&Four));
    }
}
