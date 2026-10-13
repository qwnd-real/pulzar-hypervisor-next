//! What a device says about itself: its descriptors.
//!
//! Every descriptor starts with its own length and its type (USB 2.0 §9.5),
//! which is what lets a host step over the ones it does not understand.

/// The type of a descriptor: its second byte, and the high byte of `wValue`
/// in a request for it.
///
/// A newtype rather than an enum, so that a type nothing here knows —
/// class-specific, vendor-defined, from a later specification — keeps its
/// value and compares unequal to every known one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
