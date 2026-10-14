//! A message a device writes to the interrupt address, given to the guest.
//!
//! A function that signals by message does not touch a controller: it writes a
//! doubleword to an address, and the platform turns that write into an
//! interrupt at a processor. A device the hypervisor emulates in front of such
//! a function has no platform to write it, so this is the platform's half: the
//! address and the data, as the function was programmed with them, become an
//! interrupt in the controllers of the processors they name.
//!
//! # The format
//!
//! The message address and data of the compatibility format (Intel SDM Vol. 3,
//! "Message Signalled Interrupts"): the address is `0xFEE` in its top twelve
//! bits, the destination in bits 19:12, the redirection hint in bit 3 and the
//! destination mode in bit 2; the data carries the vector in bits 7:0, the
//! delivery mode in bits 10:8 and the trigger mode in bit 15. Anything else —
//! the remappable format, extended destination identifiers, a base elsewhere —
//! is not a message this controller can place, and is refused rather than
//! guessed at.
//!
//! Only fixed and lowest-priority delivery are interrupts a device can raise
//! through here: the other modes are NMI, SMI, INIT and the external
//! interrupt, which a function has no business sending and a guest could use to
//! reset its own processors from a device it was handed.
//!
//! # Trigger mode is ignored
//!
//! A message is an edge: the function writes it once and nothing is asserted
//! afterwards. A level-triggered message would need an end-of-interrupt
//! broadcast to retire, which this crate does not model, so the bit is read and
//! the message delivered as the edge it is.

use bitfield_struct::bitfield;
use descriptors::Vector;
use log::trace;

use crate::{
    VlapicError,
    delivery::{accept, arbitration::candidates, destination::message_targets},
    machine::{current, diagnostics::Report, registry},
    priority,
    registers::{
        Vlapic,
        icr::{Delivery, DestinationMode, Trigger},
    },
};

/// The top twelve bits of every message address in the compatibility format.
const BASE: u16 = 0xFEE;

/// The delivery mode that names the processor.
const FIXED: u8 = 0;

/// The delivery mode that names a set and leaves the choice to the platform.
const LOWEST_PRIORITY: u8 = 1;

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
    /// Reserved in this format; the remappable format and extended destination
    /// identifiers use it.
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
    /// Reserved.
    #[bits(3)]
    __: u8,
    /// Level assert, which an edge message leaves set or clear.
    level: bool,
    /// Whether the message is level triggered.
    level_triggered: bool,
    /// Reserved.
    #[bits(16)]
    __: u16,
}

/// A message this controller can place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Message {
    /// The vector.
    pub(crate) vector: Vector,
    /// Whether the platform picks one of the processors the destination names.
    pub(crate) lowest_priority: bool,
    /// How the destination names them.
    pub(crate) mode: DestinationMode,
    /// The destination.
    pub(crate) destination: u8,
}

impl Message {
    /// The message `address` and `data` make, or `None` if they are not in a
    /// format this controller places.
    pub(crate) fn decode(address: u64, data: u32) -> Option<Self> {
        let address = Address::from_bits(u32::try_from(address).ok()?);
        let data = Data::from_bits(data);
        if address.base() != BASE || address.reserved() != 0 {
            return None;
        }
        let lowest_priority = match data.delivery() {
            FIXED => false,
            LOWEST_PRIORITY => true,
            _ => return None,
        };
        Some(Self {
            vector: Vector::new(data.vector()),
            lowest_priority,
            mode: if address.logical() {
                DestinationMode::Logical
            } else {
                DestinationMode::Physical
            },
            destination: address.destination(),
        })
    }
}

/// Gives the processors `address` and `data` name the interrupt they make, as
/// a platform would on a device's write.
///
/// A processor that refuses it — switched off, software-disabled, not run by
/// this hypervisor — has refused it, as on hardware. A message nobody took is
/// counted and said once, and is not the guest's error to see: the device wrote
/// it, not a processor.
///
/// # Errors
///
/// [`VlapicError::NotInstalled`] before [`crate::install`],
/// [`VlapicError::NoLapic`] if the roster does not describe this processor, or
/// [`VlapicError::UnsupportedMessage`] for an address and data in a format
/// this controller does not place, or a vector no controller may deliver.
pub fn deliver_message(address: u64, data: u32) -> Result<(), VlapicError> {
    let message =
        Message::decode(address, data).ok_or(VlapicError::UnsupportedMessage { address, data })?;
    if !priority::legal(message.vector) {
        return Err(VlapicError::UnsupportedMessage { address, data });
    }
    let from = current()?;
    let lapics = registry::lapics()?.all();
    deliver(from, lapics, message);
    Ok(())
}

/// Offers `message` to the controllers it names.
fn deliver(from: &Vlapic, lapics: &[Vlapic], message: Message) {
    let named = message_targets(lapics, message.destination, message.mode);
    if message.lowest_priority {
        if !candidates(named, message.vector).any(|target| {
            accept(
                from,
                target,
                Delivery::LowestPriority,
                message.vector,
                Trigger::Edge,
            )
        }) {
            from.diagnostics().dropped();
            if from.diagnostics().say(Report::Unaccepted) {
                log::warn!(
                    "vlapic: a message for {} on {:?} was taken by none of the processors it named",
                    message.vector,
                    message.mode
                );
            }
        }
    } else {
        for target in named {
            accept(from, target, Delivery::Fixed, message.vector, Trigger::Edge);
        }
    }
    trace!("vlapic: delivered a message for {}", message.vector);
}

#[cfg(test)]
mod tests {
    //! The format: which addresses and data are messages this controller
    //! places, and what they say.

    use super::{Message, Vector};
    use crate::registers::icr::DestinationMode;

    #[test]
    fn a_physical_fixed_message_names_its_destination_and_vector() {
        // Destination 3 in bits 19:12, vector 0x41, fixed, edge.
        let message = Message::decode(0xFEE0_3000, 0x0000_0041).expect("a message");
        assert_eq!(message.vector, Vector::new(0x41));
        assert_eq!(message.destination, 3);
        assert_eq!(message.mode, DestinationMode::Physical);
        assert!(!message.lowest_priority);
    }

    #[test]
    fn the_destination_mode_and_the_delivery_mode_are_read_from_their_bits() {
        // Destination mode in address bit 2; lowest priority in data bits 10:8.
        let message = Message::decode(0xFEEF_F004, 0x0000_0151).expect("a message");
        assert_eq!(message.mode, DestinationMode::Logical);
        assert_eq!(message.destination, 0xFF);
        assert!(message.lowest_priority);
        assert_eq!(message.vector, Vector::new(0x51));
    }

    #[test]
    fn the_hint_ignored_bits_and_the_trigger_mode_do_not_change_the_message() {
        let plain = Message::decode(0xFEE0_1000, 0x0000_0060);
        // Redirection hint, the two ignored address bits, level trigger and
        // assert.
        let busy = Message::decode(0xFEE0_1000 + 0b1011, 0x0000_C060);
        assert_eq!(plain, busy);
        assert!(plain.is_some());
    }

    #[test]
    fn a_format_this_controller_does_not_place_is_refused() {
        // The base elsewhere.
        assert_eq!(Message::decode(0xFED0_0000, 0x41), None);
        // The upper doubleword set.
        assert_eq!(Message::decode(0x1_FEE0_0000, 0x41), None);
        // Bits 11:4: the remappable format and extended destination.
        assert_eq!(Message::decode(0xFEE0_0010, 0x41), None);
        assert_eq!(Message::decode(0xFEE0_0800, 0x41), None);
        // Delivery modes a device has no business sending: SMI, NMI, INIT,
        // external.
        for mode in [2_u32, 4, 5, 7] {
            assert_eq!(Message::decode(0xFEE0_0000, 0x41 + mode * 0x100), None);
        }
    }
}
