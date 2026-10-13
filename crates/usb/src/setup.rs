//! The eight bytes that open every control transfer.
//!
//! A control transfer starts with a setup packet saying what is asked, of
//! which part of the device, and how much data follows (USB 2.0 §9.3, Table
//! 9-2). A host controller is handed those eight bytes verbatim: the xHCI
//! Setup Stage TRB carries them as its parameter, the first byte in the lowest
//! bits (xHCI §4.11.2.2, Figure 4-14). So the packet is declared once, as the
//! bytes the specification lays out, and read from either place.
//!
//! Nothing here decides what a request *means*; that is
//! [`Request::classify`](crate::Request::classify).

use bitfield_struct::bitfield;
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout, Unaligned, little_endian::U16};

/// The setup packet of a control transfer: USB 2.0 §9.3, Table 9-2.
///
/// Field names are the specification's. Multi-byte fields are little-endian on
/// the wire (USB 2.0 §8.1), which the field types carry.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned,
)]
#[repr(C)]
pub struct SetupPacket {
    /// Which way the data stage moves, the kind of request and its recipient.
    pub bm_request_type: RequestType,
    /// The request itself, whose meaning depends on the kind
    /// (USB 2.0 §9.3.2).
    pub b_request: u8,
    /// A parameter of the request.
    pub w_value: U16,
    /// A parameter of the request, typically an interface or an endpoint.
    pub w_index: U16,
    /// Bytes in the data stage; zero means there is none.
    pub w_length: U16,
}

const _: () = assert!(size_of::<SetupPacket>() == 8);

impl SetupPacket {
    /// The packet a Setup Stage TRB carries in its parameter: Dwords 0 and 1
    /// of the TRB, read as one little-endian quadword (xHCI §6.4.1.2.1,
    /// Figure 6-9; the mapping is Figure 4-14).
    #[must_use]
    pub const fn from_trb_parameter(parameter: u64) -> Self {
        zerocopy::transmute!(parameter.to_le_bytes())
    }
}

/// `bmRequestType`: USB 2.0 §9.3.1, Table 9-2.
///
/// Read-only: the layer reads the requests a guest sends and never builds one,
/// so the type has no setters that could be handed a value that does not fit.
#[bitfield(u8, new = false, default = false)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct RequestType {
    /// D4..0: what the request is addressed to.
    #[bits(5, access = RO)]
    pub recipient: Recipient,
    /// D6..5: who defines the request.
    #[bits(2, access = RO)]
    pub kind: RequestKind,
    /// D7: which way the data stage moves.
    #[bits(1, access = RO)]
    pub direction: Direction,
}

/// Which way data moves on the bus.
///
/// One type for every place a direction is one bit, 1 meaning IN: D7 of
/// `bmRequestType` (USB 2.0 Table 9-2), bit 7 of an endpoint's address
/// (Table 9-13), and the DIR bit a host controller is handed with a control
/// transfer's data and status stages (xHCI Tables 6-29 and 6-31). USB names
/// directions from the host's side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Host to device (0).
    Out,
    /// Device to host (1).
    In,
}

impl Direction {
    /// The direction a one-bit field holds.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        if bits == 0 { Self::Out } else { Self::In }
    }

    /// The one-bit field that holds this direction.
    #[must_use]
    pub const fn into_bits(self) -> u8 {
        match self {
            Self::Out => 0,
            Self::In => 1,
        }
    }
}

/// Who defines a request: D6..5 of `bmRequestType` (USB 2.0 Table 9-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestKind {
    /// Defined by USB itself, in USB 2.0 §9.4 (0).
    Standard,
    /// Defined by a device class, such as HID (1).
    Class,
    /// Defined by the device's vendor (2).
    Vendor,
    /// Reserved (3).
    Reserved,
}

impl RequestKind {
    /// The kind a two-bit field holds.
    const fn from_bits(bits: u8) -> Self {
        match bits {
            0 => Self::Standard,
            1 => Self::Class,
            2 => Self::Vendor,
            _ => Self::Reserved,
        }
    }
}

/// What a request is addressed to: D4..0 of `bmRequestType` (USB 2.0 Table
/// 9-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recipient {
    /// The device as a whole (0).
    Device,
    /// The interface `wIndex` names (1).
    Interface,
    /// The endpoint `wIndex` names (2).
    Endpoint,
    /// Something else (3).
    Other,
    /// One of the reserved values 4 to 31, kept as it was.
    Reserved(u8),
}

impl Recipient {
    /// The recipient a five-bit field holds.
    const fn from_bits(bits: u8) -> Self {
        match bits {
            0 => Self::Device,
            1 => Self::Interface,
            2 => Self::Endpoint,
            3 => Self::Other,
            reserved => Self::Reserved(reserved),
        }
    }
}

#[cfg(test)]
mod tests {
    use zerocopy::IntoBytes;

    use super::{Direction, Recipient, RequestKind, RequestType, SetupPacket};

    #[test]
    fn request_type_fields_sit_where_table_9_2_puts_them() {
        // (first bit, width), from the D-numbers of Table 9-2.
        let recipient = (RequestType::RECIPIENT_OFFSET, RequestType::RECIPIENT_BITS);
        let kind = (RequestType::KIND_OFFSET, RequestType::KIND_BITS);
        let direction = (RequestType::DIRECTION_OFFSET, RequestType::DIRECTION_BITS);
        assert_eq!(recipient, (0, 5));
        assert_eq!(kind, (5, 2));
        assert_eq!(direction, (7, 1));
    }

    #[test]
    fn every_request_type_byte_decodes() {
        for byte in 0..=u8::MAX {
            let request_type = RequestType::from_bits(byte);
            let direction = if byte >= 0b1000_0000 {
                Direction::In
            } else {
                Direction::Out
            };
            let kind = match (byte / 0b10_0000) % 4 {
                0 => RequestKind::Standard,
                1 => RequestKind::Class,
                2 => RequestKind::Vendor,
                _ => RequestKind::Reserved,
            };
            let recipient = match byte % 0b10_0000 {
                0 => Recipient::Device,
                1 => Recipient::Interface,
                2 => Recipient::Endpoint,
                3 => Recipient::Other,
                reserved => Recipient::Reserved(reserved),
            };
            assert_eq!(request_type.direction(), direction, "{byte:#010b}");
            assert_eq!(request_type.kind(), kind, "{byte:#010b}");
            assert_eq!(request_type.recipient(), recipient, "{byte:#010b}");
        }
    }

    #[test]
    fn a_direction_is_written_back_as_the_bit_it_was_read_from() {
        assert_eq!(Direction::from_bits(0), Direction::Out);
        assert_eq!(Direction::from_bits(1), Direction::In);
        for direction in [Direction::Out, Direction::In] {
            assert_eq!(Direction::from_bits(direction.into_bits()), direction);
        }
    }

    #[test]
    fn a_trb_parameter_is_the_setup_bytes_in_order() {
        // GET_DESCRIPTOR(Configuration 0) for 9 bytes, as Figure 4-14 lays it
        // out: bmRequestType in bits 7:0, bRequest in 15:8, wValue in 31:16,
        // wIndex in 47:32 and wLength in 63:48.
        let setup = SetupPacket::from_trb_parameter(0x0009_0000_0200_0680);
        assert_eq!(
            setup.as_bytes(),
            [0x80, 0x06, 0x00, 0x02, 0x00, 0x00, 0x09, 0x00]
        );
        assert_eq!(setup.bm_request_type.direction(), Direction::In);
        assert_eq!(setup.bm_request_type.kind(), RequestKind::Standard);
        assert_eq!(setup.bm_request_type.recipient(), Recipient::Device);
        assert_eq!(setup.b_request, 6);
        assert_eq!(setup.w_value.get(), 0x0200);
        assert_eq!(setup.w_index.get(), 0);
        assert_eq!(setup.w_length.get(), 9);
    }
}
