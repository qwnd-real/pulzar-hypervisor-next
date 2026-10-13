//! A configuration descriptor as the interfaces, endpoints and HID
//! descriptors it holds.
//!
//! `GET_DESCRIPTOR(Configuration)` returns the configuration descriptor
//! followed by every interface descriptor, each followed by its endpoint
//! descriptors, with class and vendor descriptors after the standard ones
//! they extend (USB 2.0 §9.4.3). A HID interface's HID descriptor sits
//! between its interface and endpoint descriptors (HID 1.11 §7.1). So an
//! interface is its descriptor and everything up to the next interface
//! descriptor, and the tree is a view of the buffer it was read from:
//! nothing is copied, and nothing is limited but the buffer.
//!
//! Hosts commonly read the nine-byte header first, to learn the total
//! length, and then the whole configuration; and a guest's buffer may be cut
//! short. A tree can be built from any prefix that holds the header, and says
//! how much of the configuration it saw ([`Completeness`]). What it yields is
//! always the descriptors wholly inside the buffer.

use thiserror::Error;
use zerocopy::FromBytes;

use super::{
    ClassDescriptor, ConfigurationDescriptor, Descriptor, DescriptorType, DescriptorWalker,
    EndpointDescriptor, HID_CLASS, HidDescriptor, InterfaceDescriptor, WalkError,
};

/// A configuration, read from a buffer holding all or part of it.
#[derive(Clone, Copy, Debug)]
pub struct ConfigTree<'a> {
    header: ConfigurationDescriptor,
    body: &'a [u8],
    completeness: Completeness,
}

impl<'a> ConfigTree<'a> {
    /// The configuration in `bytes`, which start with its configuration
    /// descriptor.
    ///
    /// Bytes past `wTotalLength` are not part of the configuration and are
    /// ignored.
    ///
    /// # Errors
    ///
    /// Whatever keeps the configuration descriptor itself from being read:
    /// the buffer is shorter than it, it is another descriptor, it is shorter
    /// than Table 9-10, or its total length cannot even hold it.
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, ConfigError> {
        let mut walker = DescriptorWalker::new(bytes);
        let Some(first) = walker.next() else {
            return Err(match walker.outcome() {
                Some(Err(WalkError::Malformed { .. })) => ConfigError::Malformed,
                _ => ConfigError::Truncated,
            });
        };
        if first.kind() != DescriptorType::CONFIGURATION {
            return Err(ConfigError::NotConfiguration { kind: first.kind() });
        }
        let header = first
            .read::<ConfigurationDescriptor>()
            .ok_or(ConfigError::Short)?;
        let total = usize::from(header.w_total_length.get());
        let start = first.bytes().len();
        if total < start {
            return Err(ConfigError::TotalLength { total });
        }
        let body = &bytes[start..total.min(bytes.len())];
        let whole = bytes.len() >= total;

        let completeness = match DescriptorWalker::new(body).finish() {
            Ok(()) if whole => Completeness::Complete,
            Ok(()) | Err(WalkError::Truncated { .. }) if !whole => Completeness::Partial,
            _ => Completeness::Malformed,
        };
        Ok(Self {
            header,
            body,
            completeness,
        })
    }

    /// The configuration descriptor.
    #[must_use]
    pub const fn header(&self) -> &ConfigurationDescriptor {
        &self.header
    }

    /// How much of the configuration the buffer held, and whether it held
    /// together.
    #[must_use]
    pub const fn completeness(&self) -> Completeness {
        self.completeness
    }

    /// Every interface and alternate setting, in the order the configuration
    /// lists them.
    #[must_use]
    pub const fn interfaces(&self) -> Interfaces<'a> {
        Interfaces {
            walker: DescriptorWalker::new(self.body),
        }
    }

    /// The interface with this number, in this alternate setting.
    #[must_use]
    pub fn interface(&self, number: u8, alternate: u8) -> Option<Interface<'a>> {
        self.interfaces().find(|interface| {
            interface.descriptor.b_interface_number == number
                && interface.descriptor.b_alternate_setting == alternate
        })
    }
}

/// How much of a configuration a buffer held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completeness {
    /// All of it: the buffer reaches `wTotalLength`, and the descriptors end
    /// exactly there.
    Complete,
    /// A prefix: the buffer ends before `wTotalLength`, and what it holds is
    /// descriptors back to back, the last perhaps cut off.
    Partial,
    /// Not a configuration: within the bytes the buffer holds, a length is
    /// shorter than a header or a descriptor runs past `wTotalLength`.
    Malformed,
}

/// Why a buffer does not start with a configuration descriptor.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum ConfigError {
    /// The buffer ends inside the first descriptor.
    #[error("the buffer ends inside the configuration descriptor")]
    Truncated,
    /// The first descriptor gives a length shorter than its own header.
    #[error("the first descriptor is shorter than its header")]
    Malformed,
    /// The first descriptor is not a configuration descriptor.
    #[error("the first descriptor is of type {kind:?}, not a configuration")]
    NotConfiguration {
        /// The type it is.
        kind: DescriptorType,
    },
    /// The configuration descriptor is shorter than USB 2.0 Table 9-10
    /// defines, which makes it invalid (§9.5).
    #[error("the configuration descriptor is shorter than its table")]
    Short,
    /// `wTotalLength` is smaller than the configuration descriptor itself.
    #[error("the configuration's total length {total} cannot hold its own descriptor")]
    TotalLength {
        /// The total length it gives.
        total: usize,
    },
}

/// The interfaces of a configuration, alternate settings included.
#[derive(Clone, Debug)]
pub struct Interfaces<'a> {
    walker: DescriptorWalker<'a>,
}

impl<'a> Iterator for Interfaces<'a> {
    type Item = Interface<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let opening = self.walker.next()?;
            if opening.kind() != DescriptorType::INTERFACE {
                continue;
            }
            let start = self.walker.remaining();
            let mut length = 0;
            loop {
                let mut ahead = self.walker.clone();
                match ahead.next() {
                    Some(next) if next.kind() != DescriptorType::INTERFACE => {
                        length += next.bytes().len();
                        self.walker = ahead;
                    }
                    _ => break,
                }
            }
            // An interface descriptor too short to read is invalid (USB 2.0
            // §9.5), and so is everything that belongs to it.
            if let Some(descriptor) = opening.read::<InterfaceDescriptor>() {
                return Some(Interface {
                    descriptor,
                    body: &start[..length],
                });
            }
        }
    }
}

/// One alternate setting of one interface: its descriptor and the
/// descriptors that follow it up to the next interface.
#[derive(Clone, Copy, Debug)]
pub struct Interface<'a> {
    descriptor: InterfaceDescriptor,
    body: &'a [u8],
}

impl<'a> Interface<'a> {
    /// The interface descriptor.
    #[must_use]
    pub const fn descriptor(&self) -> &InterfaceDescriptor {
        &self.descriptor
    }

    /// The endpoint descriptors that follow the interface.
    ///
    /// These are the endpoints actually present, which a malformed or cut-off
    /// configuration may make fewer or more than `bNumEndpoints`. One shorter
    /// than Table 9-13 is invalid (USB 2.0 §9.5) and left out.
    pub fn endpoints(&self) -> impl Iterator<Item = EndpointDescriptor> + use<'a> {
        DescriptorWalker::new(self.body).filter_map(|descriptor| descriptor.read())
    }

    /// The interface's HID descriptor, if it is a HID interface that has a
    /// valid one.
    ///
    /// Other classes reuse the descriptor type, so only an interface of the
    /// HID class (HID 1.11 §4.1) is looked at.
    #[must_use]
    pub fn hid(&self) -> Option<Hid<'a>> {
        if self.descriptor.b_interface_class != HID_CLASS {
            return None;
        }
        DescriptorWalker::new(self.body)
            .find(|descriptor| descriptor.kind() == DescriptorType::HID)
            .and_then(Hid::new)
    }
}

/// A HID descriptor and the class descriptors it lists (HID 1.11 §6.2.1).
#[derive(Clone, Copy, Debug)]
pub struct Hid<'a> {
    descriptor: HidDescriptor,
    classes: &'a [ClassDescriptor],
}

impl<'a> Hid<'a> {
    /// The HID descriptor in `descriptor`, if it is long enough for the
    /// class descriptors it says it lists, and lists at least one.
    fn new(descriptor: Descriptor<'a>) -> Option<Self> {
        let header = descriptor.read::<HidDescriptor>()?;
        let count = usize::from(header.b_num_descriptors);
        if count == 0 {
            return None;
        }
        let listed = &descriptor.bytes()[size_of::<HidDescriptor>()..];
        let (classes, _) = <[ClassDescriptor]>::ref_from_prefix_with_elems(listed, count).ok()?;
        Some(Self {
            descriptor: header,
            classes,
        })
    }

    /// The fixed part of the HID descriptor.
    #[must_use]
    pub const fn descriptor(&self) -> &HidDescriptor {
        &self.descriptor
    }

    /// The class descriptors it lists, at least one.
    #[must_use]
    pub const fn classes(&self) -> &'a [ClassDescriptor] {
        self.classes
    }

    /// The length of the interface's report descriptor.
    ///
    /// The first class descriptor listed is always the report descriptor
    /// (HID 1.11 §6.2.1); `None` if it is not.
    #[must_use]
    pub fn report_length(&self) -> Option<u16> {
        self.classes
            .first()
            .filter(|class| class.b_descriptor_type == DescriptorType::REPORT)
            .map(|class| class.w_descriptor_length.get())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use proptest::{
        collection::vec,
        prelude::{Strategy, any, prop_assert, prop_assert_eq, proptest},
    };

    use super::{Completeness, ConfigError, ConfigTree};
    use crate::{DescriptorType, Direction, Interval, Speed, TransferType, fixtures};

    #[test]
    fn the_appendix_e_configuration_is_a_keyboard_and_a_mouse() {
        let tree = ConfigTree::from_bytes(&fixtures::APPENDIX_E_CONFIGURATION)
            .expect("a configuration descriptor opens the buffer");
        assert_eq!(tree.completeness(), Completeness::Complete);
        assert_eq!(tree.header().b_configuration_value, 1);

        let interfaces: Vec<_> = tree.interfaces().collect();
        assert_eq!(interfaces.len(), 2);
        for (interface, (number, protocol, report, endpoint)) in
            interfaces.iter().zip([(0, 1, 0x3F, 1), (1, 2, 0x32, 2)])
        {
            let descriptor = interface.descriptor();
            assert_eq!(descriptor.b_interface_number, number);
            assert_eq!(descriptor.b_interface_protocol, protocol);
            let hid = interface
                .hid()
                .expect("a HID interface with a HID descriptor");
            assert_eq!(hid.descriptor().bcd_hid.get(), 0x0101);
            assert_eq!(hid.classes().len(), 1);
            assert_eq!(hid.report_length(), Some(report));
            let endpoints: Vec<_> = interface.endpoints().collect();
            assert_eq!(endpoints.len(), 1);
            let address = endpoints[0].b_endpoint_address;
            assert_eq!(address.endpoint_number(), endpoint);
            assert_eq!(address.direction(), Direction::In);
            assert_eq!(
                endpoints[0].bm_attributes.transfer_type(),
                TransferType::Interrupt
            );
            // The example is a low-speed device: ten frames.
            assert_eq!(
                endpoints[0].interval(Speed::Low).map(Interval::micros),
                Some(10_000)
            );
        }
        let mouse = tree.interface(1, 0).expect("interface 1 has setting 0");
        assert_eq!(mouse.descriptor().b_interface_protocol, 2);
        assert!(tree.interface(1, 1).is_none());
        assert!(tree.interface(2, 0).is_none());
    }

    #[test]
    fn a_hub_is_one_interface_without_a_hid_descriptor() {
        // A high-speed hub: class 9, one interrupt IN status endpoint.
        let bytes = [
            0x09, 0x02, 0x19, 0x00, 0x01, 0x01, 0x00, 0xE0, 0x00, //
            0x09, 0x04, 0x00, 0x00, 0x01, 0x09, 0x00, 0x00, 0x00, //
            0x07, 0x05, 0x81, 0x03, 0x01, 0x00, 0x0C,
        ];
        let tree = ConfigTree::from_bytes(&bytes).expect("a configuration");
        assert_eq!(tree.completeness(), Completeness::Complete);
        let hub = tree.interface(0, 0).expect("the hub's interface");
        assert_eq!(hub.descriptor().b_interface_class, 9);
        assert!(hub.hid().is_none());
        let status = hub.endpoints().next().expect("a status endpoint");
        // 2^(12 - 1) microframes of 125 µs.
        assert_eq!(
            status.interval(Speed::High).map(Interval::micros),
            Some(256_000)
        );
    }

    #[test]
    fn a_superspeed_device_keeps_its_endpoints_and_skips_their_companions() {
        // Mass storage, bulk only, each endpoint followed by a SuperSpeed
        // endpoint companion descriptor (type 0x30).
        let bytes = [
            0x09, 0x02, 0x2C, 0x00, 0x01, 0x01, 0x00, 0x80, 0x70, //
            0x09, 0x04, 0x00, 0x00, 0x02, 0x08, 0x06, 0x50, 0x00, //
            0x07, 0x05, 0x81, 0x02, 0x00, 0x04, 0x00, //
            0x06, 0x30, 0x0F, 0x00, 0x00, 0x00, //
            0x07, 0x05, 0x02, 0x02, 0x00, 0x04, 0x00, //
            0x06, 0x30, 0x0F, 0x00, 0x00, 0x00,
        ];
        let tree = ConfigTree::from_bytes(&bytes).expect("a configuration");
        assert_eq!(tree.completeness(), Completeness::Complete);
        let storage = tree.interface(0, 0).expect("the storage interface");
        let endpoints: Vec<_> = storage.endpoints().collect();
        assert_eq!(endpoints.len(), 2);
        for (endpoint, (number, direction)) in endpoints
            .iter()
            .zip([(1, Direction::In), (2, Direction::Out)])
        {
            assert_eq!(endpoint.b_endpoint_address.endpoint_number(), number);
            assert_eq!(endpoint.b_endpoint_address.direction(), direction);
            assert_eq!(endpoint.bm_attributes.transfer_type(), TransferType::Bulk);
            assert_eq!(endpoint.w_max_packet_size.max_packet_size(), 1024);
            assert_eq!(endpoint.interval(Speed::Super), None);
        }
    }

    #[test]
    fn alternate_settings_are_separate_interfaces() {
        // Interface 0 without endpoints in setting 0 and with an isochronous
        // IN endpoint in setting 1, behind an interface association.
        let bytes = [
            0x09, 0x02, 0x2A, 0x00, 0x01, 0x01, 0x00, 0x80, 0x32, //
            0x08, 0x0B, 0x00, 0x01, 0x01, 0x02, 0x00, 0x00, //
            0x09, 0x04, 0x00, 0x00, 0x00, 0x01, 0x02, 0x00, 0x00, //
            0x09, 0x04, 0x00, 0x01, 0x01, 0x01, 0x02, 0x00, 0x00, //
            0x07, 0x05, 0x81, 0x05, 0xC0, 0x00, 0x01,
        ];
        let tree = ConfigTree::from_bytes(&bytes).expect("a configuration");
        assert_eq!(tree.completeness(), Completeness::Complete);
        assert_eq!(tree.interfaces().count(), 2);
        let idle = tree.interface(0, 0).expect("setting 0");
        assert_eq!(idle.endpoints().count(), 0);
        let streaming = tree.interface(0, 1).expect("setting 1");
        let endpoint = streaming
            .endpoints()
            .next()
            .expect("an isochronous endpoint");
        assert_eq!(
            endpoint.bm_attributes.transfer_type(),
            TransferType::Isochronous
        );
        assert_eq!(endpoint.w_max_packet_size.max_packet_size(), 192);
        assert_eq!(
            endpoint.interval(Speed::Full).map(Interval::micros),
            Some(1000)
        );
    }

    #[test]
    fn the_header_alone_is_a_partial_configuration_without_interfaces() {
        let bytes = &fixtures::APPENDIX_E_CONFIGURATION[..9];
        let tree = ConfigTree::from_bytes(bytes).expect("the header is all there");
        assert_eq!(tree.completeness(), Completeness::Partial);
        assert_eq!(usize::from(tree.header().w_total_length.get()), 59);
        assert_eq!(tree.interfaces().count(), 0);
    }

    #[test]
    fn a_prefix_of_any_length_yields_the_interfaces_it_holds() {
        let bytes = &fixtures::APPENDIX_E_CONFIGURATION;
        let full: Vec<_> = ConfigTree::from_bytes(bytes)
            .expect("a configuration")
            .interfaces()
            .map(|interface| (*interface.descriptor(), interface.endpoints().count()))
            .collect();
        for length in 0..=bytes.len() {
            let Ok(tree) = ConfigTree::from_bytes(&bytes[..length]) else {
                assert!(length < 9, "{length} bytes hold the header");
                continue;
            };
            let expected = if length == bytes.len() {
                Completeness::Complete
            } else {
                Completeness::Partial
            };
            assert_eq!(tree.completeness(), expected, "{length} bytes");
            let seen: Vec<_> = tree
                .interfaces()
                .map(|interface| (*interface.descriptor(), interface.endpoints().count()))
                .collect();
            assert!(seen.len() <= full.len(), "{length} bytes");
            for (index, (descriptor, endpoints)) in seen.iter().enumerate() {
                assert_eq!(*descriptor, full[index].0, "{length} bytes");
                assert!(*endpoints <= full[index].1, "{length} bytes");
            }
        }
    }

    #[test]
    fn a_configuration_that_does_not_hold_together_is_malformed() {
        let mut zero_length = fixtures::APPENDIX_E_CONFIGURATION;
        // The keyboard's HID descriptor claims a length of zero.
        zero_length[18] = 0;
        let tree = ConfigTree::from_bytes(&zero_length).expect("the header is fine");
        assert_eq!(tree.completeness(), Completeness::Malformed);
        // What came before still reads: the keyboard's interface, with
        // nothing after it.
        let keyboard = tree
            .interface(0, 0)
            .expect("the keyboard is before the fault");
        assert!(keyboard.hid().is_none());
        assert!(tree.interface(1, 0).is_none());

        // The last endpoint runs a byte past wTotalLength.
        let mut overrun = fixtures::APPENDIX_E_CONFIGURATION;
        overrun[2] = 58;
        let tree = ConfigTree::from_bytes(&overrun).expect("the header is fine");
        assert_eq!(tree.completeness(), Completeness::Malformed);
        let mouse = tree
            .interface(1, 0)
            .expect("the mouse's interface is whole");
        assert_eq!(mouse.endpoints().count(), 0);
    }

    #[test]
    fn bytes_past_the_total_length_are_not_part_of_the_configuration() {
        let mut bytes = Vec::from(fixtures::APPENDIX_E_CONFIGURATION);
        bytes.extend_from_slice(&[0x09, 0x04, 0x02, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00]);
        let tree = ConfigTree::from_bytes(&bytes).expect("a configuration");
        assert_eq!(tree.completeness(), Completeness::Complete);
        assert_eq!(tree.interfaces().count(), 2);
    }

    #[test]
    fn a_buffer_that_cannot_open_a_configuration_is_refused() {
        let device = &fixtures::APPENDIX_E_DEVICE;
        let cases: [(&[u8], ConfigError); 6] = [
            (&[], ConfigError::Truncated),
            (&[0x09, 0x02, 0x3B], ConfigError::Truncated),
            (&[0x01, 0x02], ConfigError::Malformed),
            (
                device,
                ConfigError::NotConfiguration {
                    kind: DescriptorType::DEVICE,
                },
            ),
            (
                &[0x08, 0x02, 0x08, 0x00, 0x00, 0x01, 0x00, 0x80],
                ConfigError::Short,
            ),
            (
                &[0x09, 0x02, 0x05, 0x00, 0x00, 0x01, 0x00, 0x80, 0x32],
                ConfigError::TotalLength { total: 5 },
            ),
        ];
        for (bytes, error) in cases {
            assert_eq!(
                ConfigTree::from_bytes(bytes).err(),
                Some(error),
                "{bytes:x?}"
            );
        }
    }

    #[test]
    fn a_hid_descriptor_is_only_looked_for_in_a_hid_interface() {
        // A DFU interface (class 0xFE) whose functional descriptor reuses
        // type 0x21.
        let bytes = [
            0x09, 0x02, 0x1B, 0x00, 0x01, 0x01, 0x00, 0x80, 0x32, //
            0x09, 0x04, 0x00, 0x00, 0x00, 0xFE, 0x01, 0x02, 0x00, //
            0x09, 0x21, 0x0B, 0xFF, 0x00, 0x00, 0x08, 0x10, 0x01,
        ];
        let tree = ConfigTree::from_bytes(&bytes).expect("a configuration");
        let dfu = tree.interface(0, 0).expect("the DFU interface");
        assert!(dfu.hid().is_none());
    }

    #[test]
    fn a_hid_descriptor_must_hold_the_class_descriptors_it_lists() {
        let hid = |descriptor: &[u8]| {
            let mut bytes = Vec::from([0x09, 0x02, 0x00, 0x00, 0x01, 0x01, 0x00, 0x80, 0x32]);
            bytes.extend_from_slice(&[0x09, 0x04, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00]);
            bytes.extend_from_slice(descriptor);
            bytes[2] = u8::try_from(bytes.len()).expect("a short configuration");
            let tree = ConfigTree::from_bytes(&bytes).expect("a configuration");
            let interface = tree.interface(0, 0).expect("a HID interface");
            interface
                .hid()
                .map(|hid| (hid.classes().len(), hid.report_length()))
        };
        // A report descriptor and a physical descriptor set.
        assert_eq!(
            hid(&[
                0x0C, 0x21, 0x11, 0x01, 0x00, 0x02, 0x22, 0x34, 0x00, 0x23, 0x10, 0x00
            ]),
            Some((2, Some(0x34)))
        );
        // No class descriptors listed, and two listed in room for one.
        assert_eq!(hid(&[0x06, 0x21, 0x11, 0x01, 0x00, 0x00]), None);
        assert_eq!(
            hid(&[0x09, 0x21, 0x11, 0x01, 0x00, 0x02, 0x22, 0x34, 0x00]),
            None
        );
        // A physical descriptor listed first is not a report descriptor.
        assert_eq!(
            hid(&[0x09, 0x21, 0x11, 0x01, 0x00, 0x01, 0x23, 0x10, 0x00]),
            Some((1, None))
        );
    }

    /// One endpoint of a generated configuration: address, attributes, packet
    /// size and interval bytes.
    type EndpointSpec = (u8, u8, u16, u8);

    /// One alternate setting of a generated configuration.
    #[derive(Clone, Debug)]
    struct InterfaceSpec {
        number: u8,
        alternate: u8,
        class: u8,
        report_length: Option<u16>,
        endpoints: Vec<EndpointSpec>,
        /// Lengths of unknown descriptors (type 0x24) after the endpoints.
        extras: Vec<u8>,
    }

    fn interface_spec() -> impl Strategy<Value = InterfaceSpec> {
        (
            any::<u8>(),
            any::<u8>(),
            proptest::sample::select(&[0x03_u8, 0x08, 0x09, 0xFF][..]),
            proptest::option::of(any::<u16>()),
            vec(any::<EndpointSpec>(), 0..4),
            vec(2_u8..12, 0..3),
        )
            .prop_map(
                |(number, alternate, class, report_length, endpoints, extras)| InterfaceSpec {
                    number,
                    alternate,
                    class,
                    report_length,
                    endpoints,
                    extras,
                },
            )
    }

    /// The configuration descriptor buffer `interfaces` describe.
    fn encode(interfaces: &[InterfaceSpec]) -> Vec<u8> {
        let mut bytes = Vec::from([0x09, 0x02, 0x00, 0x00, 0x00, 0x01, 0x00, 0x80, 0x32]);
        for interface in interfaces {
            let count = u8::try_from(interface.endpoints.len()).expect("a few endpoints");
            bytes.extend_from_slice(&[
                0x09,
                0x04,
                interface.number,
                interface.alternate,
                count,
                interface.class,
                0,
                0,
                0,
            ]);
            if let Some(length) = interface.report_length {
                let [low, high] = length.to_le_bytes();
                bytes.extend_from_slice(&[0x09, 0x21, 0x11, 0x01, 0x00, 0x01, 0x22, low, high]);
            }
            for &(address, attributes, size, interval) in &interface.endpoints {
                let [low, high] = size.to_le_bytes();
                bytes.extend_from_slice(&[0x07, 0x05, address, attributes, low, high, interval]);
            }
            for &length in &interface.extras {
                bytes.push(length);
                bytes.push(0x24);
                bytes.resize(bytes.len() + usize::from(length) - 2, 0xEE);
            }
        }
        let [low, high] = u16::try_from(bytes.len())
            .expect("a configuration fits its length field")
            .to_le_bytes();
        bytes[2] = low;
        bytes[3] = high;
        bytes
    }

    proptest! {
        #[test]
        fn a_generated_configuration_reads_back_as_it_was_built(
            interfaces in vec(interface_spec(), 0..6)
        ) {
            let bytes = encode(&interfaces);
            let tree = ConfigTree::from_bytes(&bytes).expect("a configuration");
            prop_assert_eq!(tree.completeness(), Completeness::Complete);
            let read: Vec<_> = tree.interfaces().collect();
            prop_assert_eq!(read.len(), interfaces.len());
            for (interface, spec) in read.iter().zip(&interfaces) {
                let descriptor = interface.descriptor();
                prop_assert_eq!(descriptor.b_interface_number, spec.number);
                prop_assert_eq!(descriptor.b_alternate_setting, spec.alternate);
                prop_assert_eq!(descriptor.b_interface_class, spec.class);
                let expected = spec.report_length.filter(|_| spec.class == 0x03);
                prop_assert_eq!(interface.hid().and_then(|hid| hid.report_length()), expected);
                let endpoints: Vec<_> = interface
                    .endpoints()
                    .map(|endpoint| {
                        (
                            endpoint.b_endpoint_address.into_bits(),
                            endpoint.bm_attributes.into_bits(),
                            endpoint.w_max_packet_size.into_bits().get(),
                            endpoint.b_interval,
                        )
                    })
                    .collect();
                prop_assert_eq!(&endpoints, &spec.endpoints);
            }
        }

        #[test]
        fn any_buffer_after_a_header_reads_without_panicking(
            body in vec(any::<u8>(), 0..512),
            total in any::<u16>(),
        ) {
            let [low, high] = total.to_le_bytes();
            let mut bytes = Vec::from([0x09, 0x02, low, high, 0x01, 0x01, 0x00, 0x80, 0x32]);
            bytes.extend_from_slice(&body);
            let Ok(tree) = ConfigTree::from_bytes(&bytes) else {
                prop_assert!(total < 9);
                return Ok(());
            };
            let mut seen = 0;
            for interface in tree.interfaces() {
                seen += 1;
                prop_assert!(seen <= body.len() / 2);
                let _ = interface.endpoints().count();
                let _ = interface.hid().map(|hid| hid.report_length());
            }
        }
    }
}
