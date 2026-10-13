//! What a device says about itself: its descriptors.
//!
//! Every descriptor starts with its own length and its type (USB 2.0 §9.5),
//! which is what lets a host step over the ones it does not understand.
//!
//! Each standard descriptor is declared as the bytes its table lays out, with
//! the table's field names: `zerocopy` refuses a layout with padding or an
//! unaligned field, the little-endian field types carry the byte order USB
//! fixes (USB 2.0 §8.1), and the bit fields inside a byte are `bitfield`
//! types. A descriptor that is not the size its table says does not compile.
//!
//! The bit fields are read-only: these are descriptors a device sent, which
//! the layer reads and never writes.

use bitfield_struct::bitfield;
use thiserror::Error;
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout, Unaligned, little_endian::U16};

pub use self::{
    tree::{Completeness, ConfigError, ConfigTree, Hid, Interface, Interfaces},
    walker::{Descriptor, DescriptorWalker, KnownDescriptor, WalkError, WalkOutcome},
};
use crate::setup::Direction;

mod tree;
mod walker;

/// The class code of a HID interface, in `bInterfaceClass` (HID 1.11 §4.1).
pub const HID_CLASS: u8 = 0x03;

/// The type of a descriptor: its second byte, and the high byte of `wValue`
/// in a request for it.
///
/// A newtype rather than an enum, so that a type nothing here knows —
/// class-specific, vendor-defined, from a later specification — keeps its
/// value and compares unequal to every known one.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned,
)]
#[repr(transparent)]
pub struct DescriptorType(u8);

impl DescriptorType {
    /// `DEVICE` (USB 2.0 Table 9-5).
    pub const DEVICE: Self = Self(1);
    /// `CONFIGURATION` (USB 2.0 Table 9-5).
    pub const CONFIGURATION: Self = Self(2);
    /// `STRING` (USB 2.0 Table 9-5).
    pub const STRING: Self = Self(3);
    /// `INTERFACE` (USB 2.0 Table 9-5).
    pub const INTERFACE: Self = Self(4);
    /// `ENDPOINT` (USB 2.0 Table 9-5).
    pub const ENDPOINT: Self = Self(5);
    /// `DEVICE_QUALIFIER` (USB 2.0 Table 9-5).
    pub const DEVICE_QUALIFIER: Self = Self(6);
    /// `OTHER_SPEED_CONFIGURATION` (USB 2.0 Table 9-5).
    pub const OTHER_SPEED_CONFIGURATION: Self = Self(7);
    /// `INTERFACE_POWER` (USB 2.0 Table 9-5).
    pub const INTERFACE_POWER: Self = Self(8);
    /// The HID descriptor (HID 1.11 §7.1, class descriptor types).
    pub const HID: Self = Self(0x21);
    /// The HID report descriptor (HID 1.11 §7.1, class descriptor types).
    pub const REPORT: Self = Self(0x22);
    /// A HID physical descriptor (HID 1.11 §7.1, class descriptor types).
    pub const PHYSICAL: Self = Self(0x23);

    /// The type a descriptor's type byte names.
    #[must_use]
    pub const fn new(code: u8) -> Self {
        Self(code)
    }

    /// The type byte itself.
    #[must_use]
    pub const fn code(self) -> u8 {
        self.0
    }
}

/// The device descriptor: USB 2.0 §9.6.1, Table 9-8.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned,
)]
#[repr(C)]
pub struct DeviceDescriptor {
    /// Size of this descriptor in bytes.
    pub b_length: u8,
    /// [`DescriptorType::DEVICE`].
    pub b_descriptor_type: DescriptorType,
    /// The USB specification release the device complies with, in BCD.
    pub bcd_usb: U16,
    /// Class code; zero when each interface names its own class.
    pub b_device_class: u8,
    /// Subclass code, qualified by the class.
    pub b_device_sub_class: u8,
    /// Protocol code, qualified by the class and subclass.
    pub b_device_protocol: u8,
    /// Maximum packet size of endpoint zero.
    pub b_max_packet_size0: u8,
    /// Vendor ID.
    pub id_vendor: U16,
    /// Product ID.
    pub id_product: U16,
    /// Device release number, in BCD.
    pub bcd_device: U16,
    /// Index of the string describing the manufacturer.
    pub i_manufacturer: u8,
    /// Index of the string describing the product.
    pub i_product: u8,
    /// Index of the string holding the serial number.
    pub i_serial_number: u8,
    /// Number of possible configurations.
    pub b_num_configurations: u8,
}

const _: () = assert!(size_of::<DeviceDescriptor>() == 18);

/// The configuration descriptor: USB 2.0 §9.6.3, Table 9-10. An
/// other-speed configuration descriptor has the same layout (Table 9-11).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned,
)]
#[repr(C)]
pub struct ConfigurationDescriptor {
    /// Size of this descriptor in bytes.
    pub b_length: u8,
    /// [`DescriptorType::CONFIGURATION`].
    pub b_descriptor_type: DescriptorType,
    /// Total length of the configuration: this descriptor and every interface,
    /// endpoint, class and vendor descriptor returned with it.
    pub w_total_length: U16,
    /// Number of interfaces.
    pub b_num_interfaces: u8,
    /// The value `SET_CONFIGURATION` selects this configuration with.
    pub b_configuration_value: u8,
    /// Index of the string describing this configuration.
    pub i_configuration: u8,
    /// Self-powered and remote-wakeup bits.
    pub bm_attributes: u8,
    /// Maximum power drawn from the bus, in units of 2 mA.
    pub b_max_power: u8,
}

const _: () = assert!(size_of::<ConfigurationDescriptor>() == 9);

/// The interface descriptor: USB 2.0 §9.6.5, Table 9-12.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned,
)]
#[repr(C)]
pub struct InterfaceDescriptor {
    /// Size of this descriptor in bytes.
    pub b_length: u8,
    /// [`DescriptorType::INTERFACE`].
    pub b_descriptor_type: DescriptorType,
    /// Number of this interface within the configuration.
    pub b_interface_number: u8,
    /// The value `SET_INTERFACE` selects this alternate setting with.
    pub b_alternate_setting: u8,
    /// Number of endpoints, not counting endpoint zero.
    pub b_num_endpoints: u8,
    /// Class code; 3 is HID (HID 1.11 §4.1).
    pub b_interface_class: u8,
    /// Subclass code; for HID, 1 is the boot interface subclass (§4.2).
    pub b_interface_sub_class: u8,
    /// Protocol code; for a HID boot interface, 1 is a keyboard and 2 a
    /// mouse (§4.3).
    pub b_interface_protocol: u8,
    /// Index of the string describing this interface.
    pub i_interface: u8,
}

const _: () = assert!(size_of::<InterfaceDescriptor>() == 9);

/// The endpoint descriptor: USB 2.0 §9.6.6, Table 9-13.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned,
)]
#[repr(C)]
pub struct EndpointDescriptor {
    /// Size of this descriptor in bytes.
    pub b_length: u8,
    /// [`DescriptorType::ENDPOINT`].
    pub b_descriptor_type: DescriptorType,
    /// The endpoint's number and direction.
    pub b_endpoint_address: EndpointAddress,
    /// How the endpoint transfers data.
    pub bm_attributes: EndpointAttributes,
    /// The largest packet the endpoint sends or receives, and for high speed
    /// how many it may move per microframe.
    pub w_max_packet_size: MaxPacketSize,
    /// The polling interval, in frames or microframes depending on speed and
    /// transfer type.
    pub b_interval: u8,
}

const _: () = assert!(size_of::<EndpointDescriptor>() == 7);

impl EndpointDescriptor {
    /// How often the endpoint is serviced when the device runs at `speed`.
    ///
    /// Full- and low-speed interrupt endpoints count `bInterval` in frames;
    /// full-speed isochronous endpoints count `2^(bInterval - 1)` frames, and
    /// high-speed periodic endpoints `2^(bInterval - 1)` microframes (USB 2.0
    /// Table 9-13), which is also what they count at the USB 3 speeds (xHCI
    /// Table 6-12). `None` for a bulk or control endpoint, whose `bInterval` is
    /// not a period, for an isochronous endpoint at low speed, which has
    /// none, and for a `bInterval` outside the range the specification
    /// allows.
    #[must_use]
    pub fn interval(&self, speed: Speed) -> Option<Interval> {
        let exponent = self.b_interval;
        let micros = match (self.bm_attributes.transfer_type(), speed) {
            (TransferType::Interrupt, Speed::Low | Speed::Full) if exponent != 0 => {
                u32::from(exponent) * Interval::MICROS_PER_FRAME
            }
            (TransferType::Isochronous, Speed::Full) => {
                Interval::periods(exponent)? * Interval::MICROS_PER_FRAME
            }
            (TransferType::Interrupt | TransferType::Isochronous, Speed::High | Speed::Super) => {
                Interval::periods(exponent)? * Interval::MICROS_PER_MICROFRAME
            }
            _ => return None,
        };
        Some(Interval { micros })
    }
}

/// The speed a device runs at, which decides what its endpoints' `bInterval`
/// counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speed {
    /// Low speed, 1.5 Mb/s.
    Low,
    /// Full speed, 12 Mb/s.
    Full,
    /// High speed, 480 Mb/s.
    High,
    /// Any of the USB 3 speeds, which count intervals alike.
    Super,
}

/// How often a periodic endpoint is serviced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Interval {
    micros: u32,
}

impl Interval {
    /// Microseconds in a frame.
    const MICROS_PER_FRAME: u32 = 1000;
    /// Microseconds in a microframe.
    const MICROS_PER_MICROFRAME: u32 = 125;
    /// The largest exponent a `bInterval` may hold (USB 2.0 Table 9-13).
    const MAX_EXPONENT: u8 = 16;

    /// The interval in microseconds.
    #[must_use]
    pub const fn micros(self) -> u32 {
        self.micros
    }

    /// `2^(exponent - 1)`, for an exponent from 1 to 16.
    fn periods(exponent: u8) -> Option<u32> {
        (1..=Self::MAX_EXPONENT)
            .contains(&exponent)
            .then(|| 2_u32.pow(u32::from(exponent - 1)))
    }
}

/// `bEndpointAddress` (USB 2.0 Table 9-13).
#[bitfield(u8, new = false, default = false)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct EndpointAddress {
    /// Bits 3..0: the endpoint number.
    #[bits(4, access = RO)]
    pub endpoint_number: u8,
    /// Bits 6..4: reserved, reset to zero.
    #[bits(3)]
    __: u8,
    /// Bit 7: the direction, ignored for control endpoints.
    #[bits(1, access = RO)]
    pub direction: Direction,
}

/// `bmAttributes` of an endpoint (USB 2.0 Table 9-13).
#[bitfield(u8, new = false, default = false)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct EndpointAttributes {
    /// Bits 1..0: the transfer type.
    #[bits(2, access = RO)]
    pub transfer_type: TransferType,
    /// Bits 3..2: the synchronization type of an isochronous endpoint;
    /// reserved otherwise. Nothing here interprets it.
    #[bits(2, access = RO)]
    pub synchronization_type: u8,
    /// Bits 5..4: the usage type of an isochronous endpoint; reserved
    /// otherwise. Nothing here interprets it.
    #[bits(2, access = RO)]
    pub usage_type: u8,
    /// Bits 7..6: reserved, reset to zero.
    #[bits(2)]
    __: u8,
}

/// `wMaxPacketSize` (USB 2.0 Table 9-13), little-endian like every USB word.
#[bitfield(u16, repr = U16, from = U16::new, into = U16::get, new = false, default = false)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct MaxPacketSize {
    /// Bits 10..0: the maximum packet size, in bytes.
    #[bits(11, access = RO)]
    pub max_packet_size: u16,
    /// Bits 12..11: for high-speed isochronous and interrupt endpoints, the
    /// number of additional transactions per microframe; 3 is reserved.
    #[bits(2, access = RO)]
    pub additional_transactions: u8,
    /// Bits 15..13: reserved, reset to zero.
    #[bits(3)]
    __: u8,
}

/// How an endpoint transfers data: bits 1..0 of its `bmAttributes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferType {
    /// Control (0).
    Control,
    /// Isochronous (1).
    Isochronous,
    /// Bulk (2).
    Bulk,
    /// Interrupt (3).
    Interrupt,
}

impl TransferType {
    /// The transfer type a two-bit field holds.
    const fn from_bits(bits: u8) -> Self {
        match bits {
            0 => Self::Control,
            1 => Self::Isochronous,
            2 => Self::Bulk,
            _ => Self::Interrupt,
        }
    }
}

/// The fixed part of the HID descriptor: HID 1.11 §6.2.1.
///
/// It is followed by `b_num_descriptors` [`ClassDescriptor`]s, the first of
/// which is always the report descriptor.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned,
)]
#[repr(C)]
pub struct HidDescriptor {
    /// Size of this descriptor in bytes, the class descriptors included.
    pub b_length: u8,
    /// [`DescriptorType::HID`].
    pub b_descriptor_type: DescriptorType,
    /// The HID specification release the device complies with, in BCD.
    pub bcd_hid: U16,
    /// The country the hardware is localized for; zero for none.
    pub b_country_code: u8,
    /// Number of class descriptors that follow; at least one.
    pub b_num_descriptors: u8,
}

const _: () = assert!(size_of::<HidDescriptor>() == 6);

/// One class descriptor a HID descriptor lists: HID 1.11 §6.2.1, from
/// offset 6 in steps of three bytes.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned,
)]
#[repr(C)]
pub struct ClassDescriptor {
    /// The class descriptor's type: [`DescriptorType::REPORT`] or
    /// [`DescriptorType::PHYSICAL`].
    pub b_descriptor_type: DescriptorType,
    /// Its total length in bytes.
    pub w_descriptor_length: U16,
}

const _: () = assert!(size_of::<ClassDescriptor>() == 3);

/// A string descriptor: USB 2.0 §9.6.7, Tables 9-15 and 9-16.
///
/// String zero holds the languages the device supports, one `LANGID` per
/// code unit; every other string is UTF-16LE text. Neither is terminated:
/// the length is `bLength` less the two header bytes.
#[derive(Debug, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
pub struct StringDescriptor {
    /// Size of this descriptor in bytes.
    pub b_length: u8,
    /// [`DescriptorType::STRING`].
    pub b_descriptor_type: DescriptorType,
    /// The code units.
    pub b_string: [U16],
}

impl StringDescriptor {
    /// The string descriptor at the start of `bytes`.
    ///
    /// A buffer cut short of `bLength` gives the code units it holds, so that
    /// a prefix reads as a prefix of the string; `b_length` still says what
    /// the device gave. Half a code unit at the end is dropped.
    ///
    /// # Errors
    ///
    /// [`StringError::Truncated`] for a buffer shorter than the header,
    /// [`StringError::NotString`] for another descriptor, and
    /// [`StringError::Malformed`] for a length shorter than the header.
    pub fn from_bytes(bytes: &[u8]) -> Result<&Self, StringError> {
        let [length, kind, ..] = *bytes else {
            return Err(StringError::Truncated);
        };
        let kind = DescriptorType::new(kind);
        if kind != DescriptorType::STRING {
            return Err(StringError::NotString { kind });
        }
        let length = usize::from(length).min(bytes.len());
        if length < size_of::<U16>() {
            return Err(StringError::Malformed);
        }
        let whole = length - length % size_of::<U16>();
        Self::ref_from_bytes(&bytes[..whole]).map_err(|_| StringError::Malformed)
    }

    /// The string as text, in at most `N` bytes of UTF-8.
    ///
    /// The code units are UTF-16LE: a surrogate pair is one character, and a
    /// surrogate without its other half is U+FFFD. Text longer than `N` bytes
    /// ends at the last character that fits.
    #[must_use]
    pub fn text<const N: usize>(&self) -> heapless::String<N> {
        let mut text = heapless::String::new();
        let units = self.b_string.iter().map(|unit| unit.get());
        for character in char::decode_utf16(units) {
            if text
                .push(character.unwrap_or(char::REPLACEMENT_CHARACTER))
                .is_err()
            {
                break;
            }
        }
        text
    }
}

/// Why a buffer does not start with a string descriptor.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum StringError {
    /// The buffer is shorter than a descriptor's header.
    #[error("the buffer is shorter than a descriptor header")]
    Truncated,
    /// The descriptor is not a string descriptor.
    #[error("the descriptor is of type {kind:?}, not a string")]
    NotString {
        /// The type it is.
        kind: DescriptorType,
    },
    /// The descriptor gives a length shorter than its own header.
    #[error("the string descriptor is shorter than its header")]
    Malformed,
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use zerocopy::FromBytes;

    use super::{
        ClassDescriptor, ConfigurationDescriptor, DescriptorType, DeviceDescriptor,
        EndpointAddress, EndpointAttributes, EndpointDescriptor, HidDescriptor,
        InterfaceDescriptor, Interval, MaxPacketSize, Speed, StringDescriptor, StringError,
        TransferType,
    };
    use crate::{Direction, fixtures};

    #[test]
    fn endpoint_address_bits_sit_where_table_9_13_puts_them() {
        let number = (
            EndpointAddress::ENDPOINT_NUMBER_OFFSET,
            EndpointAddress::ENDPOINT_NUMBER_BITS,
        );
        let direction = (
            EndpointAddress::DIRECTION_OFFSET,
            EndpointAddress::DIRECTION_BITS,
        );
        assert_eq!(number, (0, 4));
        assert_eq!(direction, (7, 1));
    }

    #[test]
    fn endpoint_attribute_bits_sit_where_table_9_13_puts_them() {
        let transfer = (
            EndpointAttributes::TRANSFER_TYPE_OFFSET,
            EndpointAttributes::TRANSFER_TYPE_BITS,
        );
        let synchronization = (
            EndpointAttributes::SYNCHRONIZATION_TYPE_OFFSET,
            EndpointAttributes::SYNCHRONIZATION_TYPE_BITS,
        );
        let usage = (
            EndpointAttributes::USAGE_TYPE_OFFSET,
            EndpointAttributes::USAGE_TYPE_BITS,
        );
        assert_eq!(transfer, (0, 2));
        assert_eq!(synchronization, (2, 2));
        assert_eq!(usage, (4, 2));
    }

    #[test]
    fn packet_size_bits_sit_where_table_9_13_puts_them() {
        let size = (
            MaxPacketSize::MAX_PACKET_SIZE_OFFSET,
            MaxPacketSize::MAX_PACKET_SIZE_BITS,
        );
        let additional = (
            MaxPacketSize::ADDITIONAL_TRANSACTIONS_OFFSET,
            MaxPacketSize::ADDITIONAL_TRANSACTIONS_BITS,
        );
        assert_eq!(size, (0, 11));
        assert_eq!(additional, (11, 2));
    }

    #[test]
    fn the_appendix_e_device_descriptor_reads_field_by_field() {
        let device = DeviceDescriptor::read_from_bytes(&fixtures::APPENDIX_E_DEVICE)
            .expect("a device descriptor is 18 bytes");
        assert_eq!(device.b_length, 18);
        assert_eq!(device.b_descriptor_type, DescriptorType::DEVICE);
        assert_eq!(device.bcd_usb.get(), 0x0100);
        assert_eq!(device.b_device_class, 0);
        assert_eq!(device.b_max_packet_size0, 8);
        assert_eq!(device.id_vendor.get(), 0xFFFF);
        assert_eq!(device.id_product.get(), 0x0001);
        assert_eq!(device.bcd_device.get(), 0x0100);
        assert_eq!(device.i_manufacturer, 0x04);
        assert_eq!(device.i_product, 0x0E);
        assert_eq!(device.i_serial_number, 0x30);
        assert_eq!(device.b_num_configurations, 1);
    }

    #[test]
    fn the_appendix_e_configuration_reads_descriptor_by_descriptor() {
        let bytes = &fixtures::APPENDIX_E_CONFIGURATION;
        let (configuration, mut rest) =
            ConfigurationDescriptor::read_from_prefix(bytes).expect("the header is 9 bytes");
        assert_eq!(
            configuration.b_descriptor_type,
            DescriptorType::CONFIGURATION
        );
        assert_eq!(usize::from(configuration.w_total_length.get()), bytes.len());
        assert_eq!(configuration.b_num_interfaces, 2);
        assert_eq!(configuration.b_configuration_value, 1);
        assert_eq!(configuration.bm_attributes, 0b1010_0000);
        assert_eq!(configuration.b_max_power, 0x32);

        // E.3 to E.5, the keyboard, then E.7 to E.9, the mouse.
        for (number, protocol, report_length, endpoint) in [(0, 1, 0x3F, 1), (1, 2, 0x32, 2)] {
            let (interface, after) =
                InterfaceDescriptor::read_from_prefix(rest).expect("an interface is 9 bytes");
            assert_eq!(interface.b_descriptor_type, DescriptorType::INTERFACE);
            assert_eq!(interface.b_interface_number, number);
            assert_eq!(interface.b_alternate_setting, 0);
            assert_eq!(interface.b_num_endpoints, 1);
            assert_eq!(interface.b_interface_class, 3);
            assert_eq!(interface.b_interface_sub_class, 1);
            assert_eq!(interface.b_interface_protocol, protocol);

            let (hid, after) =
                HidDescriptor::read_from_prefix(after).expect("a HID header is 6 bytes");
            assert_eq!(hid.b_length, 9);
            assert_eq!(hid.b_descriptor_type, DescriptorType::HID);
            assert_eq!(hid.bcd_hid.get(), 0x0101);
            assert_eq!(hid.b_num_descriptors, 1);
            let (class, after) =
                ClassDescriptor::read_from_prefix(after).expect("a class descriptor is 3 bytes");
            assert_eq!(class.b_descriptor_type, DescriptorType::REPORT);
            assert_eq!(class.w_descriptor_length.get(), report_length);

            let (descriptor, after) =
                EndpointDescriptor::read_from_prefix(after).expect("an endpoint is 7 bytes");
            assert_eq!(descriptor.b_descriptor_type, DescriptorType::ENDPOINT);
            assert_eq!(descriptor.b_endpoint_address.endpoint_number(), endpoint);
            assert_eq!(descriptor.b_endpoint_address.direction(), Direction::In);
            assert_eq!(
                descriptor.bm_attributes.transfer_type(),
                TransferType::Interrupt
            );
            assert_eq!(descriptor.w_max_packet_size.max_packet_size(), 8);
            assert_eq!(descriptor.w_max_packet_size.additional_transactions(), 0);
            assert_eq!(descriptor.b_interval, 0x0A);
            rest = after;
        }
        assert!(rest.is_empty());
    }

    #[test]
    fn every_endpoint_attribute_byte_decodes() {
        for byte in 0..=u8::MAX {
            let attributes = EndpointAttributes::from_bits(byte);
            let transfer = match byte % 4 {
                0 => TransferType::Control,
                1 => TransferType::Isochronous,
                2 => TransferType::Bulk,
                _ => TransferType::Interrupt,
            };
            assert_eq!(attributes.transfer_type(), transfer, "{byte:#010b}");
            assert_eq!(
                attributes.synchronization_type(),
                (byte / 4) % 4,
                "{byte:#010b}"
            );
            assert_eq!(attributes.usage_type(), (byte / 16) % 4, "{byte:#010b}");
        }
    }

    #[test]
    fn a_high_speed_packet_size_carries_its_extra_transactions_in_bits_12_and_11() {
        // 1024 bytes and two additional transactions: 0001 0100 0000 0000.
        let size = MaxPacketSize::read_from_bytes(&[0x00, 0x14]).expect("two bytes");
        assert_eq!(size.max_packet_size(), 1024);
        assert_eq!(size.additional_transactions(), 2);
        // The reserved bits 15..13 are ignored.
        let size = MaxPacketSize::read_from_bytes(&[0x40, 0xE0]).expect("two bytes");
        assert_eq!(size.max_packet_size(), 64);
        assert_eq!(size.additional_transactions(), 0);
    }

    #[test]
    fn intervals_follow_table_9_13_and_xhci_table_6_12() {
        const CONTROL: u8 = 0;
        const ISOCHRONOUS: u8 = 1;
        const BULK: u8 = 2;
        const INTERRUPT: u8 = 3;
        let rows = [
            // Full- and low-speed interrupt: 1 to 255 frames.
            (INTERRUPT, Speed::Low, 0, None),
            (INTERRUPT, Speed::Low, 1, Some(1000)),
            (INTERRUPT, Speed::Full, 10, Some(10_000)),
            (INTERRUPT, Speed::Full, 255, Some(255_000)),
            // Full-speed isochronous: 2^(n-1) frames for n from 1 to 16.
            (ISOCHRONOUS, Speed::Full, 0, None),
            (ISOCHRONOUS, Speed::Full, 1, Some(1000)),
            (ISOCHRONOUS, Speed::Full, 16, Some(32_768_000)),
            (ISOCHRONOUS, Speed::Full, 17, None),
            (ISOCHRONOUS, Speed::Low, 1, None),
            // High speed and SuperSpeed: 2^(n-1) microframes.
            (INTERRUPT, Speed::High, 0, None),
            (INTERRUPT, Speed::High, 1, Some(125)),
            (INTERRUPT, Speed::High, 4, Some(1000)),
            (INTERRUPT, Speed::Super, 16, Some(4_096_000)),
            (ISOCHRONOUS, Speed::High, 17, None),
            (ISOCHRONOUS, Speed::Super, 1, Some(125)),
            // Bulk and control endpoints have no period.
            (BULK, Speed::High, 1, None),
            (BULK, Speed::Full, 1, None),
            (CONTROL, Speed::Full, 1, None),
        ];
        for (transfer, speed, interval, micros) in rows {
            let endpoint = EndpointDescriptor::read_from_bytes(&[
                0x07, 0x05, 0x81, transfer, 0x08, 0x00, interval,
            ])
            .expect("an endpoint is 7 bytes");
            assert_eq!(
                endpoint.interval(speed).map(Interval::micros),
                micros,
                "{transfer} {speed:?} {interval}"
            );
        }
    }

    #[test]
    fn an_endpoint_address_ignores_its_reserved_bits() {
        let address = EndpointAddress::from_bits(0b1111_0011);
        assert_eq!(address.endpoint_number(), 3);
        assert_eq!(address.direction(), Direction::In);
        let address = EndpointAddress::from_bits(0b0111_1111);
        assert_eq!(address.endpoint_number(), 15);
        assert_eq!(address.direction(), Direction::Out);
    }

    #[test]
    fn a_string_descriptor_is_its_header_and_code_units() {
        // E.11: string zero, holding the one LANGID 0x0009.
        let languages =
            StringDescriptor::ref_from_bytes(&[0x04, 0x03, 0x09, 0x00]).expect("whole code units");
        assert_eq!(languages.b_length, 4);
        assert_eq!(languages.b_descriptor_type, DescriptorType::STRING);
        assert_eq!(languages.b_string.len(), 1);
        assert_eq!(languages.b_string[0].get(), 0x0009);
        // Half a code unit is not a string descriptor.
        assert!(StringDescriptor::ref_from_bytes(&[0x03, 0x03, 0x41]).is_err());
    }

    /// A string descriptor holding `text`, as a device would send it.
    fn string(text: &str) -> Vec<u8> {
        let mut bytes = Vec::from([0, 0x03]);
        bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        bytes[0] = u8::try_from(bytes.len()).expect("a short string");
        bytes
    }

    #[test]
    fn the_appendix_e_strings_decode() {
        // E.11: the manufacturer, product and serial number.
        for text in ["ACME", "Locator Keyboard", "ABC123"] {
            let bytes = string(text);
            let descriptor = StringDescriptor::from_bytes(&bytes).expect("a string descriptor");
            assert_eq!(descriptor.text::<64>(), text);
        }
        assert_eq!(string("Locator Keyboard")[0], 0x22);
    }

    #[test]
    fn surrogates_pair_into_one_character_and_a_lone_one_is_replaced() {
        // U+1F5B1 is the pair D83D DDB1; D800 alone is half of one.
        let bytes = [0x0A, 0x03, 0x3D, 0xD8, 0xB1, 0xDD, 0x00, 0xD8, 0x41, 0x00];
        let descriptor = StringDescriptor::from_bytes(&bytes).expect("a string descriptor");
        assert_eq!(descriptor.text::<16>(), "\u{1F5B1}\u{FFFD}A");
    }

    #[test]
    fn text_longer_than_its_room_ends_at_a_whole_character() {
        let bytes = string("Locator Keyboard");
        let descriptor = StringDescriptor::from_bytes(&bytes).expect("a string descriptor");
        assert_eq!(descriptor.text::<7>(), "Locator");
        // U+00E9 takes two bytes of UTF-8.
        let bytes = string("\u{E9}t\u{E9}");
        let descriptor = StringDescriptor::from_bytes(&bytes).expect("a string descriptor");
        assert_eq!(descriptor.text::<4>(), "\u{E9}t");
        assert_eq!(descriptor.text::<1>(), "");
    }

    #[test]
    fn a_cut_short_string_reads_as_its_prefix() {
        let bytes = string("ACME");
        for length in 2..=bytes.len() {
            let descriptor =
                StringDescriptor::from_bytes(&bytes[..length]).expect("a string descriptor");
            assert_eq!(descriptor.b_length, 10, "{length} bytes");
            assert_eq!(
                descriptor.text::<8>(),
                &"ACME"[..(length - 2) / 2],
                "{length} bytes"
            );
        }
        // An odd length drops the half code unit.
        let odd = [0x05, 0x03, 0x41, 0x00, 0x42];
        let descriptor = StringDescriptor::from_bytes(&odd).expect("a string descriptor");
        assert_eq!(descriptor.text::<8>(), "A");
    }

    #[test]
    fn a_buffer_that_is_not_a_string_descriptor_is_refused() {
        assert_eq!(
            StringDescriptor::from_bytes(&[0x04]).err(),
            Some(StringError::Truncated)
        );
        assert_eq!(
            StringDescriptor::from_bytes(&fixtures::APPENDIX_E_DEVICE).err(),
            Some(StringError::NotString {
                kind: DescriptorType::DEVICE
            })
        );
        for length in [0, 1] {
            assert_eq!(
                StringDescriptor::from_bytes(&[length, 0x03, 0x41, 0x00]).err(),
                Some(StringError::Malformed)
            );
        }
    }

    #[test]
    fn a_descriptor_type_keeps_a_value_nothing_here_knows() {
        let companion = DescriptorType::new(0x30);
        assert_eq!(companion.code(), 0x30);
        for known in [
            DescriptorType::DEVICE,
            DescriptorType::CONFIGURATION,
            DescriptorType::STRING,
            DescriptorType::INTERFACE,
            DescriptorType::ENDPOINT,
            DescriptorType::DEVICE_QUALIFIER,
            DescriptorType::OTHER_SPEED_CONFIGURATION,
            DescriptorType::INTERFACE_POWER,
            DescriptorType::HID,
            DescriptorType::REPORT,
            DescriptorType::PHYSICAL,
        ] {
            assert_ne!(companion, known);
            assert_eq!(DescriptorType::new(known.code()), known);
        }
    }
}
