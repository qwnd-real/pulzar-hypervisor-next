//! What a setup packet asks for, as far as the layer needs to know.
//!
//! The layer watches a guest's control transfers to learn what a device is
//! and how it was configured. Only a handful of requests teach it anything:
//! the descriptor reads, the configuration and interface selections, and the
//! HID class requests that change how a device reports. Those are named;
//! every other request — standard, class or vendor — is
//! [`Request::Other`], which is never an error.
//!
//! # A request that breaks its definition is `Other`
//!
//! Each request fixes some of its fields: which direction it moves data,
//! whom it addresses, which parameters must be zero. USB 2.0 leaves what a
//! device does with a request that breaks those rules unspecified (§9.4.6,
//! §9.4.7, §9.4.10), so nothing can be learned from one, and it classifies
//! as [`Request::Other`] rather than as the request it resembles. The one
//! field never checked is the direction of a request without a data stage,
//! which the device ignores (§9.3.1).
//!
//! # HID requests are only HID requests on a HID interface
//!
//! Class request codes are defined per class, and other classes reuse the
//! numbers HID uses. A class request to an interface is classified here by
//! its bits alone; whether the interface it names is a HID interface is for
//! the caller to check against the device's configuration.

use crate::{
    descriptor::DescriptorType,
    setup::{Direction, Recipient, RequestKind, SetupPacket},
};

/// A request the layer learns from, or [`Request::Other`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// `GET_DESCRIPTOR` (USB 2.0 §9.4.3, and HID 1.11 §7.1.1 for the HID
    /// class descriptors).
    GetDescriptor(DescriptorRequest),
    /// `SET_ADDRESS` (USB 2.0 §9.4.6). An xHCI controller issues this itself
    /// and refuses it from software, so it never reaches a device through one.
    SetAddress,
    /// `SET_CONFIGURATION` (USB 2.0 §9.4.7): the configuration whose
    /// `bConfigurationValue` this is, or zero for none.
    SetConfiguration(u8),
    /// `SET_INTERFACE` (USB 2.0 §9.4.10).
    SetInterface {
        /// `bInterfaceNumber` of the interface.
        interface: u8,
        /// `bAlternateSetting` it switches to.
        alternate: u8,
    },
    /// HID `GET_REPORT` (HID 1.11 §7.2.1).
    GetReport {
        /// Which report.
        report: ReportSelector,
        /// The interface it is asked of.
        interface: u8,
    },
    /// HID `SET_REPORT` (HID 1.11 §7.2.2).
    SetReport {
        /// Which report.
        report: ReportSelector,
        /// The interface it is sent to.
        interface: u8,
    },
    /// HID `GET_IDLE` (HID 1.11 §7.2.3).
    GetIdle {
        /// The input report, or zero for every report of the interface.
        report_id: u8,
        /// The interface it is asked of.
        interface: u8,
    },
    /// HID `SET_IDLE` (HID 1.11 §7.2.4).
    SetIdle {
        /// The rate set.
        rate: IdleRate,
        /// The input report it applies to, or zero for every report of the
        /// interface.
        report_id: u8,
        /// The interface it is sent to.
        interface: u8,
    },
    /// HID `GET_PROTOCOL` (HID 1.11 §7.2.5).
    GetProtocol {
        /// The interface it is asked of.
        interface: u8,
    },
    /// HID `SET_PROTOCOL` (HID 1.11 §7.2.6).
    SetProtocol {
        /// The interface it is sent to.
        interface: u8,
        /// The protocol it switches to.
        protocol: Protocol,
    },
    /// Anything else: a request the layer learns nothing from, or one that
    /// breaks its own definition.
    Other,
}

impl Request {
    /// What `setup` asks for.
    #[must_use]
    pub fn classify(setup: SetupPacket) -> Self {
        let fields = Fields::new(setup);
        match setup.bm_request_type.kind() {
            RequestKind::Standard => Self::standard(&fields),
            RequestKind::Class => Self::hid(&fields),
            RequestKind::Vendor | RequestKind::Reserved => None,
        }
        .unwrap_or(Self::Other)
    }

    /// The standard request `fields` make, or `None` for [`Request::Other`].
    fn standard(fields: &Fields) -> Option<Self> {
        match (fields.recipient, fields.request) {
            (Recipient::Device, standard::GET_DESCRIPTOR) if fields.moves(Direction::In) => {
                fields.device_descriptor().map(Self::GetDescriptor)
            }
            (Recipient::Interface, standard::GET_DESCRIPTOR) if fields.moves(Direction::In) => {
                fields.class_descriptor().map(Self::GetDescriptor)
            }
            (Recipient::Device, standard::SET_ADDRESS) => {
                (fields.value <= MAX_ADDRESS && fields.index == 0 && fields.length == 0)
                    .then_some(Self::SetAddress)
            }
            (Recipient::Device, standard::SET_CONFIGURATION) => {
                (fields.value_high == 0 && fields.index == 0 && fields.length == 0)
                    .then_some(Self::SetConfiguration(fields.value_low))
            }
            (Recipient::Interface, standard::SET_INTERFACE) if fields.length == 0 => {
                Some(Self::SetInterface {
                    interface: fields.interface()?,
                    // `bAlternateSetting` is one byte: a wider value names no
                    // alternate setting, which the device refuses.
                    alternate: u8::try_from(fields.value).ok()?,
                })
            }
            _ => None,
        }
    }

    /// The HID class request `fields` make, or `None` for [`Request::Other`].
    fn hid(fields: &Fields) -> Option<Self> {
        if fields.recipient != Recipient::Interface {
            return None;
        }
        let interface = fields.interface()?;
        match fields.request {
            hid::GET_REPORT if fields.moves(Direction::In) => Some(Self::GetReport {
                report: ReportSelector::new(fields.value_high, fields.value_low)?,
                interface,
            }),
            hid::SET_REPORT if fields.moves(Direction::Out) => Some(Self::SetReport {
                report: ReportSelector::new(fields.value_high, fields.value_low)?,
                interface,
            }),
            hid::GET_IDLE if fields.moves(Direction::In) && fields.value_high == 0 => {
                Some(Self::GetIdle {
                    report_id: fields.value_low,
                    interface,
                })
            }
            hid::SET_IDLE if fields.length == 0 => Some(Self::SetIdle {
                rate: IdleRate::new(fields.value_high),
                report_id: fields.value_low,
                interface,
            }),
            hid::GET_PROTOCOL if fields.moves(Direction::In) && fields.value == 0 => {
                Some(Self::GetProtocol { interface })
            }
            hid::SET_PROTOCOL if fields.length == 0 => {
                let protocol = match fields.value {
                    protocol::BOOT => Protocol::Boot,
                    protocol::REPORT => Protocol::Report,
                    _ => return None,
                };
                Some(Self::SetProtocol {
                    interface,
                    protocol,
                })
            }
            _ => None,
        }
    }
}

/// A setup packet's fields, split the way requests use them.
struct Fields {
    recipient: Recipient,
    direction: Direction,
    request: u8,
    value: u16,
    value_low: u8,
    value_high: u8,
    index: u16,
    length: u16,
}

impl Fields {
    fn new(setup: SetupPacket) -> Self {
        let value = setup.w_value.get();
        let [value_low, value_high] = value.to_le_bytes();
        Self {
            recipient: setup.bm_request_type.recipient(),
            direction: setup.bm_request_type.direction(),
            request: setup.b_request,
            value,
            value_low,
            value_high,
            index: setup.w_index.get(),
            length: setup.w_length.get(),
        }
    }

    /// Whether a data stage, if there is one, moves in `direction`. The
    /// direction of a request without one is ignored (USB 2.0 §9.3.1).
    fn moves(&self, direction: Direction) -> bool {
        self.length == 0 || self.direction == direction
    }

    /// The interface `wIndex` names: its low byte, the high byte being
    /// reserved and zero (USB 2.0 Figure 9-3).
    fn interface(&self) -> Option<u8> {
        u8::try_from(self.index).ok()
    }

    /// The standard descriptor a `GET_DESCRIPTOR` to the device asks for.
    ///
    /// The index selects among configurations and strings and is zero for
    /// the rest; `wIndex` is a language for strings and zero for the rest
    /// (USB 2.0 §9.4.3).
    fn device_descriptor(&self) -> Option<DescriptorRequest> {
        let (index, language) = (self.value_low, self.index);
        Some(match DescriptorType::new(self.value_high) {
            DescriptorType::DEVICE if index == 0 && language == 0 => DescriptorRequest::Device,
            DescriptorType::CONFIGURATION if language == 0 => {
                DescriptorRequest::Configuration(index)
            }
            DescriptorType::STRING => DescriptorRequest::String { index, language },
            DescriptorType::DEVICE_QUALIFIER if index == 0 && language == 0 => {
                DescriptorRequest::DeviceQualifier
            }
            DescriptorType::OTHER_SPEED_CONFIGURATION if language == 0 => {
                DescriptorRequest::OtherSpeedConfiguration(index)
            }
            _ => return None,
        })
    }

    /// The HID class descriptor a `GET_DESCRIPTOR` to an interface asks for.
    ///
    /// The index selects a physical descriptor set and is zero for the other
    /// class descriptors (HID 1.11 §7.1.1).
    fn class_descriptor(&self) -> Option<DescriptorRequest> {
        let interface = self.interface()?;
        let index = self.value_low;
        Some(match DescriptorType::new(self.value_high) {
            DescriptorType::HID if index == 0 => DescriptorRequest::Hid { interface },
            DescriptorType::REPORT if index == 0 => DescriptorRequest::Report { interface },
            DescriptorType::PHYSICAL => DescriptorRequest::Physical {
                interface,
                set: index,
            },
            _ => return None,
        })
    }
}

/// Which descriptor a `GET_DESCRIPTOR` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DescriptorRequest {
    /// The device descriptor (USB 2.0 §9.6.1).
    Device,
    /// The configuration descriptor with this index, followed by everything
    /// it contains (USB 2.0 §9.4.3). The index counts configurations from
    /// zero; it is not their `bConfigurationValue`.
    Configuration(u8),
    /// A string descriptor (USB 2.0 §9.6.7).
    String {
        /// Which string; zero asks for the languages the device supports.
        index: u8,
        /// The language, as a USB `LANGID`.
        language: u16,
    },
    /// The device qualifier descriptor (USB 2.0 §9.6.2).
    DeviceQualifier,
    /// The other-speed configuration descriptor with this index
    /// (USB 2.0 §9.6.4).
    OtherSpeedConfiguration(u8),
    /// The HID descriptor of an interface (HID 1.11 §6.2.1).
    Hid {
        /// The interface's number.
        interface: u8,
    },
    /// The report descriptor of an interface (HID 1.11 §6.2.2).
    Report {
        /// The interface's number.
        interface: u8,
    },
    /// A physical descriptor set of an interface (HID 1.11 §6.2.3).
    Physical {
        /// The interface's number.
        interface: u8,
        /// The set; zero asks for how many sets there are.
        set: u8,
    },
}

/// Which report a `GET_REPORT` or `SET_REPORT` names (HID 1.11 §7.2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReportSelector {
    /// Input, output or feature.
    pub kind: ReportKind,
    /// The report's ID, or zero on an interface that does not use report IDs.
    pub id: u8,
}

impl ReportSelector {
    /// The report named by the high byte of `wValue`, its type, and the low
    /// byte, its ID; `None` for a reserved type.
    const fn new(kind: u8, id: u8) -> Option<Self> {
        let kind = match kind {
            report::INPUT => ReportKind::Input,
            report::OUTPUT => ReportKind::Output,
            report::FEATURE => ReportKind::Feature,
            _ => return None,
        };
        Some(Self { kind, id })
    }
}

/// The three kinds of HID report (HID 1.11 §7.2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportKind {
    /// Sent by the device: what its controls read.
    Input,
    /// Sent to the device: what its outputs should show.
    Output,
    /// Either way: how the device is set up.
    Feature,
}

/// Which report format a boot-capable HID interface uses (HID 1.11 §7.2.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// The fixed boot report of HID 1.11 Appendix B.
    Boot,
    /// The reports its report descriptor describes.
    Report,
}

/// How long an interface stays silent while its report does not change
/// (HID 1.11 §7.2.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdleRate(u8);

impl IdleRate {
    /// Milliseconds per unit of the rate.
    const MILLIS_PER_UNIT: u16 = 4;

    /// The rate the upper byte of `wValue` sets.
    #[must_use]
    pub const fn new(raw: u8) -> Self {
        Self(raw)
    }

    /// The rate as the request carries it.
    #[must_use]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// How long an unchanged report is held back, or `None` when it is held
    /// back until it changes. Mice should start that way (HID 1.11 §7.2.4).
    #[must_use]
    pub fn millis(self) -> Option<u16> {
        (self.0 != 0).then(|| u16::from(self.0) * Self::MILLIS_PER_UNIT)
    }
}

/// The highest address a device can be given (USB 2.0 §9.4.6).
const MAX_ADDRESS: u16 = 127;

/// Standard request codes the layer learns from (USB 2.0 Table 9-4).
mod standard {
    /// `SET_ADDRESS`.
    pub(super) const SET_ADDRESS: u8 = 5;
    /// `GET_DESCRIPTOR`.
    pub(super) const GET_DESCRIPTOR: u8 = 6;
    /// `SET_CONFIGURATION`.
    pub(super) const SET_CONFIGURATION: u8 = 9;
    /// `SET_INTERFACE`.
    pub(super) const SET_INTERFACE: u8 = 11;
}

/// HID class request codes (HID 1.11 §7.2).
mod hid {
    /// `GET_REPORT`.
    pub(super) const GET_REPORT: u8 = 0x01;
    /// `GET_IDLE`.
    pub(super) const GET_IDLE: u8 = 0x02;
    /// `GET_PROTOCOL`.
    pub(super) const GET_PROTOCOL: u8 = 0x03;
    /// `SET_REPORT`.
    pub(super) const SET_REPORT: u8 = 0x09;
    /// `SET_IDLE`.
    pub(super) const SET_IDLE: u8 = 0x0A;
    /// `SET_PROTOCOL`.
    pub(super) const SET_PROTOCOL: u8 = 0x0B;
}

/// Report types in the high byte of `wValue` (HID 1.11 §7.2.1).
mod report {
    /// Input.
    pub(super) const INPUT: u8 = 0x01;
    /// Output.
    pub(super) const OUTPUT: u8 = 0x02;
    /// Feature.
    pub(super) const FEATURE: u8 = 0x03;
}

/// Protocols in `wValue` of `SET_PROTOCOL` (HID 1.11 §7.2.6).
mod protocol {
    /// Boot protocol.
    pub(super) const BOOT: u16 = 0;
    /// Report protocol.
    pub(super) const REPORT: u16 = 1;
}

#[cfg(test)]
mod tests {
    use zerocopy::FromBytes;

    use super::{DescriptorRequest, IdleRate, Protocol, ReportKind, ReportSelector, Request};
    use crate::SetupPacket;

    /// The setup packet with these fields, in Table 9-2 order.
    fn setup(request_type: u8, request: u8, value: u16, index: u16, length: u16) -> SetupPacket {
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

    fn classify(request_type: u8, request: u8, value: u16, index: u16, length: u16) -> Request {
        Request::classify(setup(request_type, request, value, index, length))
    }

    #[test]
    fn every_row_of_table_9_3_classifies() {
        // One line per row and recipient of USB 2.0 Table 9-3, with the
        // parameters the table fixes and plausible values for the rest.
        let rows = [
            (0b0000_0000, 1, 1, 0, 0, Request::Other), // CLEAR_FEATURE
            (0b0000_0001, 1, 0, 2, 0, Request::Other),
            (0b0000_0010, 1, 0, 0x81, 0, Request::Other),
            (0b1000_0000, 8, 0, 0, 1, Request::Other), // GET_CONFIGURATION
            (
                0b1000_0000,
                6,
                0x0100,
                0,
                18,
                Request::GetDescriptor(DescriptorRequest::Device),
            ),
            (0b1000_0001, 10, 0, 1, 1, Request::Other), // GET_INTERFACE
            (0b1000_0000, 0, 0, 0, 2, Request::Other),  // GET_STATUS
            (0b1000_0001, 0, 0, 1, 2, Request::Other),
            (0b1000_0010, 0, 0, 0x81, 2, Request::Other),
            (0b0000_0000, 5, 7, 0, 0, Request::SetAddress),
            (0b0000_0000, 9, 1, 0, 0, Request::SetConfiguration(1)),
            (0b0000_0000, 7, 0x0200, 0, 34, Request::Other), // SET_DESCRIPTOR
            (0b0000_0000, 3, 1, 0, 0, Request::Other),       // SET_FEATURE
            (0b0000_0001, 3, 0, 2, 0, Request::Other),
            (0b0000_0010, 3, 0, 0x81, 0, Request::Other),
            (
                0b0000_0001,
                11,
                2,
                3,
                0,
                Request::SetInterface {
                    interface: 3,
                    alternate: 2,
                },
            ),
            (0b1000_0010, 12, 0, 0x81, 2, Request::Other), // SYNCH_FRAME
        ];
        for (request_type, request, value, index, length, expected) in rows {
            assert_eq!(
                classify(request_type, request, value, index, length),
                expected,
                "{request_type:#010b} {request}"
            );
        }
    }

    #[test]
    fn every_standard_descriptor_type_classifies() {
        let rows = [
            (0x0100, 0, Some(DescriptorRequest::Device)),
            (0x0200, 0, Some(DescriptorRequest::Configuration(0))),
            (0x0203, 0, Some(DescriptorRequest::Configuration(3))),
            (
                0x0300,
                0,
                Some(DescriptorRequest::String {
                    index: 0,
                    language: 0,
                }),
            ),
            (
                0x0302,
                0x0409,
                Some(DescriptorRequest::String {
                    index: 2,
                    language: 0x0409,
                }),
            ),
            (0x0600, 0, Some(DescriptorRequest::DeviceQualifier)),
            (
                0x0701,
                0,
                Some(DescriptorRequest::OtherSpeedConfiguration(1)),
            ),
            // Interface and endpoint descriptors are only returned inside a
            // configuration (USB 2.0 §9.4.3).
            (0x0400, 0, None),
            (0x0500, 0, None),
            (0x0800, 0, None),
            // Class descriptors are requested of an interface, not the device.
            (0x2200, 0, None),
            // A non-zero index where only zero is allowed, and a language
            // where none is.
            (0x0101, 0, None),
            (0x0100, 0x0409, None),
            (0x0200, 0x0409, None),
            (0x0601, 0, None),
        ];
        for (value, index, expected) in rows {
            assert_eq!(
                classify(0x80, 6, value, index, 255),
                expected.map_or(Request::Other, Request::GetDescriptor),
                "{value:#06x} {index:#06x}"
            );
        }
    }

    #[test]
    fn hid_class_descriptors_are_requested_of_an_interface() {
        // HID 1.11 §7.1.1: bmRequestType 10000001, wIndex the interface.
        let rows = [
            (0x2100, 2, Some(DescriptorRequest::Hid { interface: 2 })),
            (0x2200, 0, Some(DescriptorRequest::Report { interface: 0 })),
            (
                0x2300,
                1,
                Some(DescriptorRequest::Physical {
                    interface: 1,
                    set: 0,
                }),
            ),
            (
                0x2302,
                1,
                Some(DescriptorRequest::Physical {
                    interface: 1,
                    set: 2,
                }),
            ),
            // Only a physical descriptor has an index.
            (0x2101, 0, None),
            (0x2201, 0, None),
            // The reserved class descriptor types, and a standard descriptor.
            (0x2400, 0, None),
            (0x0100, 0, None),
            // The high byte of an interface's wIndex is reserved.
            (0x2200, 0x0100, None),
        ];
        for (value, index, expected) in rows {
            assert_eq!(
                classify(0x81, 6, value, index, 0x40),
                expected.map_or(Request::Other, Request::GetDescriptor),
                "{value:#06x} {index:#06x}"
            );
        }
    }

    /// A report selector, for the expected side of a table.
    const fn report(kind: ReportKind, id: u8) -> ReportSelector {
        ReportSelector { kind, id }
    }

    #[test]
    fn every_hid_class_request_reading_from_the_device_classifies() {
        // HID 1.11 §7.2: bmRequestType 10100001.
        let rows = [
            (
                0x01,
                0x0100,
                1,
                8,
                Request::GetReport {
                    report: report(ReportKind::Input, 0),
                    interface: 1,
                },
            ),
            (
                0x01,
                0x0302,
                1,
                2,
                Request::GetReport {
                    report: report(ReportKind::Feature, 2),
                    interface: 1,
                },
            ),
            (
                0x02,
                0x0003,
                0,
                1,
                Request::GetIdle {
                    report_id: 3,
                    interface: 0,
                },
            ),
            (0x03, 0, 0, 1, Request::GetProtocol { interface: 0 }),
            // The reserved request codes 0x04 to 0x08.
            (0x04, 0, 0, 1, Request::Other),
            (0x08, 0, 0, 1, Request::Other),
        ];
        for (request, value, index, length, expected) in rows {
            assert_eq!(
                classify(0xA1, request, value, index, length),
                expected,
                "{request:#04x} {value:#06x}"
            );
        }
    }

    #[test]
    fn every_hid_class_request_writing_to_the_device_classifies() {
        // HID 1.11 §7.2: bmRequestType 00100001.
        let rows = [
            (
                0x09,
                0x0302,
                1,
                2,
                Request::SetReport {
                    report: report(ReportKind::Feature, 2),
                    interface: 1,
                },
            ),
            (
                0x09,
                0x0200,
                0,
                1,
                Request::SetReport {
                    report: report(ReportKind::Output, 0),
                    interface: 0,
                },
            ),
            (
                0x0A,
                0x7D00,
                0,
                0,
                Request::SetIdle {
                    rate: IdleRate::new(0x7D),
                    report_id: 0,
                    interface: 0,
                },
            ),
            (
                0x0B,
                0,
                0,
                0,
                Request::SetProtocol {
                    interface: 0,
                    protocol: Protocol::Boot,
                },
            ),
            (
                0x0B,
                1,
                2,
                0,
                Request::SetProtocol {
                    interface: 2,
                    protocol: Protocol::Report,
                },
            ),
            (0x05, 0, 0, 0, Request::Other),
        ];
        for (request, value, index, length, expected) in rows {
            assert_eq!(
                classify(0x21, request, value, index, length),
                expected,
                "{request:#04x} {value:#06x}"
            );
        }
    }

    #[test]
    fn a_request_that_breaks_its_definition_is_other() {
        let rows = [
            // SET_CONFIGURATION with the reserved upper byte of wValue set,
            // with wIndex, and with a data stage (USB 2.0 §9.4.7).
            (0x00, 9, 0x0101, 0, 0),
            (0x00, 9, 1, 1, 0),
            (0x00, 9, 1, 0, 1),
            // SET_ADDRESS beyond 127 (USB 2.0 §9.4.6).
            (0x00, 5, 128, 0, 0),
            // SET_INTERFACE with a data stage, and with an alternate setting
            // wider than a byte.
            (0x01, 11, 1, 0, 1),
            (0x01, 11, 0x0100, 0, 0),
            // GET_DESCRIPTOR reading towards the device, and addressed to an
            // endpoint.
            (0x00, 6, 0x0100, 0, 18),
            (0x82, 6, 0x0100, 0, 18),
            // A HID request to the device or an endpoint rather than an
            // interface, and with the vendor kind.
            (0xA0, 0x01, 0x0100, 0, 8),
            (0xA2, 0x01, 0x0100, 0, 8),
            (0xC1, 0x01, 0x0100, 0, 8),
            // GET_REPORT of the reserved report types 0 and 4, and
            // SET_REPORT reading.
            (0xA1, 0x01, 0x0000, 0, 8),
            (0xA1, 0x01, 0x0400, 0, 8),
            (0xA1, 0x09, 0x0300, 0, 8),
            // GET_IDLE with a duration, GET_PROTOCOL with a value,
            // SET_PROTOCOL with an unknown protocol, and SET_IDLE with data.
            (0xA1, 0x02, 0x0100, 0, 1),
            (0xA1, 0x03, 1, 0, 1),
            (0x21, 0x0B, 2, 0, 0),
            (0x21, 0x0A, 0, 0, 1),
            // A HID request naming an interface in the reserved high byte.
            (0x21, 0x0B, 1, 0x0100, 0),
            // The reserved request kind and a reserved recipient.
            (0xE1, 0x01, 0x0100, 0, 8),
            (0x84, 6, 0x0100, 0, 18),
        ];
        for (request_type, request, value, index, length) in rows {
            assert_eq!(
                classify(request_type, request, value, index, length),
                Request::Other,
                "{request_type:#04x} {request} {value:#06x} {index:#06x} {length}"
            );
        }
    }

    #[test]
    fn without_a_data_stage_the_direction_bit_is_ignored() {
        // USB 2.0 §9.3.1: SET_CONFIGURATION and SET_PROTOCOL with D7 set.
        assert_eq!(classify(0x80, 9, 1, 0, 0), Request::SetConfiguration(1));
        assert_eq!(
            classify(0xA1, 0x0B, 1, 0, 0),
            Request::SetProtocol {
                interface: 0,
                protocol: Protocol::Report
            }
        );
        // With a data stage it is not.
        assert_eq!(classify(0x21, 0x01, 0x0100, 0, 8), Request::Other);
    }

    #[test]
    fn an_idle_rate_counts_four_milliseconds_and_zero_is_forever() {
        assert_eq!(IdleRate::new(0).millis(), None);
        assert_eq!(IdleRate::new(1).millis(), Some(4));
        assert_eq!(IdleRate::new(0x7D).millis(), Some(500));
        assert_eq!(IdleRate::new(u8::MAX).millis(), Some(1020));
        assert_eq!(IdleRate::new(0x7D).raw(), 0x7D);
    }
}
