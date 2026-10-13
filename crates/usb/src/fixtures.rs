//! Descriptors from the specifications, and setup packets, shared by the
//! tests.

use zerocopy::FromBytes;

use crate::SetupPacket;

/// The setup packet with these fields, in USB 2.0 Table 9-2 order.
pub(crate) fn setup(
    request_type: u8,
    request: u8,
    value: u16,
    index: u16,
    length: u16,
) -> SetupPacket {
    let [value_low, value_high] = value.to_le_bytes();
    let [index_low, index_high] = index.to_le_bytes();
    let [length_low, length_high] = length.to_le_bytes();
    let bytes = [
        request_type,
        request,
        value_low,
        value_high,
        index_low,
        index_high,
        length_low,
        length_high,
    ];
    SetupPacket::read_from_bytes(&bytes).expect("a setup packet is eight bytes")
}

/// The device descriptor of HID 1.11 Appendix E.1.
pub(crate) const APPENDIX_E_DEVICE: [u8; 18] = [
    0x12, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x08, 0xFF, 0xFF, 0x01, 0x00, 0x00, 0x01, 0x04, 0x0E,
    0x30, 0x01,
];

/// The configuration of HID 1.11 Appendix E.2 to E.9: a keyboard and a
/// mouse, each a boot interface with a HID descriptor and an interrupt IN
/// endpoint, 59 bytes in all.
pub(crate) const APPENDIX_E_CONFIGURATION: [u8; 59] = [
    // E.2 configuration
    0x09, 0x02, 0x3B, 0x00, 0x02, 0x01, 0x00, 0xA0, 0x32, //
    // E.3 interface 0: HID, boot, keyboard
    0x09, 0x04, 0x00, 0x00, 0x01, 0x03, 0x01, 0x01, 0x00, //
    // E.4 HID descriptor: release 1.01, one report descriptor of 0x3F bytes
    0x09, 0x21, 0x01, 0x01, 0x00, 0x01, 0x22, 0x3F, 0x00, //
    // E.5 endpoint 1 IN, interrupt, 8 bytes, every 10 frames
    0x07, 0x05, 0x81, 0x03, 0x08, 0x00, 0x0A, //
    // E.7 interface 1: HID, boot, mouse
    0x09, 0x04, 0x01, 0x00, 0x01, 0x03, 0x01, 0x02, 0x00, //
    // E.8 HID descriptor: release 1.01, one report descriptor of 0x32 bytes
    0x09, 0x21, 0x01, 0x01, 0x00, 0x01, 0x22, 0x32, 0x00, //
    // E.9 endpoint 2 IN, interrupt, 8 bytes, every 10 frames
    0x07, 0x05, 0x82, 0x03, 0x08, 0x00, 0x0A,
];
