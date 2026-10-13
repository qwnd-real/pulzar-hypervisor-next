//! The controller's side of the registers.
//!
//! The layer's register types are software's view: a status bit software can
//! only read has no setter there. The controller sets those bits, so it needs
//! the same registers declared the other way round. They are transcribed here
//! from the specification's tables on their own, and a test compares each with
//! the layer's declaration of the same table.

use bitfield_struct::bitfield;

use super::config::SimConfig;

/// USBSTS: xHCI §5.4.2, Table 5-21.
#[bitfield(u32)]
#[derive(PartialEq, Eq)]
pub(super) struct StatusImage {
    /// `HCHalted` (HCH).
    pub(super) halted: bool,
    /// RsvdZ.
    __: bool,
    /// Host System Error (HSE).
    pub(super) host_system_error: bool,
    /// Event Interrupt (EINT).
    pub(super) event_interrupt: bool,
    /// Port Change Detect (PCD).
    pub(super) port_change_detect: bool,
    /// RsvdZ.
    #[bits(3)]
    __: u8,
    /// Save State Status (SSS).
    pub(super) save_state_status: bool,
    /// Restore State Status (RSS).
    pub(super) restore_state_status: bool,
    /// Save/Restore Error (SRE).
    pub(super) save_restore_error: bool,
    /// Controller Not Ready (CNR).
    pub(super) not_ready: bool,
    /// Host Controller Error (HCE).
    pub(super) host_controller_error: bool,
    /// RsvdZ.
    #[bits(19)]
    __: u32,
}

/// PORTSC: xHCI §5.4.8, Table 5-27, with every field the controller can set.
#[bitfield(u32)]
#[derive(PartialEq, Eq)]
pub(super) struct PortscImage {
    /// Current Connect Status (CCS).
    pub(super) connected: bool,
    /// Port Enabled/Disabled (PED).
    pub(super) enabled: bool,
    /// RsvdZ.
    __: bool,
    /// Over-current Active (OCA).
    pub(super) over_current: bool,
    /// Port Reset (PR).
    pub(super) reset: bool,
    /// Port Link State (PLS).
    #[bits(4)]
    pub(super) link_state: u8,
    /// Port Power (PP).
    pub(super) power: bool,
    /// Port Speed.
    #[bits(4)]
    pub(super) speed: u8,
    /// Port Indicator Control (PIC).
    #[bits(2)]
    pub(super) indicator: u8,
    /// Port Link State Write Strobe (LWS); reads as 0.
    pub(super) link_write_strobe: bool,
    /// Connect Status Change (CSC).
    pub(super) connect_change: bool,
    /// Port Enabled/Disabled Change (PEC).
    pub(super) enable_change: bool,
    /// Warm Port Reset Change (WRC).
    pub(super) warm_reset_change: bool,
    /// Over-current Change (OCC).
    pub(super) over_current_change: bool,
    /// Port Reset Change (PRC).
    pub(super) reset_change: bool,
    /// Port Link State Change (PLC).
    pub(super) link_change: bool,
    /// Port Config Error Change (CEC).
    pub(super) config_error_change: bool,
    /// Cold Attach Status (CAS).
    pub(super) cold_attach: bool,
    /// Wake on Connect Enable (WCE).
    pub(super) wake_on_connect: bool,
    /// Wake on Disconnect Enable (WDE).
    pub(super) wake_on_disconnect: bool,
    /// Wake on Over-current Enable (WOE).
    pub(super) wake_on_over_current: bool,
    /// RsvdZ.
    #[bits(2)]
    __: u8,
    /// Device Removable (DR).
    pub(super) non_removable: bool,
    /// Warm Port Reset (WPR); reads as 0.
    pub(super) warm_reset: bool,
}

impl PortscImage {
    /// Whether any of the seven change bits is set: the condition for a Port
    /// Status Change Event (xHCI §4.19.2).
    pub(super) fn changed(self) -> bool {
        self.connect_change()
            || self.enable_change()
            || self.warm_reset_change()
            || self.over_current_change()
            || self.reset_change()
            || self.link_change()
            || self.config_error_change()
    }
}

/// HCSPARAMS1: xHCI §5.3.3, Table 5-10.
#[bitfield(u32)]
struct StructuralParameters1 {
    /// Number of Device Slots (`MaxSlots`).
    max_slots: u8,
    /// Number of Interrupters (`MaxIntrs`).
    #[bits(11)]
    max_interrupters: u16,
    /// RsvdZ.
    #[bits(5)]
    __: u8,
    /// Number of Ports (`MaxPorts`).
    max_ports: u8,
}

/// HCSPARAMS2: xHCI §5.3.4, Table 5-11.
#[bitfield(u32)]
struct StructuralParameters2 {
    /// Isochronous Scheduling Threshold (IST).
    #[bits(4)]
    scheduling_threshold: u8,
    /// Event Ring Segment Table Max (ERST Max).
    #[bits(4)]
    erst_max: u8,
    /// RsvdZ.
    #[bits(13)]
    __: u16,
    /// Max Scratchpad Buffers, high five bits.
    #[bits(5)]
    scratchpad_high: u8,
    /// Scratchpad Restore (SPR).
    scratchpad_restore: bool,
    /// Max Scratchpad Buffers, low five bits.
    #[bits(5)]
    scratchpad_low: u8,
}

/// HCCPARAMS1: xHCI §5.3.6, Table 5-13.
#[bitfield(u32)]
struct CapabilityParameters1 {
    /// 64-bit Addressing Capability (AC64).
    addressing_64: bool,
    /// BW Negotiation Capability (BNC).
    bandwidth_negotiation: bool,
    /// Context Size (CSZ).
    context_size: bool,
    /// Port Power Control (PPC).
    port_power_control: bool,
    /// Port Indicators (PIND).
    port_indicators: bool,
    /// Light HC Reset Capability (LHRC).
    light_reset: bool,
    /// Latency Tolerance Messaging Capability (LTC).
    latency_tolerance: bool,
    /// No Secondary SID Support (NSS).
    no_secondary_sid: bool,
    /// Parse All Event Data (PAE).
    parse_all_event_data: bool,
    /// Stopped - Short Packet Capability (SPC).
    stopped_short_packet: bool,
    /// Stopped EDTLA Capability (SEC).
    stopped_edtla: bool,
    /// Contiguous Frame ID Capability (CFC).
    contiguous_frame_id: bool,
    /// Maximum Primary Stream Array Size.
    #[bits(4)]
    max_primary_stream_array: u8,
    /// xHCI Extended Capabilities Pointer, in Dwords.
    extended_pointer: u16,
}

/// The first Dword of an xHCI Supported Protocol Capability: xHCI Table 7-6.
#[bitfield(u32)]
struct ProtocolHeader {
    /// Capability ID.
    id: u8,
    /// Next Capability Pointer, in Dwords.
    next: u8,
    /// Minor Revision.
    minor: u8,
    /// Major Revision.
    major: u8,
}

/// The third Dword of an xHCI Supported Protocol Capability: xHCI Table 7-8.
#[bitfield(u32)]
struct ProtocolPorts {
    /// Compatible Port Offset.
    first_port: u8,
    /// Compatible Port Count.
    port_count: u8,
    /// Protocol Defined.
    #[bits(12)]
    protocol_defined: u16,
    /// Protocol Speed ID Count (PSIC).
    #[bits(4)]
    speed_id_count: u8,
}

/// Capability ID of an xHCI Supported Protocol Capability (xHCI Table 7-2).
const SUPPORTED_PROTOCOL: u8 = 2;

/// The name string of a Supported Protocol Capability: "USB " (xHCI Table 7-7).
const USB_NAME: u32 = u32::from_le_bytes(*b"USB ");

/// `HCIVERSION` of xHCI 1.2.
const INTERFACE_VERSION: u16 = 0x0120;

/// The capability registers: Dwords 0 to 7 of the BAR (xHCI Table 5-9).
pub(super) fn capabilities(config: &SimConfig) -> [u32; 8] {
    let scratchpads = config.scratchpad_buffers;
    let structural1 = StructuralParameters1::new()
        .with_max_slots(config.max_slots)
        .with_max_interrupters(config.max_interrupters)
        .with_max_ports(config.ports());
    let structural2 = StructuralParameters2::new()
        .with_erst_max(config.erst_max_log2)
        .with_scratchpad_high(u8::try_from(scratchpads / 32).unwrap_or(31))
        .with_scratchpad_low(u8::try_from(scratchpads % 32).unwrap_or(0));
    let parameters1 = CapabilityParameters1::new()
        .with_addressing_64(config.addressing_64)
        .with_context_size(config.context_stride.bytes() == 64)
        .with_light_reset(true)
        .with_parse_all_event_data(config.parse_all_event_data)
        .with_stopped_short_packet(true)
        .with_stopped_edtla(true)
        .with_extended_pointer(
            u16::try_from(config.extended_offset() / 4).expect("extended capabilities in range"),
        );
    [
        u32::from(INTERFACE_VERSION) * 0x1_0000 + u32::from(config.capability_length),
        structural1.into_bits(),
        structural2.into_bits(),
        0,
        parameters1.into_bits(),
        config.doorbell_offset,
        config.runtime_offset,
        0,
    ]
}

/// The extended capabilities: one xHCI Supported Protocol Capability per
/// protocol, USB 2 ports first (xHCI §7.2). Neither defines speeds of its own,
/// so the default speed IDs apply (xHCI Table 7-13).
pub(super) fn extended_capabilities(config: &SimConfig) -> [[u32; 4]; 2] {
    let capability = |major, first_port, port_count, next| {
        let header = ProtocolHeader::new()
            .with_id(SUPPORTED_PROTOCOL)
            .with_next(next)
            .with_major(major);
        let ports = ProtocolPorts::new()
            .with_first_port(first_port)
            .with_port_count(port_count);
        [header.into_bits(), USB_NAME, ports.into_bits(), 0]
    };
    [
        capability(2, 1, config.usb2_ports, 4),
        capability(3, config.usb2_ports + 1, config.usb3_ports, 0),
    ]
}

#[cfg(test)]
mod tests {
    //! Each image against the layer's declaration of the same table.

    use super::{PortscImage, StatusImage, capabilities};
    use crate::{
        layout::{CapabilityParameters1, PortStatusControl, StructuralParameters1, UsbStatus},
        sim::SimConfig,
    };

    #[test]
    fn the_status_image_is_the_layers_status_register() {
        let image = StatusImage::new()
            .with_halted(true)
            .with_host_system_error(true)
            .with_event_interrupt(true)
            .with_port_change_detect(true)
            .with_save_state_status(true)
            .with_restore_state_status(true)
            .with_save_restore_error(true)
            .with_not_ready(true)
            .with_host_controller_error(true);
        let read = UsbStatus::from_bits(image.into_bits());
        assert!(read.hc_halted() && read.host_system_error() && read.event_interrupt());
        assert!(read.port_change_detect() && read.save_state_status());
        assert!(read.restore_state_status() && read.save_restore_error());
        assert!(read.controller_not_ready() && read.host_controller_error());
        assert_eq!(image.into_bits().count_ones(), 9);
    }

    #[test]
    fn the_port_image_is_the_layers_port_register() {
        let image = PortscImage::new()
            .with_connected(true)
            .with_enabled(true)
            .with_over_current(true)
            .with_reset(true)
            .with_link_state(0b1010)
            .with_power(true)
            .with_speed(0b0101)
            .with_indicator(0b10)
            .with_connect_change(true)
            .with_enable_change(true)
            .with_warm_reset_change(true)
            .with_over_current_change(true)
            .with_reset_change(true)
            .with_link_change(true)
            .with_config_error_change(true)
            .with_cold_attach(true)
            .with_wake_on_connect(true)
            .with_wake_on_disconnect(true)
            .with_wake_on_over_current(true)
            .with_non_removable(true);
        let read = PortStatusControl::from_bits(image.into_bits());
        assert!(read.current_connect_status() && read.port_enabled() && read.over_current_active());
        assert!(read.port_reset() && read.port_power());
        assert_eq!(read.port_link_state(), 0b1010);
        assert_eq!(read.port_speed().into_bits(), 0b0101);
        assert_eq!(read.port_indicator_control(), 0b10);
        assert!(read.connect_status_change() && read.port_enabled_change());
        assert!(read.warm_port_reset_change() && read.over_current_change());
        assert!(read.port_reset_change() && read.port_link_state_change());
        assert!(read.port_config_error_change() && read.cold_attach_status());
        assert!(read.wake_on_connect_enable() && read.wake_on_disconnect_enable());
        assert!(read.wake_on_over_current_enable() && read.device_removable());
        assert!(!read.port_link_state_write_strobe() && !read.warm_port_reset());
    }

    #[test]
    fn the_capability_registers_are_the_layers() {
        let config = SimConfig::default();
        let registers = capabilities(&config);
        let structural = StructuralParameters1::from_bits(registers[1]);
        assert_eq!(structural.max_device_slots(), config.max_slots);
        assert_eq!(structural.max_interrupters(), config.max_interrupters);
        assert_eq!(structural.max_ports(), config.ports());
        let parameters = CapabilityParameters1::from_bits(registers[4]);
        assert!(parameters.addressing_64() && !parameters.context_size());
        assert!(parameters.stopped_short_packet() && parameters.stopped_edtla());
        assert!(parameters.parse_all_event_data());
        assert_eq!(
            u32::from(parameters.extended_capabilities_pointer()) * 4,
            config.extended_offset()
        );
    }
}
