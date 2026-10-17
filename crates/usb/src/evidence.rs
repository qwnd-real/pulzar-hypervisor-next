//! What a device's control traffic has shown about it.
//!
//! The layer never asks a device anything itself: it learns what a device
//! is, and how the guest set it up, from the control requests the guest
//! makes. [`DeviceEvidence`] is that knowledge for one device, fed each
//! request that completed, and nothing else — it reads no memory and talks
//! to no device, so the same requests always leave it in the same state.
//!
//! # What counts as evidence
//!
//! Only what a request proves. A device descriptor counts once all eighteen
//! bytes of it have been read, since hosts commonly read the first eight
//! alone. A configuration counts as the longest buffer of it seen that holds
//! together; bytes past its total length are not part of it, and a buffer
//! that does not hold together is not kept, because a driver that set no
//! short-packet detection can hand back a buffer whose tail the device never
//! wrote. A HID class request is recorded only for an interface the active
//! configuration shows to be a HID interface, since other classes reuse the
//! same request codes.
//!
//! # Room
//!
//! A control transfer completes on the path that handles a controller's
//! events, which may not allocate, so everything here has a fixed capacity
//! and running out of it is a typed error rather than a dropped record.

use heapless::{LinearMap, Vec};
use thiserror::Error;

use crate::{
    descriptor::{
        Completeness, ConfigTree, DescriptorWalker, DeviceDescriptor, HID_CLASS, Interface,
        StringDescriptor,
    },
    request::{DescriptorRequest, IdleRate, Protocol, ReportKind, Request},
    setup::SetupPacket,
};

/// Bytes of configuration descriptors kept per device, all its
/// configurations together.
pub const CONFIGURATION_BYTES: usize = 4096;

/// Configurations kept per device.
pub const CONFIGURATIONS: usize = 8;

/// Idle rates kept per device, one per interface and report ID set.
pub const IDLE_RATES: usize = 16;

/// Feature reports kept per device, one per interface and report ID seen.
pub const FEATURE_REPORTS: usize = 8;

/// Bytes kept of each feature report.
pub const FEATURE_BYTES: usize = 64;

/// Room for every UTF-8 character of a USB string (126 UTF-16 code units).
pub const PRODUCT_BYTES: usize = 384;

/// Interface numbers: `bInterfaceNumber` is one byte.
const INTERFACES: usize = 256;

/// What one device's control traffic has shown about it.
#[derive(Clone, Debug)]
pub struct DeviceEvidence {
    device: Option<DeviceDescriptor>,
    product_name: heapless::String<PRODUCT_BYTES>,
    configurations: Configurations,
    configuration: u8,
    alternates: [u8; INTERFACES],
    protocols: [Option<Protocol>; INTERFACES],
    idle: LinearMap<(u8, u8), IdleRate, IDLE_RATES>,
    features: LinearMap<(u8, u8), Vec<u8, FEATURE_BYTES>, FEATURE_REPORTS>,
}

impl DeviceEvidence {
    /// A device nothing is known about yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            device: None,
            product_name: heapless::String::new(),
            configurations: Configurations::new(),
            configuration: 0,
            alternates: [0; INTERFACES],
            protocols: [None; INTERFACES],
            idle: LinearMap::new(),
            features: LinearMap::new(),
        }
    }

    /// Learns what a completed request shows.
    ///
    /// `data` is what its data stage moved: the bytes the device returned for
    /// a request that reads, or the bytes the host sent for one that writes.
    /// Only a request that completed successfully is evidence; one that
    /// stalled or failed must not be passed.
    ///
    /// # Errors
    ///
    /// Running out of room for what the request showed. Whatever did fit is
    /// kept; see [`EvidenceError`].
    pub fn observe(&mut self, setup: SetupPacket, data: &[u8]) -> Result<(), EvidenceError> {
        match Request::classify(setup) {
            Request::GetDescriptor(DescriptorRequest::Device) => {
                if let Some(device) = DescriptorWalker::new(data)
                    .next()
                    .and_then(|descriptor| descriptor.read::<DeviceDescriptor>())
                {
                    if self.device.as_ref() != Some(&device) {
                        self.product_name.clear();
                    }
                    self.device = Some(device);
                }
            }
            Request::GetDescriptor(DescriptorRequest::String { index, .. })
                if index != 0 && self.device.is_some_and(|device| device.i_product == index) =>
            {
                if let Ok(string) = StringDescriptor::from_bytes(data)
                    && usize::from(string.b_length) <= data.len()
                    && string.b_length.is_multiple_of(2)
                {
                    self.product_name = string.text();
                }
            }
            Request::GetDescriptor(DescriptorRequest::Configuration(_)) => {
                return self.configurations.keep(data);
            }
            Request::SetConfiguration(value) => {
                // Configuring a device puts every interface in its default
                // setting, which is setting zero (USB 2.0 §9.6.5).
                self.configuration = value;
                self.alternates = [0; INTERFACES];
            }
            Request::SetInterface {
                interface,
                alternate,
            } => self.alternates[usize::from(interface)] = alternate,
            Request::SetProtocol {
                interface,
                protocol,
            } if self.is_hid(interface) => {
                self.protocols[usize::from(interface)] = Some(protocol);
            }
            Request::SetIdle {
                rate,
                report_id,
                interface,
            } if self.is_hid(interface) => return self.set_idle(interface, report_id, rate),
            Request::SetReport { report, interface } | Request::GetReport { report, interface }
                if report.kind == ReportKind::Feature && self.is_hid(interface) =>
            {
                return self.keep_feature(interface, report.id, data);
            }
            _ => {}
        }
        Ok(())
    }

    /// The device descriptor, once all of it has been read.
    #[must_use]
    pub const fn device(&self) -> Option<&DeviceDescriptor> {
        self.device.as_ref()
    }

    /// The last complete `iProduct` string observed, or empty if none was.
    #[must_use]
    pub fn product_name(&self) -> &str {
        self.product_name.as_str()
    }

    /// The `bConfigurationValue` of the configuration last selected, or
    /// `None` if none has been, or zero was.
    #[must_use]
    pub const fn configuration_value(&self) -> Option<u8> {
        match self.configuration {
            0 => None,
            value => Some(value),
        }
    }

    /// The configuration with this `bConfigurationValue`, as far as it has
    /// been read.
    #[must_use]
    pub fn configuration(&self, value: u8) -> Option<ConfigTree<'_>> {
        self.configurations.get(value)
    }

    /// The configuration last selected, as far as it has been read.
    #[must_use]
    pub fn active_configuration(&self) -> Option<ConfigTree<'_>> {
        self.configuration_value()
            .and_then(|value| self.configuration(value))
    }

    /// The alternate setting last selected for an interface; zero until one
    /// is.
    #[must_use]
    pub fn alternate_setting(&self, interface: u8) -> u8 {
        self.alternates[usize::from(interface)]
    }

    /// An interface of the active configuration, in its selected alternate
    /// setting.
    #[must_use]
    pub fn active_interface(&self, interface: u8) -> Option<Interface<'_>> {
        self.active_configuration()?
            .interface(interface, self.alternate_setting(interface))
    }

    /// The protocol a HID interface was last set to, or `None` if it has not
    /// been.
    ///
    /// A device starts in the report protocol, but a host should not count on
    /// it (HID 1.11 §7.2.6), and nor does this.
    #[must_use]
    pub fn protocol(&self, interface: u8) -> Option<Protocol> {
        self.protocols[usize::from(interface)]
    }

    /// The idle rate last set for an input report of a HID interface, or
    /// `None` if none has been.
    ///
    /// A rate set for report ID zero covers every report the interface has
    /// not been given a rate of its own (HID 1.11 §7.2.4).
    #[must_use]
    pub fn idle_rate(&self, interface: u8, report_id: u8) -> Option<IdleRate> {
        self.idle
            .get(&(interface, report_id))
            .or_else(|| self.idle.get(&(interface, 0)))
            .copied()
    }

    /// The last contents seen of a feature report of a HID interface — sent
    /// with `SET_REPORT` or returned by `GET_REPORT` — as far as they were
    /// kept, report ID byte included.
    #[must_use]
    pub fn feature_report(&self, interface: u8, report_id: u8) -> Option<&[u8]> {
        self.features
            .get(&(interface, report_id))
            .map(Vec::as_slice)
    }

    /// Whether `interface`, in its selected setting of the active
    /// configuration, is a HID interface.
    fn is_hid(&self, interface: u8) -> bool {
        self.active_interface(interface)
            .is_some_and(|found| found.descriptor().b_interface_class == HID_CLASS)
    }

    /// Records an idle rate. A rate for report ID zero replaces every rate
    /// the interface had (HID 1.11 §7.2.4).
    fn set_idle(
        &mut self,
        interface: u8,
        report_id: u8,
        rate: IdleRate,
    ) -> Result<(), EvidenceError> {
        if report_id == 0 {
            self.idle.retain(|&(owner, _), _| owner != interface);
        }
        self.idle
            .insert((interface, report_id), rate)
            .map(drop)
            .map_err(|_| EvidenceError::IdleRatesFull)
    }

    /// Records a feature report's contents, as many bytes of them as fit.
    fn keep_feature(
        &mut self,
        interface: u8,
        report_id: u8,
        data: &[u8],
    ) -> Result<(), EvidenceError> {
        let kept = &data[..data.len().min(FEATURE_BYTES)];
        let contents = Vec::from_slice(kept).map_err(|_| EvidenceError::FeatureReportCut)?;
        self.features
            .insert((interface, report_id), contents)
            .map_err(|_| EvidenceError::FeatureReportsFull)?;
        if kept.len() < data.len() {
            return Err(EvidenceError::FeatureReportCut);
        }
        Ok(())
    }
}

impl Default for DeviceEvidence {
    fn default() -> Self {
        Self::new()
    }
}

/// What did not fit.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum EvidenceError {
    /// A configuration was longer than the room left for configurations;
    /// its first bytes were kept, and it reads as a prefix.
    #[error("configuration {value} was longer than the room left, and was cut")]
    ConfigurationCut {
        /// Its `bConfigurationValue`.
        value: u8,
    },
    /// Every configuration slot holds another configuration; this one was
    /// not kept.
    #[error("no room for another configuration")]
    ConfigurationsFull,
    /// Every idle rate slot holds another report's rate; this one was not
    /// kept.
    #[error("no room for another idle rate")]
    IdleRatesFull,
    /// Every feature report slot holds another report; this one was not
    /// kept.
    #[error("no room for another feature report")]
    FeatureReportsFull,
    /// A feature report was longer than the room for one; its first bytes
    /// were kept.
    #[error("a feature report was longer than the room for one, and was cut")]
    FeatureReportCut,
}

/// The configuration descriptors of one device, back to back in one buffer.
#[derive(Clone, Debug)]
struct Configurations {
    bytes: Vec<u8, CONFIGURATION_BYTES>,
    spans: Vec<Span, CONFIGURATIONS>,
}

/// Where in [`Configurations::bytes`] one configuration is.
#[derive(Clone, Copy, Debug)]
struct Span {
    value: u8,
    start: usize,
    length: usize,
}

impl Configurations {
    const fn new() -> Self {
        Self {
            bytes: Vec::new(),
            spans: Vec::new(),
        }
    }

    /// The configuration with this `bConfigurationValue`.
    fn get(&self, value: u8) -> Option<ConfigTree<'_>> {
        let span = self.spans.iter().find(|span| span.value == value)?;
        ConfigTree::from_bytes(&self.bytes[span.start..span.start + span.length]).ok()
    }

    /// Keeps a configuration descriptor buffer, unless one at least as long
    /// is already kept for the same configuration or it does not hold
    /// together.
    fn keep(&mut self, data: &[u8]) -> Result<(), EvidenceError> {
        let Ok(tree) = ConfigTree::from_bytes(data) else {
            return Ok(());
        };
        if tree.completeness() == Completeness::Malformed {
            return Ok(());
        }
        let value = tree.header().b_configuration_value;
        let total = usize::from(tree.header().w_total_length.get());
        let data = &data[..data.len().min(total)];

        if let Some(index) = self.spans.iter().position(|span| span.value == value) {
            if data.len() < self.spans[index].length {
                return Ok(());
            }
            self.remove(index);
        }
        if self.spans.is_full() {
            return Err(EvidenceError::ConfigurationsFull);
        }
        let room = CONFIGURATION_BYTES - self.bytes.len();
        let kept = &data[..data.len().min(room)];
        let start = self.bytes.len();
        self.bytes
            .extend_from_slice(kept)
            .map_err(|_| EvidenceError::ConfigurationCut { value })?;
        self.spans
            .push(Span {
                value,
                start,
                length: kept.len(),
            })
            .map_err(|_| EvidenceError::ConfigurationsFull)?;
        if kept.len() < data.len() {
            return Err(EvidenceError::ConfigurationCut { value });
        }
        Ok(())
    }

    /// Forgets a kept configuration, closing the gap it leaves.
    fn remove(&mut self, index: usize) {
        let gone = self.spans.remove(index);
        let end = gone.start + gone.length;
        self.bytes.copy_within(end.., gone.start);
        self.bytes.truncate(self.bytes.len() - gone.length);
        for span in &mut self.spans {
            if span.start > gone.start {
                span.start -= gone.length;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use proptest::{
        collection::vec,
        prelude::{any, prop_assert, proptest},
    };

    use super::{
        CONFIGURATION_BYTES, CONFIGURATIONS, DeviceEvidence, EvidenceError, FEATURE_BYTES,
        FEATURE_REPORTS, IDLE_RATES,
    };
    use crate::{Completeness, IdleRate, Protocol, fixtures, fixtures::setup};

    /// `GET_DESCRIPTOR` of the device, returning `data`.
    fn get_device(evidence: &mut DeviceEvidence, data: &[u8]) -> Result<(), EvidenceError> {
        let length = u16::try_from(data.len()).expect("a short buffer");
        evidence.observe(setup(0x80, 6, 0x0100, 0, length), data)
    }

    /// `GET_DESCRIPTOR` of configuration `index`, returning `data`.
    fn get_configuration(
        evidence: &mut DeviceEvidence,
        index: u8,
        data: &[u8],
    ) -> Result<(), EvidenceError> {
        let length = u16::try_from(data.len()).expect("a short buffer");
        let value = u16::from_le_bytes([index, 2]);
        evidence.observe(setup(0x80, 6, value, 0, length), data)
    }

    fn set_configuration(evidence: &mut DeviceEvidence, value: u8) {
        evidence
            .observe(setup(0x00, 9, u16::from(value), 0, 0), &[])
            .expect("nothing to keep");
    }

    fn set_protocol(evidence: &mut DeviceEvidence, interface: u8, protocol: u16) {
        evidence
            .observe(setup(0x21, 0x0B, protocol, u16::from(interface), 0), &[])
            .expect("nothing to keep");
    }

    fn set_idle(
        evidence: &mut DeviceEvidence,
        interface: u8,
        report_id: u8,
        rate: u8,
    ) -> Result<(), EvidenceError> {
        let value = u16::from_le_bytes([report_id, rate]);
        evidence.observe(setup(0x21, 0x0A, value, u16::from(interface), 0), &[])
    }

    fn set_feature(
        evidence: &mut DeviceEvidence,
        interface: u8,
        report_id: u8,
        data: &[u8],
    ) -> Result<(), EvidenceError> {
        let value = u16::from_le_bytes([report_id, 3]);
        let length = u16::try_from(data.len()).expect("a short report");
        evidence.observe(setup(0x21, 0x09, value, u16::from(interface), length), data)
    }

    /// The Appendix E configuration with another `bConfigurationValue`.
    fn appendix_e_as(value: u8) -> [u8; 59] {
        let mut bytes = fixtures::APPENDIX_E_CONFIGURATION;
        bytes[5] = value;
        bytes
    }

    /// The Appendix E device, enumerated and configured.
    fn configured() -> DeviceEvidence {
        let mut evidence = DeviceEvidence::new();
        get_device(&mut evidence, &fixtures::APPENDIX_E_DEVICE).expect("nothing to cut");
        get_configuration(&mut evidence, 0, &fixtures::APPENDIX_E_CONFIGURATION)
            .expect("room for one configuration");
        set_configuration(&mut evidence, 1);
        evidence
    }

    #[test]
    fn an_enumeration_shows_the_device_and_its_configuration() {
        let mut evidence = DeviceEvidence::new();
        assert!(evidence.device().is_none());

        // The first eight bytes alone, which hosts read to learn the control
        // endpoint's packet size, are not the device descriptor.
        get_device(&mut evidence, &fixtures::APPENDIX_E_DEVICE[..8]).expect("nothing to cut");
        assert!(evidence.device().is_none());
        get_device(&mut evidence, &fixtures::APPENDIX_E_DEVICE).expect("nothing to cut");
        let device = evidence.device().expect("all eighteen bytes were read");
        assert_eq!(device.id_vendor.get(), 0xFFFF);

        // The header, then the whole configuration.
        get_configuration(&mut evidence, 0, &fixtures::APPENDIX_E_CONFIGURATION[..9])
            .expect("room for one configuration");
        let header_only = evidence.configuration(1).expect("the header was read");
        assert_eq!(header_only.completeness(), Completeness::Partial);
        get_configuration(&mut evidence, 0, &fixtures::APPENDIX_E_CONFIGURATION)
            .expect("room for one configuration");
        assert_eq!(
            evidence.configuration(1).map(|tree| tree.completeness()),
            Some(Completeness::Complete)
        );

        // Nothing is active until the configuration is selected.
        assert_eq!(evidence.configuration_value(), None);
        assert!(evidence.active_configuration().is_none());
        set_configuration(&mut evidence, 1);
        assert_eq!(evidence.configuration_value(), Some(1));
        let mouse = evidence.active_interface(1).expect("the mouse interface");
        assert_eq!(mouse.descriptor().b_interface_protocol, 2);
        assert_eq!(mouse.hid().and_then(|hid| hid.report_length()), Some(0x32));

        // Back to the address state.
        set_configuration(&mut evidence, 0);
        assert_eq!(evidence.configuration_value(), None);
        assert!(evidence.active_configuration().is_none());
    }

    #[test]
    fn product_names_require_the_right_index_and_a_complete_string() {
        let mut evidence = configured();
        let index = evidence.device().expect("device").i_product;
        let text = "Razer Viper V3 Pro 🖱";
        let mut bytes = Vec::from([0, 3]);
        bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        bytes[0] = u8::try_from(bytes.len()).expect("a USB string");
        let length = u16::try_from(bytes.len()).expect("a USB string");
        let request = setup(0x80, 6, 0x0300 | u16::from(index), 0x0409, length);
        evidence.observe(request, &bytes[..4]).expect("a prefix");
        assert_eq!(evidence.product_name(), "");
        evidence.observe(request, &bytes).expect("a whole string");
        assert_eq!(evidence.product_name(), text);
        evidence.observe(request, &bytes[..4]).expect("a prefix");
        assert_eq!(evidence.product_name(), text);
        let mut wrong = request;
        wrong.w_value.set(0x0300);
        evidence.observe(wrong, &[4, 3, 9, 4]).expect("languages");
        assert_eq!(evidence.product_name(), text);
        let mut other = fixtures::APPENDIX_E_DEVICE;
        other[15] = index.wrapping_add(1);
        get_device(&mut evidence, &other).expect("a new descriptor");
        assert_eq!(evidence.product_name(), "");
    }

    #[test]
    fn a_shorter_read_does_not_replace_a_longer_one() {
        let mut evidence = configured();
        get_configuration(&mut evidence, 0, &fixtures::APPENDIX_E_CONFIGURATION[..9])
            .expect("nothing to cut");
        assert_eq!(
            evidence
                .active_configuration()
                .map(|tree| tree.completeness()),
            Some(Completeness::Complete)
        );
    }

    #[test]
    fn bytes_past_the_total_length_are_not_kept() {
        let mut evidence = DeviceEvidence::new();
        let mut stale = Vec::from(fixtures::APPENDIX_E_CONFIGURATION);
        stale.extend_from_slice(&[0xEE; 64]);
        get_configuration(&mut evidence, 0, &stale).expect("room for one configuration");
        let tree = evidence
            .configuration(1)
            .expect("the configuration was kept");
        assert_eq!(tree.completeness(), Completeness::Complete);
        assert_eq!(tree.interfaces().count(), 2);
    }

    #[test]
    fn a_buffer_that_does_not_hold_together_is_not_kept() {
        let mut evidence = DeviceEvidence::new();
        let mut broken = fixtures::APPENDIX_E_CONFIGURATION;
        broken[18] = 0;
        get_configuration(&mut evidence, 0, &broken).expect("nothing to keep");
        assert!(evidence.configuration(1).is_none());
        // Nor is a buffer that is not a configuration at all.
        get_configuration(&mut evidence, 0, &fixtures::APPENDIX_E_DEVICE).expect("nothing to keep");
        assert!(evidence.configuration(1).is_none());
    }

    #[test]
    fn each_configuration_is_kept_and_selected_by_its_value() {
        let mut evidence = DeviceEvidence::new();
        // In the second configuration the mouse is not a boot device.
        let mut second = appendix_e_as(2);
        second[41] = 0;
        get_configuration(&mut evidence, 0, &fixtures::APPENDIX_E_CONFIGURATION)
            .expect("room for one configuration");
        get_configuration(&mut evidence, 1, &second).expect("room for two configurations");
        // Reading the first again, cut short, leaves both as they were.
        get_configuration(&mut evidence, 0, &fixtures::APPENDIX_E_CONFIGURATION[..20])
            .expect("nothing to cut");

        set_configuration(&mut evidence, 2);
        let mouse = evidence.active_interface(1).expect("the second mouse");
        assert_eq!(mouse.descriptor().b_interface_protocol, 0);
        set_configuration(&mut evidence, 1);
        let mouse = evidence.active_interface(1).expect("the first mouse");
        assert_eq!(mouse.descriptor().b_interface_protocol, 2);
        assert_eq!(
            evidence.configuration(2).map(|tree| tree.completeness()),
            Some(Completeness::Complete)
        );
    }

    #[test]
    fn a_configuration_beyond_the_room_left_is_cut() {
        // A configuration of 4066 bytes: its header, then vendor descriptors.
        let mut large = Vec::from([0x09, 0x02, 0x00, 0x00, 0x00, 0x01, 0x00, 0x80, 0x32]);
        for length in [0xFF_u8; 15].into_iter().chain([232]) {
            large.extend_from_slice(&[length, 0xFF]);
            large.resize(large.len() + usize::from(length) - 2, 0);
        }
        let [low, high] = u16::try_from(large.len())
            .expect("a configuration fits its length field")
            .to_le_bytes();
        large[2] = low;
        large[3] = high;
        assert_eq!(CONFIGURATION_BYTES - large.len(), 30);

        let mut evidence = DeviceEvidence::new();
        get_configuration(&mut evidence, 0, &large).expect("room for it");
        assert_eq!(
            evidence.configuration(1).map(|tree| tree.completeness()),
            Some(Completeness::Complete)
        );
        assert_eq!(
            get_configuration(&mut evidence, 1, &appendix_e_as(2)),
            Err(EvidenceError::ConfigurationCut { value: 2 })
        );
        let cut = evidence
            .configuration(2)
            .expect("its first 30 bytes were kept");
        assert_eq!(cut.completeness(), Completeness::Partial);
        assert_eq!(cut.interfaces().count(), 1);
    }

    #[test]
    fn configurations_beyond_the_slots_are_refused() {
        let mut evidence = DeviceEvidence::new();
        let slots = u8::try_from(CONFIGURATIONS).expect("a few");
        for value in 1..=slots {
            let header = [0x09, 0x02, 0x09, 0x00, 0x00, value, 0x00, 0x80, 0x32];
            get_configuration(&mut evidence, value - 1, &header).expect("a free slot");
        }
        let next = slots + 1;
        let header = [0x09, 0x02, 0x09, 0x00, 0x00, next, 0x00, 0x80, 0x32];
        assert_eq!(
            get_configuration(&mut evidence, slots, &header),
            Err(EvidenceError::ConfigurationsFull)
        );
        assert!(evidence.configuration(slots).is_some());
        assert!(evidence.configuration(next).is_none());
        // A configuration already kept can still be replaced.
        get_configuration(&mut evidence, 0, &fixtures::APPENDIX_E_CONFIGURATION)
            .expect("an existing slot");
        assert_eq!(
            evidence.configuration(1).map(|tree| tree.completeness()),
            Some(Completeness::Complete)
        );
        for value in 2..=slots {
            assert!(evidence.configuration(value).is_some(), "{value}");
        }
    }

    #[test]
    fn selecting_a_configuration_resets_every_alternate_setting() {
        let mut evidence = configured();
        evidence
            .observe(setup(0x01, 11, 1, 1, 0), &[])
            .expect("nothing to keep");
        assert_eq!(evidence.alternate_setting(1), 1);
        // The mouse has no setting 1 in this configuration.
        assert!(evidence.active_interface(1).is_none());
        set_configuration(&mut evidence, 1);
        assert_eq!(evidence.alternate_setting(1), 0);
        assert!(evidence.active_interface(1).is_some());
    }

    #[test]
    fn the_protocol_of_a_hid_interface_is_recorded() {
        let mut evidence = configured();
        assert_eq!(evidence.protocol(1), None);
        set_protocol(&mut evidence, 1, 0);
        assert_eq!(evidence.protocol(1), Some(Protocol::Boot));
        set_protocol(&mut evidence, 1, 1);
        assert_eq!(evidence.protocol(1), Some(Protocol::Report));
        assert_eq!(evidence.protocol(0), None);
    }

    #[test]
    fn hid_requests_to_an_interface_not_shown_to_be_hid_are_not_recorded() {
        // Before any configuration is selected.
        let mut evidence = DeviceEvidence::new();
        get_configuration(&mut evidence, 0, &fixtures::APPENDIX_E_CONFIGURATION)
            .expect("room for one configuration");
        set_protocol(&mut evidence, 1, 0);
        assert_eq!(evidence.protocol(1), None);

        // To an interface the configuration does not have.
        let mut evidence = configured();
        set_protocol(&mut evidence, 2, 0);
        set_idle(&mut evidence, 2, 0, 0x7D).expect("nothing to keep");
        set_feature(&mut evidence, 2, 1, &[1, 2]).expect("nothing to keep");
        assert_eq!(evidence.protocol(2), None);
        assert_eq!(evidence.idle_rate(2, 0), None);
        assert_eq!(evidence.feature_report(2, 1), None);

        // To an interface of another class, which may use the same codes.
        let mut evidence = DeviceEvidence::new();
        let mut vendor = fixtures::APPENDIX_E_CONFIGURATION;
        vendor[39] = 0xFF;
        get_configuration(&mut evidence, 0, &vendor).expect("room for one configuration");
        set_configuration(&mut evidence, 1);
        assert_eq!(
            evidence
                .active_interface(1)
                .map(|interface| interface.descriptor().b_interface_class),
            Some(0xFF)
        );
        set_protocol(&mut evidence, 1, 0);
        assert_eq!(evidence.protocol(1), None);
    }

    #[test]
    fn an_idle_rate_for_every_report_gives_way_to_one_for_a_single_report() {
        let mut evidence = configured();
        assert_eq!(evidence.idle_rate(1, 0), None);
        set_idle(&mut evidence, 1, 0, 0).expect("room");
        assert_eq!(evidence.idle_rate(1, 3), Some(IdleRate::new(0)));
        set_idle(&mut evidence, 1, 3, 0x7D).expect("room");
        assert_eq!(evidence.idle_rate(1, 3), Some(IdleRate::new(0x7D)));
        assert_eq!(evidence.idle_rate(1, 4), Some(IdleRate::new(0)));
        // A new rate for every report replaces the single report's.
        set_idle(&mut evidence, 1, 0, 0x10).expect("room");
        assert_eq!(evidence.idle_rate(1, 3), Some(IdleRate::new(0x10)));
        // Interfaces are separate.
        assert_eq!(evidence.idle_rate(0, 3), None);
    }

    #[test]
    fn idle_rates_beyond_the_room_are_refused() {
        let mut evidence = configured();
        for report_id in 1..=u8::try_from(IDLE_RATES).expect("a few") {
            set_idle(&mut evidence, 1, report_id, report_id).expect("room");
        }
        assert_eq!(
            set_idle(&mut evidence, 1, 0xFF, 1),
            Err(EvidenceError::IdleRatesFull)
        );
        // A rate for every report clears the way.
        set_idle(&mut evidence, 1, 0, 1).expect("room again");
        set_idle(&mut evidence, 1, 0xFF, 2).expect("room again");
    }

    #[test]
    fn feature_reports_keep_their_last_contents() {
        let mut evidence = configured();
        set_feature(&mut evidence, 1, 2, &[2, 0x01]).expect("room");
        assert_eq!(evidence.feature_report(1, 2), Some(&[2, 0x01][..]));
        // What the device answers a GET_REPORT with is as good.
        evidence
            .observe(setup(0xA1, 0x01, 0x0302, 1, 2), &[2, 0x00])
            .expect("room");
        assert_eq!(evidence.feature_report(1, 2), Some(&[2, 0x00][..]));
        // Input and output reports are not kept.
        evidence
            .observe(setup(0x21, 0x09, 0x0202, 1, 2), &[2, 0x07])
            .expect("nothing to keep");
        evidence
            .observe(setup(0xA1, 0x01, 0x0102, 1, 2), &[2, 0x07])
            .expect("nothing to keep");
        assert_eq!(evidence.feature_report(1, 2), Some(&[2, 0x00][..]));
    }

    #[test]
    fn feature_reports_beyond_the_room_are_cut_or_refused() {
        let mut evidence = configured();
        let long = [0x5A; FEATURE_BYTES + 1];
        assert_eq!(
            set_feature(&mut evidence, 1, 1, &long),
            Err(EvidenceError::FeatureReportCut)
        );
        assert_eq!(evidence.feature_report(1, 1), Some(&long[..FEATURE_BYTES]));
        for report_id in 2..=u8::try_from(FEATURE_REPORTS).expect("a few") {
            set_feature(&mut evidence, 1, report_id, &[report_id]).expect("room");
        }
        assert_eq!(
            set_feature(&mut evidence, 1, 0xFF, &[0xFF]),
            Err(EvidenceError::FeatureReportsFull)
        );
        // A report already kept can still be updated.
        set_feature(&mut evidence, 1, 2, &[2, 9]).expect("an existing slot");
        assert_eq!(evidence.feature_report(1, 2), Some(&[2, 9][..]));
    }

    proptest! {
        #[test]
        fn any_traffic_leaves_the_evidence_consistent(
            requests in vec((any::<[u8; 8]>(), vec(any::<u8>(), 0..96)), 0..64)
        ) {
            let mut evidence = configured();
            for (fields, data) in &requests {
                // Request codes and interfaces narrowed to where the
                // requests this records live.
                let setup = setup(
                    fields[0],
                    fields[1] % 0x10,
                    u16::from_le_bytes([fields[2], fields[3]]),
                    u16::from_le_bytes([fields[4] % 4, 0]),
                    u16::from_le_bytes([fields[6], fields[7]]),
                );
                let _ = evidence.observe(setup, data);
            }
            if let Some(tree) = evidence.active_configuration() {
                prop_assert!(tree.completeness() != Completeness::Malformed);
            }
            for interface in 0..4 {
                for report_id in 0..=u8::MAX {
                    if let Some(report) = evidence.feature_report(interface, report_id) {
                        prop_assert!(report.len() <= FEATURE_BYTES);
                    }
                }
            }
        }
    }
}
