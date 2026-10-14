//! Registers: xHCI chapter 5.
//!
//! Each register is a bitfield in the specification's bit order. Its fields
//! carry the specification's attribute: a read-only field has no setter.
//!
//! A register with write-1-to-clear or write-1-to-set bits gets two types: a
//! read view, every field read-only, and a write view holding only what a
//! write may carry, so that writing back a value just read, which would clear
//! every status bit it read as set, cannot be spelled (xHCI §5.1.1, Table
//! 5-3). Reserved bits a write must preserve (`RsvdP`) are a field of both
//! views, and `from_read` carries them over, along with every read-write
//! field, without setting any write-1 bit.
//!
//! Registers are not byte images: the processor loads them whole, and the
//! little-endian order the specification fixes for them is the processor's
//! own (xHCI §5.1.1), so their bitfields are plain integers.

use bitfield_struct::bitfield;

use super::{PortSpeedId, Ptr16, Ptr64};

/// CAPLENGTH and HCIVERSION, the first Dword of the capability registers:
/// xHCI §5.3.1, §5.3.2, Table 5-9.
///
/// Read as one Dword: §5.1.1 requires byte accesses to be supported only for
/// the legacy-support semaphore.
#[bitfield(u32, new = false, default = false)]
#[derive(PartialEq, Eq)]
pub struct CapabilityLength {
    /// Capability Registers Length (CAPLENGTH): where the operational
    /// registers begin.
    #[bits(8, access = RO)]
    pub capability_registers_length: u8,
    /// Rsvd, offset 01h.
    #[bits(8)]
    __: u8,
    /// Host Controller Interface Version Number (HCIVERSION), in BCD.
    #[bits(16, access = RO)]
    pub interface_version_number: u16,
}

/// HCSPARAMS1: xHCI §5.3.3, Table 5-10.
#[bitfield(u32, new = false, default = false)]
#[derive(PartialEq, Eq)]
pub struct StructuralParameters1 {
    /// Number of Device Slots (`MaxSlots`).
    #[bits(8, access = RO)]
    pub max_device_slots: u8,
    /// Number of Interrupters (`MaxIntrs`).
    #[bits(11, access = RO)]
    pub max_interrupters: u16,
    /// Rsvd, bits 23:19.
    #[bits(5)]
    __: u8,
    /// Number of Ports (`MaxPorts`).
    #[bits(8, access = RO)]
    pub max_ports: u8,
}

/// HCSPARAMS2: xHCI §5.3.4, Table 5-11.
#[bitfield(u32, new = false, default = false)]
#[derive(PartialEq, Eq)]
pub struct StructuralParameters2 {
    /// Isochronous Scheduling Threshold (IST).
    #[bits(4, access = RO)]
    pub isochronous_scheduling_threshold: u8,
    /// Event Ring Segment Table Max (ERST Max), as a power of two.
    #[bits(4, access = RO)]
    pub erst_max: u8,
    /// Rsvd, bits 20:8.
    #[bits(13)]
    __: u16,
    /// Max Scratchpad Buffers Hi: bits 9:5 of the count.
    #[bits(5, access = RO)]
    pub max_scratchpad_buffers_hi: u8,
    /// Scratchpad Restore (SPR).
    #[bits(1, access = RO)]
    pub scratchpad_restore: bool,
    /// Max Scratchpad Buffers Lo: bits 4:0 of the count.
    #[bits(5, access = RO)]
    pub max_scratchpad_buffers_lo: u8,
}

/// HCSPARAMS3: xHCI §5.3.5, Table 5-12.
#[bitfield(u32, new = false, default = false)]
#[derive(PartialEq, Eq)]
pub struct StructuralParameters3 {
    /// U1 Device Exit Latency, in microseconds.
    #[bits(8, access = RO)]
    pub u1_device_exit_latency: u8,
    /// Rsvd, bits 15:8.
    #[bits(8)]
    __: u8,
    /// U2 Device Exit Latency, in microseconds.
    #[bits(16, access = RO)]
    pub u2_device_exit_latency: u16,
}

/// HCCPARAMS1: xHCI §5.3.6, Table 5-13.
#[bitfield(u32, new = false, default = false)]
#[derive(PartialEq, Eq)]
pub struct CapabilityParameters1 {
    /// 64-bit Addressing Capability (AC64).
    #[bits(1, access = RO)]
    pub addressing_64: bool,
    /// BW Negotiation Capability (BNC).
    #[bits(1, access = RO)]
    pub bandwidth_negotiation: bool,
    /// Context Size (CSZ): 64-byte contexts.
    #[bits(1, access = RO)]
    pub context_size: bool,
    /// Port Power Control (PPC).
    #[bits(1, access = RO)]
    pub port_power_control: bool,
    /// Port Indicators (PIND).
    #[bits(1, access = RO)]
    pub port_indicators: bool,
    /// Light HC Reset Capability (LHRC).
    #[bits(1, access = RO)]
    pub light_reset: bool,
    /// Latency Tolerance Messaging Capability (LTC).
    #[bits(1, access = RO)]
    pub latency_tolerance_messaging: bool,
    /// No Secondary SID Support (NSS).
    #[bits(1, access = RO)]
    pub no_secondary_sid: bool,
    /// Parse All Event Data (PAE).
    #[bits(1, access = RO)]
    pub parse_all_event_data: bool,
    /// Stopped - Short Packet Capability (SPC).
    #[bits(1, access = RO)]
    pub stopped_short_packet: bool,
    /// Stopped EDTLA Capability (SEC).
    #[bits(1, access = RO)]
    pub stopped_edtla: bool,
    /// Contiguous Frame ID Capability (CFC).
    #[bits(1, access = RO)]
    pub contiguous_frame_id: bool,
    /// Maximum Primary Stream Array Size (`MaxPSASize`).
    #[bits(4, access = RO)]
    pub max_primary_stream_array_size: u8,
    /// xHCI Extended Capabilities Pointer (xECP), in Dwords from the base.
    #[bits(16, access = RO)]
    pub extended_capabilities_pointer: u16,
}

/// DBOFF: xHCI §5.3.7, Table 5-14.
#[bitfield(u32, new = false, default = false)]
#[derive(PartialEq, Eq)]
pub struct DoorbellOffset {
    /// Rsvd, bits 1:0.
    #[bits(2)]
    __: u8,
    /// Doorbell Array Offset, in Dwords from the base.
    #[bits(30, access = RO)]
    pub doorbell_array_offset: u32,
}

/// RTSOFF: xHCI §5.3.8, Table 5-15.
#[bitfield(u32, new = false, default = false)]
#[derive(PartialEq, Eq)]
pub struct RuntimeRegisterSpaceOffset {
    /// Rsvd, bits 4:0.
    #[bits(5)]
    __: u8,
    /// Runtime Register Space Offset, in 32-byte units from the base.
    #[bits(27, access = RO)]
    pub runtime_register_space_offset: u32,
}

/// HCCPARAMS2: xHCI §5.3.9, Table 5-16.
#[bitfield(u32, new = false, default = false)]
#[derive(PartialEq, Eq)]
pub struct CapabilityParameters2 {
    /// U3 Entry Capability (U3C).
    #[bits(1, access = RO)]
    pub u3_entry: bool,
    /// Configure Endpoint Command Max Exit Latency Too Large Capability
    /// (CMC).
    #[bits(1, access = RO)]
    pub max_exit_latency_too_large: bool,
    /// Force Save Context Capability (FSC).
    #[bits(1, access = RO)]
    pub force_save_context: bool,
    /// Compliance Transition Capability (CTC).
    #[bits(1, access = RO)]
    pub compliance_transition: bool,
    /// Large ESIT Payload Capability (LEC).
    #[bits(1, access = RO)]
    pub large_esit_payload: bool,
    /// Configuration Information Capability (CIC).
    #[bits(1, access = RO)]
    pub configuration_information: bool,
    /// Extended TBC Capability (ETC).
    #[bits(1, access = RO)]
    pub extended_tbc: bool,
    /// Extended TBC TRB Status Capability (`ETC_TSC`).
    #[bits(1, access = RO)]
    pub extended_tbc_trb_status: bool,
    /// Get/Set Extended Property Capability (GSC).
    #[bits(1, access = RO)]
    pub extended_property: bool,
    /// Virtualization Based Trusted I/O Capability (VTC).
    #[bits(1, access = RO)]
    pub trusted_io: bool,
    /// Reserved, bits 31:10.
    #[bits(22)]
    __: u32,
}

/// USBCMD: xHCI §5.4.1, Table 5-20.
#[bitfield(u32)]
#[derive(PartialEq, Eq)]
pub struct UsbCommand {
    /// Run/Stop (R/S).
    pub run_stop: bool,
    /// Host Controller Reset (HCRST).
    pub host_controller_reset: bool,
    /// Interrupter Enable (INTE).
    pub interrupter_enable: bool,
    /// Host System Error Enable (HSEE).
    pub host_system_error_enable: bool,
    /// `RsvdP`, bits 6:4.
    #[bits(3)]
    __: u8,
    /// Light Host Controller Reset (LHCRST).
    pub light_host_controller_reset: bool,
    /// Controller Save State (CSS).
    pub controller_save_state: bool,
    /// Controller Restore State (CRS).
    pub controller_restore_state: bool,
    /// Enable Wrap Event (EWE).
    pub enable_wrap_event: bool,
    /// Enable U3 MFINDEX Stop (EU3S).
    pub enable_u3_mfindex_stop: bool,
    /// `RsvdP`, bit 12.
    #[bits(1)]
    __: u8,
    /// CEM Enable (CME).
    pub cem_enable: bool,
    /// Extended TBC Enable (ETE).
    pub extended_tbc_enable: bool,
    /// Extended TBC TRB Status Enable (`TSC_EN`).
    pub extended_tbc_trb_status_enable: bool,
    /// VTIO Enable (VTIOE).
    pub vtio_enable: bool,
    /// `RsvdP`, bits 31:17.
    #[bits(15)]
    __: u16,
}

/// USBSTS as read: xHCI §5.4.2, Table 5-21.
#[bitfield(u32, new = false, default = false)]
#[derive(PartialEq, Eq)]
pub struct UsbStatus {
    /// `HCHalted` (HCH).
    #[bits(1, access = RO)]
    pub hc_halted: bool,
    /// `RsvdZ`, bit 1.
    #[bits(1)]
    __: u8,
    /// Host System Error (HSE), write 1 to clear.
    #[bits(1, access = RO)]
    pub host_system_error: bool,
    /// Event Interrupt (EINT), write 1 to clear.
    #[bits(1, access = RO)]
    pub event_interrupt: bool,
    /// Port Change Detect (PCD), write 1 to clear.
    #[bits(1, access = RO)]
    pub port_change_detect: bool,
    /// `RsvdZ`, bits 7:5.
    #[bits(3)]
    __: u8,
    /// Save State Status (SSS).
    #[bits(1, access = RO)]
    pub save_state_status: bool,
    /// Restore State Status (RSS).
    #[bits(1, access = RO)]
    pub restore_state_status: bool,
    /// Save/Restore Error (SRE), write 1 to clear.
    #[bits(1, access = RO)]
    pub save_restore_error: bool,
    /// Controller Not Ready (CNR).
    #[bits(1, access = RO)]
    pub controller_not_ready: bool,
    /// Host Controller Error (HCE).
    #[bits(1, access = RO)]
    pub host_controller_error: bool,
    /// `RsvdZ`, bits 31:13.
    #[bits(19)]
    __: u32,
}

/// USBSTS as a controller composes it, every bit settable: xHCI §5.4.2,
/// Table 5-21. Software reads it as [`UsbStatus`].
#[bitfield(u32)]
#[derive(PartialEq, Eq)]
pub struct UsbStatusImage {
    /// `HCHalted` (HCH).
    pub halted: bool,
    /// RsvdZ.
    __: bool,
    /// Host System Error (HSE).
    pub host_system_error: bool,
    /// Event Interrupt (EINT).
    pub event_interrupt: bool,
    /// Port Change Detect (PCD).
    pub port_change_detect: bool,
    /// RsvdZ.
    #[bits(3)]
    __: u8,
    /// Save State Status (SSS).
    pub save_state_status: bool,
    /// Restore State Status (RSS).
    pub restore_state_status: bool,
    /// Save/Restore Error (SRE).
    pub save_restore_error: bool,
    /// Controller Not Ready (CNR).
    pub not_ready: bool,
    /// Host Controller Error (HCE).
    pub host_controller_error: bool,
    /// RsvdZ.
    #[bits(19)]
    __: u32,
}

/// USBSTS as written: the bits a write clears (xHCI Table 5-21). Every other
/// bit is read-only or `RsvdZ`, and written as 0.
#[bitfield(u32)]
#[derive(PartialEq, Eq)]
pub struct UsbStatusClear {
    /// HCH (RO) and `RsvdZ`, bits 1:0.
    #[bits(2)]
    __: u8,
    /// Clears Host System Error (HSE).
    pub host_system_error: bool,
    /// Clears Event Interrupt (EINT).
    pub event_interrupt: bool,
    /// Clears Port Change Detect (PCD).
    pub port_change_detect: bool,
    /// `RsvdZ`, bits 7:5, and SSS and RSS (RO), bits 9:8.
    #[bits(5)]
    __: u8,
    /// Clears Save/Restore Error (SRE).
    pub save_restore_error: bool,
    /// CNR and HCE (RO), bits 12:11, and `RsvdZ`, bits 31:13.
    #[bits(21)]
    __: u32,
}

/// PAGESIZE: xHCI §5.4.3, Table 5-22.
#[bitfield(u32, new = false, default = false)]
#[derive(PartialEq, Eq)]
pub struct PageSize {
    /// Page Size: bit `n` set means pages of `2^(n + 12)` bytes.
    #[bits(16, access = RO)]
    pub page_size: u16,
    /// Rsvd, bits 31:16.
    #[bits(16)]
    __: u16,
}

/// DNCTRL: xHCI §5.4.4, Table 5-23.
#[bitfield(u32)]
#[derive(PartialEq, Eq)]
pub struct DeviceNotificationControl {
    /// Notification Enable (N0-N15).
    pub notification_enable: u16,
    /// `RsvdP`, bits 31:16.
    #[bits(16)]
    __: u16,
}

/// CRCR as read: xHCI §5.4.5, Table 5-24.
///
/// RCS, CS, CA and the Command Ring Pointer read as 0.
#[bitfield(u64, new = false, default = false)]
#[derive(PartialEq, Eq)]
pub struct CommandRingControl {
    /// RCS, CS and CA, bits 2:0, which read as 0.
    #[bits(3)]
    __: u8,
    /// Command Ring Running (CRR).
    #[bits(1, access = RO)]
    pub command_ring_running: bool,
    /// `RsvdP`, bits 5:4.
    #[bits(2, access = RO)]
    pub rsvdp: u8,
    /// Command Ring Pointer, bits 63:6, which reads as 0.
    #[bits(58)]
    __: u64,
}

/// CRCR as written: xHCI §5.4.5, Table 5-24.
#[bitfield(u64)]
#[derive(PartialEq, Eq)]
pub struct CommandRingControlWrite {
    /// Ring Cycle State (RCS), ignored while the ring runs.
    pub ring_cycle_state: bool,
    /// Command Stop (CS), write 1 to set.
    pub command_stop: bool,
    /// Command Abort (CA), write 1 to set.
    pub command_abort: bool,
    /// CRR (RO), bit 3.
    #[bits(1)]
    __: u8,
    /// `RsvdP`, bits 5:4: written as read.
    #[bits(2)]
    pub rsvdp: u8,
    /// Command Ring Pointer, ignored while the ring runs.
    #[bits(58)]
    pub command_ring_pointer: Ptr64,
}

impl CommandRingControlWrite {
    /// A write that changes nothing `read` showed: its `RsvdP` bits, with
    /// neither CS nor CA set.
    #[must_use]
    pub const fn from_read(read: CommandRingControl) -> Self {
        Self::new().with_rsvdp(read.rsvdp())
    }
}

/// DCBAAP: xHCI §5.4.6, Table 5-25.
#[bitfield(u64)]
#[derive(PartialEq, Eq)]
pub struct DeviceContextBaseAddressArrayPointer {
    /// `RsvdZ`, bits 5:0.
    #[bits(6)]
    __: u8,
    /// Device Context Base Address Array Pointer.
    #[bits(58)]
    pub device_context_base_address_array_pointer: Ptr64,
}

/// CONFIG: xHCI §5.4.7, Table 5-26.
#[bitfield(u32)]
#[derive(PartialEq, Eq)]
pub struct Config {
    /// Max Device Slots Enabled (`MaxSlotsEn`).
    pub max_device_slots_enabled: u8,
    /// U3 Entry Enable (U3E).
    pub u3_entry_enable: bool,
    /// Configuration Information Enable (CIE).
    pub configuration_information_enable: bool,
    /// `RsvdP`, bits 31:10.
    #[bits(22)]
    __: u32,
}

/// PORTSC as read: xHCI §5.4.8, Table 5-27.
///
/// The layer forwards the guest's writes of this register as they are, and
/// never writes it on its own, so there is no write view.
#[bitfield(u32, new = false, default = false)]
#[derive(PartialEq, Eq)]
pub struct PortStatusControl {
    /// Current Connect Status (CCS).
    #[bits(1, access = RO)]
    pub current_connect_status: bool,
    /// Port Enabled/Disabled (PED).
    #[bits(1, access = RO)]
    pub port_enabled: bool,
    /// `RsvdZ`, bit 2.
    #[bits(1)]
    __: u8,
    /// Over-current Active (OCA).
    #[bits(1, access = RO)]
    pub over_current_active: bool,
    /// Port Reset (PR).
    #[bits(1, access = RO)]
    pub port_reset: bool,
    /// Port Link State (PLS).
    #[bits(4, access = RO)]
    pub port_link_state: u8,
    /// Port Power (PP).
    #[bits(1, access = RO)]
    pub port_power: bool,
    /// Port Speed: a Protocol Speed ID.
    #[bits(4, access = RO)]
    pub port_speed: PortSpeedId,
    /// Port Indicator Control (PIC).
    #[bits(2, access = RO)]
    pub port_indicator_control: u8,
    /// Port Link State Write Strobe (LWS).
    #[bits(1, access = RO)]
    pub port_link_state_write_strobe: bool,
    /// Connect Status Change (CSC).
    #[bits(1, access = RO)]
    pub connect_status_change: bool,
    /// Port Enabled/Disabled Change (PEC).
    #[bits(1, access = RO)]
    pub port_enabled_change: bool,
    /// Warm Port Reset Change (WRC).
    #[bits(1, access = RO)]
    pub warm_port_reset_change: bool,
    /// Over-current Change (OCC).
    #[bits(1, access = RO)]
    pub over_current_change: bool,
    /// Port Reset Change (PRC).
    #[bits(1, access = RO)]
    pub port_reset_change: bool,
    /// Port Link State Change (PLC).
    #[bits(1, access = RO)]
    pub port_link_state_change: bool,
    /// Port Config Error Change (CEC).
    #[bits(1, access = RO)]
    pub port_config_error_change: bool,
    /// Cold Attach Status (CAS).
    #[bits(1, access = RO)]
    pub cold_attach_status: bool,
    /// Wake on Connect Enable (WCE).
    #[bits(1, access = RO)]
    pub wake_on_connect_enable: bool,
    /// Wake on Disconnect Enable (WDE).
    #[bits(1, access = RO)]
    pub wake_on_disconnect_enable: bool,
    /// Wake on Over-current Enable (WOE).
    #[bits(1, access = RO)]
    pub wake_on_over_current_enable: bool,
    /// `RsvdZ`, bits 29:28.
    #[bits(2)]
    __: u8,
    /// Device Removable (DR).
    #[bits(1, access = RO)]
    pub device_removable: bool,
    /// Warm Port Reset (WPR).
    #[bits(1, access = RO)]
    pub warm_port_reset: bool,
}

/// MFINDEX: xHCI §5.5.1, Table 5-36.
#[bitfield(u32, new = false, default = false)]
#[derive(PartialEq, Eq)]
pub struct MicroframeIndex {
    /// Microframe Index, in 125 µs units.
    #[bits(14, access = RO)]
    pub microframe_index: u16,
    /// `RsvdZ`, bits 31:14.
    #[bits(18)]
    __: u32,
}

/// IMAN as read: xHCI §5.5.2.1, Table 5-38.
#[bitfield(u32, new = false, default = false)]
#[derive(PartialEq, Eq)]
pub struct InterrupterManagement {
    /// Interrupt Pending (IP), write 1 to clear.
    #[bits(1, access = RO)]
    pub interrupt_pending: bool,
    /// Interrupt Enable (IE).
    #[bits(1, access = RO)]
    pub interrupt_enable: bool,
    /// `RsvdP`, bits 31:2.
    #[bits(30, access = RO)]
    pub rsvdp: u32,
}

/// IMAN as written: xHCI §5.5.2.1, Table 5-38.
#[bitfield(u32)]
#[derive(PartialEq, Eq)]
pub struct InterrupterManagementWrite {
    /// Clears Interrupt Pending (IP).
    pub interrupt_pending: bool,
    /// Interrupt Enable (IE).
    pub interrupt_enable: bool,
    /// `RsvdP`, bits 31:2: written as read.
    #[bits(30)]
    pub rsvdp: u32,
}

impl InterrupterManagementWrite {
    /// A write that changes nothing `read` showed: its IE and `RsvdP` bits,
    /// without clearing IP.
    #[must_use]
    pub const fn from_read(read: InterrupterManagement) -> Self {
        Self::new()
            .with_interrupt_enable(read.interrupt_enable())
            .with_rsvdp(read.rsvdp())
    }
}

/// IMOD: xHCI §5.5.2.2, Table 5-39.
#[bitfield(u32)]
#[derive(PartialEq, Eq)]
pub struct InterrupterModeration {
    /// Interrupt Moderation Interval (IMODI), in 250 ns units.
    pub interrupt_moderation_interval: u16,
    /// Interrupt Moderation Counter (IMODC), in 250 ns units.
    pub interrupt_moderation_counter: u16,
}

/// ERSTSZ: xHCI §5.5.2.3.1, Table 5-40.
#[bitfield(u32)]
#[derive(PartialEq, Eq)]
pub struct EventRingSegmentTableSize {
    /// Event Ring Segment Table Size: valid entries of the table.
    pub event_ring_segment_table_size: u16,
    /// `RsvdP`, bits 31:16.
    #[bits(16)]
    __: u16,
}

/// ERSTBA: xHCI §5.5.2.3.2, Table 5-41.
#[bitfield(u64)]
#[derive(PartialEq, Eq)]
pub struct EventRingSegmentTableBaseAddress {
    /// `RsvdP`, bits 5:0.
    #[bits(6)]
    __: u8,
    /// Event Ring Segment Table Base Address.
    #[bits(58)]
    pub event_ring_segment_table_base_address: Ptr64,
}

/// ERDP as read: xHCI §5.5.2.3.3, Table 5-42.
#[bitfield(u64, new = false, default = false)]
#[derive(PartialEq, Eq)]
pub struct EventRingDequeuePointer {
    /// Dequeue ERST Segment Index (DESI).
    #[bits(3, access = RO)]
    pub dequeue_erst_segment_index: u8,
    /// Event Handler Busy (EHB), write 1 to clear.
    #[bits(1, access = RO)]
    pub event_handler_busy: bool,
    /// Event Ring Dequeue Pointer.
    #[bits(60, access = RO)]
    pub event_ring_dequeue_pointer: Ptr16,
}

/// ERDP as written: xHCI §5.5.2.3.3, Table 5-42.
#[bitfield(u64)]
#[derive(PartialEq, Eq)]
pub struct EventRingDequeuePointerWrite {
    /// Dequeue ERST Segment Index (DESI).
    #[bits(3)]
    pub dequeue_erst_segment_index: u8,
    /// Clears Event Handler Busy (EHB).
    pub event_handler_busy: bool,
    /// Event Ring Dequeue Pointer.
    #[bits(60)]
    pub event_ring_dequeue_pointer: Ptr16,
}

impl EventRingDequeuePointerWrite {
    /// A write that changes nothing `read` showed: its DESI and pointer,
    /// without clearing EHB.
    #[must_use]
    pub const fn from_read(read: EventRingDequeuePointer) -> Self {
        Self::new()
            .with_dequeue_erst_segment_index(read.dequeue_erst_segment_index())
            .with_event_ring_dequeue_pointer(read.event_ring_dequeue_pointer())
    }
}

/// A doorbell register: xHCI §5.6, Table 5-43. Reads as 0.
#[bitfield(u32)]
#[derive(PartialEq, Eq)]
pub struct Doorbell {
    /// DB Target: 0 for the command ring on doorbell 0, else the DCI of the
    /// endpoint.
    pub db_target: u8,
    /// `RsvdZ`, bits 15:8.
    __: u8,
    /// DB Stream ID.
    pub db_stream_id: u16,
}

#[cfg(test)]
mod tests {
    //! The golden tables transcribe each register's bit table, independently
    //! of the structs, and compare it with the offsets and widths the structs
    //! generate.

    use super::{
        CapabilityLength, CapabilityParameters1, CapabilityParameters2, CommandRingControl,
        CommandRingControlWrite, Config, DeviceContextBaseAddressArrayPointer,
        DeviceNotificationControl, Doorbell, DoorbellOffset, EventRingDequeuePointer,
        EventRingDequeuePointerWrite, EventRingSegmentTableBaseAddress, EventRingSegmentTableSize,
        InterrupterManagement, InterrupterManagementWrite, InterrupterModeration, MicroframeIndex,
        PageSize, PortStatusControl, RuntimeRegisterSpaceOffset, StructuralParameters1,
        StructuralParameters2, StructuralParameters3, UsbCommand, UsbStatus, UsbStatusClear,
    };
    use crate::{Iova, layout::Ptr16};

    /// A field at bits `high:low`, as `(first bit, width)`.
    const fn bits(high: usize, low: usize) -> (usize, usize) {
        (low, high - low + 1)
    }

    #[test]
    fn capability_registers_are_tables_5_9_to_5_16() {
        type L = CapabilityLength;
        type S1 = StructuralParameters1;
        type S2 = StructuralParameters2;
        type S3 = StructuralParameters3;
        type D = DoorbellOffset;
        type R = RuntimeRegisterSpaceOffset;
        let fields = [
            (
                L::CAPABILITY_REGISTERS_LENGTH_OFFSET,
                L::CAPABILITY_REGISTERS_LENGTH_BITS,
            ),
            (
                L::INTERFACE_VERSION_NUMBER_OFFSET,
                L::INTERFACE_VERSION_NUMBER_BITS,
            ),
            (S1::MAX_DEVICE_SLOTS_OFFSET, S1::MAX_DEVICE_SLOTS_BITS),
            (S1::MAX_INTERRUPTERS_OFFSET, S1::MAX_INTERRUPTERS_BITS),
            (S1::MAX_PORTS_OFFSET, S1::MAX_PORTS_BITS),
            (
                S2::ISOCHRONOUS_SCHEDULING_THRESHOLD_OFFSET,
                S2::ISOCHRONOUS_SCHEDULING_THRESHOLD_BITS,
            ),
            (S2::ERST_MAX_OFFSET, S2::ERST_MAX_BITS),
            (
                S2::MAX_SCRATCHPAD_BUFFERS_HI_OFFSET,
                S2::MAX_SCRATCHPAD_BUFFERS_HI_BITS,
            ),
            (S2::SCRATCHPAD_RESTORE_OFFSET, S2::SCRATCHPAD_RESTORE_BITS),
            (
                S2::MAX_SCRATCHPAD_BUFFERS_LO_OFFSET,
                S2::MAX_SCRATCHPAD_BUFFERS_LO_BITS,
            ),
            (
                S3::U1_DEVICE_EXIT_LATENCY_OFFSET,
                S3::U1_DEVICE_EXIT_LATENCY_BITS,
            ),
            (
                S3::U2_DEVICE_EXIT_LATENCY_OFFSET,
                S3::U2_DEVICE_EXIT_LATENCY_BITS,
            ),
            (
                D::DOORBELL_ARRAY_OFFSET_OFFSET,
                D::DOORBELL_ARRAY_OFFSET_BITS,
            ),
            (
                R::RUNTIME_REGISTER_SPACE_OFFSET_OFFSET,
                R::RUNTIME_REGISTER_SPACE_OFFSET_BITS,
            ),
        ];
        // CAPLENGTH is the byte at 00h and HCIVERSION the word at 02h.
        let spec = [
            bits(7, 0),
            bits(31, 16),
            bits(7, 0),
            bits(18, 8),
            bits(31, 24),
            bits(3, 0),
            bits(7, 4),
            bits(25, 21),
            bits(26, 26),
            bits(31, 27),
            bits(7, 0),
            bits(31, 16),
            bits(31, 2),
            bits(31, 5),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn capability_parameters_are_tables_5_13_and_5_16() {
        type P1 = CapabilityParameters1;
        type P2 = CapabilityParameters2;
        let first = [
            (P1::ADDRESSING_64_OFFSET, P1::ADDRESSING_64_BITS),
            (
                P1::BANDWIDTH_NEGOTIATION_OFFSET,
                P1::BANDWIDTH_NEGOTIATION_BITS,
            ),
            (P1::CONTEXT_SIZE_OFFSET, P1::CONTEXT_SIZE_BITS),
            (P1::PORT_POWER_CONTROL_OFFSET, P1::PORT_POWER_CONTROL_BITS),
            (P1::PORT_INDICATORS_OFFSET, P1::PORT_INDICATORS_BITS),
            (P1::LIGHT_RESET_OFFSET, P1::LIGHT_RESET_BITS),
            (
                P1::LATENCY_TOLERANCE_MESSAGING_OFFSET,
                P1::LATENCY_TOLERANCE_MESSAGING_BITS,
            ),
            (P1::NO_SECONDARY_SID_OFFSET, P1::NO_SECONDARY_SID_BITS),
            (
                P1::PARSE_ALL_EVENT_DATA_OFFSET,
                P1::PARSE_ALL_EVENT_DATA_BITS,
            ),
            (
                P1::STOPPED_SHORT_PACKET_OFFSET,
                P1::STOPPED_SHORT_PACKET_BITS,
            ),
            (P1::STOPPED_EDTLA_OFFSET, P1::STOPPED_EDTLA_BITS),
            (P1::CONTIGUOUS_FRAME_ID_OFFSET, P1::CONTIGUOUS_FRAME_ID_BITS),
            (
                P1::MAX_PRIMARY_STREAM_ARRAY_SIZE_OFFSET,
                P1::MAX_PRIMARY_STREAM_ARRAY_SIZE_BITS,
            ),
            (
                P1::EXTENDED_CAPABILITIES_POINTER_OFFSET,
                P1::EXTENDED_CAPABILITIES_POINTER_BITS,
            ),
        ];
        let spec_first = [
            bits(0, 0),
            bits(1, 1),
            bits(2, 2),
            bits(3, 3),
            bits(4, 4),
            bits(5, 5),
            bits(6, 6),
            bits(7, 7),
            bits(8, 8),
            bits(9, 9),
            bits(10, 10),
            bits(11, 11),
            bits(15, 12),
            bits(31, 16),
        ];
        assert_eq!(first, spec_first);
        let second = [
            (P2::U3_ENTRY_OFFSET, P2::U3_ENTRY_BITS),
            (
                P2::MAX_EXIT_LATENCY_TOO_LARGE_OFFSET,
                P2::MAX_EXIT_LATENCY_TOO_LARGE_BITS,
            ),
            (P2::FORCE_SAVE_CONTEXT_OFFSET, P2::FORCE_SAVE_CONTEXT_BITS),
            (
                P2::COMPLIANCE_TRANSITION_OFFSET,
                P2::COMPLIANCE_TRANSITION_BITS,
            ),
            (P2::LARGE_ESIT_PAYLOAD_OFFSET, P2::LARGE_ESIT_PAYLOAD_BITS),
            (
                P2::CONFIGURATION_INFORMATION_OFFSET,
                P2::CONFIGURATION_INFORMATION_BITS,
            ),
            (P2::EXTENDED_TBC_OFFSET, P2::EXTENDED_TBC_BITS),
            (
                P2::EXTENDED_TBC_TRB_STATUS_OFFSET,
                P2::EXTENDED_TBC_TRB_STATUS_BITS,
            ),
            (P2::EXTENDED_PROPERTY_OFFSET, P2::EXTENDED_PROPERTY_BITS),
            (P2::TRUSTED_IO_OFFSET, P2::TRUSTED_IO_BITS),
        ];
        let spec_second = [
            bits(0, 0),
            bits(1, 1),
            bits(2, 2),
            bits(3, 3),
            bits(4, 4),
            bits(5, 5),
            bits(6, 6),
            bits(7, 7),
            bits(8, 8),
            bits(9, 9),
        ];
        assert_eq!(second, spec_second);
    }

    #[test]
    fn usbcmd_is_table_5_20() {
        type C = UsbCommand;
        let fields = [
            (C::RUN_STOP_OFFSET, C::RUN_STOP_BITS),
            (
                C::HOST_CONTROLLER_RESET_OFFSET,
                C::HOST_CONTROLLER_RESET_BITS,
            ),
            (C::INTERRUPTER_ENABLE_OFFSET, C::INTERRUPTER_ENABLE_BITS),
            (
                C::HOST_SYSTEM_ERROR_ENABLE_OFFSET,
                C::HOST_SYSTEM_ERROR_ENABLE_BITS,
            ),
            (
                C::LIGHT_HOST_CONTROLLER_RESET_OFFSET,
                C::LIGHT_HOST_CONTROLLER_RESET_BITS,
            ),
            (
                C::CONTROLLER_SAVE_STATE_OFFSET,
                C::CONTROLLER_SAVE_STATE_BITS,
            ),
            (
                C::CONTROLLER_RESTORE_STATE_OFFSET,
                C::CONTROLLER_RESTORE_STATE_BITS,
            ),
            (C::ENABLE_WRAP_EVENT_OFFSET, C::ENABLE_WRAP_EVENT_BITS),
            (
                C::ENABLE_U3_MFINDEX_STOP_OFFSET,
                C::ENABLE_U3_MFINDEX_STOP_BITS,
            ),
            (C::CEM_ENABLE_OFFSET, C::CEM_ENABLE_BITS),
            (C::EXTENDED_TBC_ENABLE_OFFSET, C::EXTENDED_TBC_ENABLE_BITS),
            (
                C::EXTENDED_TBC_TRB_STATUS_ENABLE_OFFSET,
                C::EXTENDED_TBC_TRB_STATUS_ENABLE_BITS,
            ),
            (C::VTIO_ENABLE_OFFSET, C::VTIO_ENABLE_BITS),
        ];
        let spec = [
            bits(0, 0),
            bits(1, 1),
            bits(2, 2),
            bits(3, 3),
            bits(7, 7),
            bits(8, 8),
            bits(9, 9),
            bits(10, 10),
            bits(11, 11),
            bits(13, 13),
            bits(14, 14),
            bits(15, 15),
            bits(16, 16),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn usbsts_is_table_5_21_in_both_views() {
        type S = UsbStatus;
        type W = UsbStatusClear;
        let read = [
            (S::HC_HALTED_OFFSET, S::HC_HALTED_BITS),
            (S::HOST_SYSTEM_ERROR_OFFSET, S::HOST_SYSTEM_ERROR_BITS),
            (S::EVENT_INTERRUPT_OFFSET, S::EVENT_INTERRUPT_BITS),
            (S::PORT_CHANGE_DETECT_OFFSET, S::PORT_CHANGE_DETECT_BITS),
            (S::SAVE_STATE_STATUS_OFFSET, S::SAVE_STATE_STATUS_BITS),
            (S::RESTORE_STATE_STATUS_OFFSET, S::RESTORE_STATE_STATUS_BITS),
            (S::SAVE_RESTORE_ERROR_OFFSET, S::SAVE_RESTORE_ERROR_BITS),
            (S::CONTROLLER_NOT_READY_OFFSET, S::CONTROLLER_NOT_READY_BITS),
            (
                S::HOST_CONTROLLER_ERROR_OFFSET,
                S::HOST_CONTROLLER_ERROR_BITS,
            ),
        ];
        let spec = [
            bits(0, 0),
            bits(2, 2),
            bits(3, 3),
            bits(4, 4),
            bits(8, 8),
            bits(9, 9),
            bits(10, 10),
            bits(11, 11),
            bits(12, 12),
        ];
        assert_eq!(read, spec);
        let write = [
            (W::HOST_SYSTEM_ERROR_OFFSET, W::HOST_SYSTEM_ERROR_BITS),
            (W::EVENT_INTERRUPT_OFFSET, W::EVENT_INTERRUPT_BITS),
            (W::PORT_CHANGE_DETECT_OFFSET, W::PORT_CHANGE_DETECT_BITS),
            (W::SAVE_RESTORE_ERROR_OFFSET, W::SAVE_RESTORE_ERROR_BITS),
        ];
        assert_eq!(write, [bits(2, 2), bits(3, 3), bits(4, 4), bits(10, 10)]);
    }

    #[test]
    fn operational_registers_are_tables_5_22_to_5_26() {
        assert_eq!(
            (PageSize::PAGE_SIZE_OFFSET, PageSize::PAGE_SIZE_BITS),
            bits(15, 0)
        );
        assert_eq!(
            (
                DeviceNotificationControl::NOTIFICATION_ENABLE_OFFSET,
                DeviceNotificationControl::NOTIFICATION_ENABLE_BITS
            ),
            bits(15, 0)
        );
        assert_eq!(
            (
                DeviceContextBaseAddressArrayPointer::DEVICE_CONTEXT_BASE_ADDRESS_ARRAY_POINTER_OFFSET,
                DeviceContextBaseAddressArrayPointer::DEVICE_CONTEXT_BASE_ADDRESS_ARRAY_POINTER_BITS
            ),
            bits(63, 6)
        );
        let config = [
            (
                Config::MAX_DEVICE_SLOTS_ENABLED_OFFSET,
                Config::MAX_DEVICE_SLOTS_ENABLED_BITS,
            ),
            (Config::U3_ENTRY_ENABLE_OFFSET, Config::U3_ENTRY_ENABLE_BITS),
            (
                Config::CONFIGURATION_INFORMATION_ENABLE_OFFSET,
                Config::CONFIGURATION_INFORMATION_ENABLE_BITS,
            ),
        ];
        assert_eq!(config, [bits(7, 0), bits(8, 8), bits(9, 9)]);
    }

    #[test]
    fn crcr_is_table_5_24_in_both_views() {
        type R = CommandRingControl;
        type W = CommandRingControlWrite;
        let read = [
            (R::COMMAND_RING_RUNNING_OFFSET, R::COMMAND_RING_RUNNING_BITS),
            (R::RSVDP_OFFSET, R::RSVDP_BITS),
        ];
        assert_eq!(read, [bits(3, 3), bits(5, 4)]);
        let write = [
            (W::RING_CYCLE_STATE_OFFSET, W::RING_CYCLE_STATE_BITS),
            (W::COMMAND_STOP_OFFSET, W::COMMAND_STOP_BITS),
            (W::COMMAND_ABORT_OFFSET, W::COMMAND_ABORT_BITS),
            (W::RSVDP_OFFSET, W::RSVDP_BITS),
            (W::COMMAND_RING_POINTER_OFFSET, W::COMMAND_RING_POINTER_BITS),
        ];
        assert_eq!(
            write,
            [bits(0, 0), bits(1, 1), bits(2, 2), bits(5, 4), bits(63, 6)]
        );
    }

    #[test]
    fn portsc_is_table_5_27() {
        type P = PortStatusControl;
        let fields = [
            (
                P::CURRENT_CONNECT_STATUS_OFFSET,
                P::CURRENT_CONNECT_STATUS_BITS,
            ),
            (P::PORT_ENABLED_OFFSET, P::PORT_ENABLED_BITS),
            (P::OVER_CURRENT_ACTIVE_OFFSET, P::OVER_CURRENT_ACTIVE_BITS),
            (P::PORT_RESET_OFFSET, P::PORT_RESET_BITS),
            (P::PORT_LINK_STATE_OFFSET, P::PORT_LINK_STATE_BITS),
            (P::PORT_POWER_OFFSET, P::PORT_POWER_BITS),
            (P::PORT_SPEED_OFFSET, P::PORT_SPEED_BITS),
            (
                P::PORT_INDICATOR_CONTROL_OFFSET,
                P::PORT_INDICATOR_CONTROL_BITS,
            ),
            (
                P::PORT_LINK_STATE_WRITE_STROBE_OFFSET,
                P::PORT_LINK_STATE_WRITE_STROBE_BITS,
            ),
            (
                P::CONNECT_STATUS_CHANGE_OFFSET,
                P::CONNECT_STATUS_CHANGE_BITS,
            ),
            (P::PORT_ENABLED_CHANGE_OFFSET, P::PORT_ENABLED_CHANGE_BITS),
            (
                P::WARM_PORT_RESET_CHANGE_OFFSET,
                P::WARM_PORT_RESET_CHANGE_BITS,
            ),
            (P::OVER_CURRENT_CHANGE_OFFSET, P::OVER_CURRENT_CHANGE_BITS),
            (P::PORT_RESET_CHANGE_OFFSET, P::PORT_RESET_CHANGE_BITS),
            (
                P::PORT_LINK_STATE_CHANGE_OFFSET,
                P::PORT_LINK_STATE_CHANGE_BITS,
            ),
            (
                P::PORT_CONFIG_ERROR_CHANGE_OFFSET,
                P::PORT_CONFIG_ERROR_CHANGE_BITS,
            ),
            (P::COLD_ATTACH_STATUS_OFFSET, P::COLD_ATTACH_STATUS_BITS),
            (
                P::WAKE_ON_CONNECT_ENABLE_OFFSET,
                P::WAKE_ON_CONNECT_ENABLE_BITS,
            ),
            (
                P::WAKE_ON_DISCONNECT_ENABLE_OFFSET,
                P::WAKE_ON_DISCONNECT_ENABLE_BITS,
            ),
            (
                P::WAKE_ON_OVER_CURRENT_ENABLE_OFFSET,
                P::WAKE_ON_OVER_CURRENT_ENABLE_BITS,
            ),
            (P::DEVICE_REMOVABLE_OFFSET, P::DEVICE_REMOVABLE_BITS),
            (P::WARM_PORT_RESET_OFFSET, P::WARM_PORT_RESET_BITS),
        ];
        let spec = [
            bits(0, 0),
            bits(1, 1),
            bits(3, 3),
            bits(4, 4),
            bits(8, 5),
            bits(9, 9),
            bits(13, 10),
            bits(15, 14),
            bits(16, 16),
            bits(17, 17),
            bits(18, 18),
            bits(19, 19),
            bits(20, 20),
            bits(21, 21),
            bits(22, 22),
            bits(23, 23),
            bits(24, 24),
            bits(25, 25),
            bits(26, 26),
            bits(27, 27),
            bits(30, 30),
            bits(31, 31),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn runtime_registers_are_tables_5_36_to_5_43() {
        type R = EventRingDequeuePointer;
        type W = EventRingDequeuePointerWrite;
        assert_eq!(
            (
                MicroframeIndex::MICROFRAME_INDEX_OFFSET,
                MicroframeIndex::MICROFRAME_INDEX_BITS
            ),
            bits(13, 0)
        );
        let iman = [
            (
                InterrupterManagement::INTERRUPT_PENDING_OFFSET,
                InterrupterManagement::INTERRUPT_PENDING_BITS,
            ),
            (
                InterrupterManagement::INTERRUPT_ENABLE_OFFSET,
                InterrupterManagement::INTERRUPT_ENABLE_BITS,
            ),
            (
                InterrupterManagement::RSVDP_OFFSET,
                InterrupterManagement::RSVDP_BITS,
            ),
        ];
        let iman_write = [
            (
                InterrupterManagementWrite::INTERRUPT_PENDING_OFFSET,
                InterrupterManagementWrite::INTERRUPT_PENDING_BITS,
            ),
            (
                InterrupterManagementWrite::INTERRUPT_ENABLE_OFFSET,
                InterrupterManagementWrite::INTERRUPT_ENABLE_BITS,
            ),
            (
                InterrupterManagementWrite::RSVDP_OFFSET,
                InterrupterManagementWrite::RSVDP_BITS,
            ),
        ];
        let spec = [bits(0, 0), bits(1, 1), bits(31, 2)];
        assert_eq!(iman, spec);
        assert_eq!(iman_write, spec);
        let imod = [
            (
                InterrupterModeration::INTERRUPT_MODERATION_INTERVAL_OFFSET,
                InterrupterModeration::INTERRUPT_MODERATION_INTERVAL_BITS,
            ),
            (
                InterrupterModeration::INTERRUPT_MODERATION_COUNTER_OFFSET,
                InterrupterModeration::INTERRUPT_MODERATION_COUNTER_BITS,
            ),
        ];
        assert_eq!(imod, [bits(15, 0), bits(31, 16)]);
        assert_eq!(
            (
                EventRingSegmentTableSize::EVENT_RING_SEGMENT_TABLE_SIZE_OFFSET,
                EventRingSegmentTableSize::EVENT_RING_SEGMENT_TABLE_SIZE_BITS
            ),
            bits(15, 0)
        );
        assert_eq!(
            (
                EventRingSegmentTableBaseAddress::EVENT_RING_SEGMENT_TABLE_BASE_ADDRESS_OFFSET,
                EventRingSegmentTableBaseAddress::EVENT_RING_SEGMENT_TABLE_BASE_ADDRESS_BITS
            ),
            bits(63, 6)
        );
        let erdp = [
            (
                R::DEQUEUE_ERST_SEGMENT_INDEX_OFFSET,
                R::DEQUEUE_ERST_SEGMENT_INDEX_BITS,
            ),
            (R::EVENT_HANDLER_BUSY_OFFSET, R::EVENT_HANDLER_BUSY_BITS),
            (
                R::EVENT_RING_DEQUEUE_POINTER_OFFSET,
                R::EVENT_RING_DEQUEUE_POINTER_BITS,
            ),
        ];
        let erdp_write = [
            (
                W::DEQUEUE_ERST_SEGMENT_INDEX_OFFSET,
                W::DEQUEUE_ERST_SEGMENT_INDEX_BITS,
            ),
            (W::EVENT_HANDLER_BUSY_OFFSET, W::EVENT_HANDLER_BUSY_BITS),
            (
                W::EVENT_RING_DEQUEUE_POINTER_OFFSET,
                W::EVENT_RING_DEQUEUE_POINTER_BITS,
            ),
        ];
        let spec = [bits(2, 0), bits(3, 3), bits(63, 4)];
        assert_eq!(erdp, spec);
        assert_eq!(erdp_write, spec);
        let doorbell = [
            (Doorbell::DB_TARGET_OFFSET, Doorbell::DB_TARGET_BITS),
            (Doorbell::DB_STREAM_ID_OFFSET, Doorbell::DB_STREAM_ID_BITS),
        ];
        assert_eq!(doorbell, [bits(7, 0), bits(31, 16)]);
    }

    #[test]
    fn writing_back_what_was_read_sets_no_write_1_bit() {
        // Every status bit set, every RsvdP bit set.
        let status = UsbStatus::from_bits(u32::MAX);
        assert!(status.event_interrupt() && status.host_system_error());
        assert_eq!(UsbStatusClear::new().into_bits(), 0);

        let iman = InterrupterManagement::from_bits(u32::MAX);
        let write = InterrupterManagementWrite::from_read(iman);
        assert!(!write.interrupt_pending());
        assert!(write.interrupt_enable());
        assert_eq!(write.into_bits(), u32::MAX - 1);

        let crcr = CommandRingControl::from_bits(u64::MAX);
        let write = CommandRingControlWrite::from_read(crcr);
        assert!(!write.command_stop() && !write.command_abort());
        assert_eq!(write.rsvdp(), 3);
        assert_eq!(write.into_bits(), 0b11_0000);

        let pointer = Ptr16::new(Iova::new(0x9_8765_4320)).expect("aligned");
        let erdp = EventRingDequeuePointer::from_bits(
            EventRingDequeuePointerWrite::new()
                .with_dequeue_erst_segment_index(5)
                .with_event_handler_busy(true)
                .with_event_ring_dequeue_pointer(pointer)
                .into_bits(),
        );
        assert!(erdp.event_handler_busy());
        let write = EventRingDequeuePointerWrite::from_read(erdp);
        assert!(!write.event_handler_busy());
        assert_eq!(write.dequeue_erst_segment_index(), 5);
        assert_eq!(write.event_ring_dequeue_pointer(), pointer);
    }

    #[test]
    fn a_port_reports_its_speed_and_changes() {
        // Connected, enabled, powered, Port Speed 3, CSC and PRC set.
        let port = PortStatusControl::from_bits(0x0022_0E03);
        assert!(port.current_connect_status() && port.port_enabled());
        assert!(port.port_power());
        assert_eq!(port.port_speed().get(), 3);
        assert!(port.connect_status_change() && port.port_reset_change());
        assert!(!port.port_enabled_change());
    }
}
