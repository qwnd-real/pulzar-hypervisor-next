//! The values the specification defines for a field, by name.
//!
//! Each enum is one table of the xHCI specification, with the table's values
//! as discriminants. Every value a field can hold decodes: one the table does
//! not define becomes the enum's fallback variant, so decoding cannot fail and
//! cannot tell such values apart. Fields whose undefined values must survive a
//! copy therefore hold a code (`super::codes`), which names its value through
//! one of these enums but keeps it as it was.

use bitfield_struct::bitenum;

/// TRB Type: xHCI §6.4.6, Table 6-91.
#[bitenum]
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrbType {
    /// Reserved (0), and every value the table leaves reserved or to vendors
    /// (26-31, 40-63).
    #[fallback]
    Reserved = 0,
    /// Normal (1).
    Normal = 1,
    /// Setup Stage (2).
    SetupStage = 2,
    /// Data Stage (3).
    DataStage = 3,
    /// Status Stage (4).
    StatusStage = 4,
    /// Isoch (5).
    Isoch = 5,
    /// Link (6).
    Link = 6,
    /// Event Data (7).
    EventData = 7,
    /// No-Op (8), on a transfer ring.
    NoOp = 8,
    /// Enable Slot Command (9).
    EnableSlotCommand = 9,
    /// Disable Slot Command (10).
    DisableSlotCommand = 10,
    /// Address Device Command (11).
    AddressDeviceCommand = 11,
    /// Configure Endpoint Command (12).
    ConfigureEndpointCommand = 12,
    /// Evaluate Context Command (13).
    EvaluateContextCommand = 13,
    /// Reset Endpoint Command (14).
    ResetEndpointCommand = 14,
    /// Stop Endpoint Command (15).
    StopEndpointCommand = 15,
    /// Set TR Dequeue Pointer Command (16).
    SetTrDequeuePointerCommand = 16,
    /// Reset Device Command (17).
    ResetDeviceCommand = 17,
    /// Force Event Command (18), used with virtualization only.
    ForceEventCommand = 18,
    /// Negotiate Bandwidth Command (19).
    NegotiateBandwidthCommand = 19,
    /// Set Latency Tolerance Value Command (20).
    SetLatencyToleranceValueCommand = 20,
    /// Get Port Bandwidth Command (21).
    GetPortBandwidthCommand = 21,
    /// Force Header Command (22).
    ForceHeaderCommand = 22,
    /// No Op Command (23), on the command ring.
    NoOpCommand = 23,
    /// Get Extended Property Command (24).
    GetExtendedPropertyCommand = 24,
    /// Set Extended Property Command (25).
    SetExtendedPropertyCommand = 25,
    /// Transfer Event (32).
    TransferEvent = 32,
    /// Command Completion Event (33).
    CommandCompletionEvent = 33,
    /// Port Status Change Event (34).
    PortStatusChangeEvent = 34,
    /// Bandwidth Request Event (35).
    BandwidthRequestEvent = 35,
    /// Doorbell Event (36), used with virtualization only.
    DoorbellEvent = 36,
    /// Host Controller Event (37).
    HostControllerEvent = 37,
    /// Device Notification Event (38).
    DeviceNotificationEvent = 38,
    /// MFINDEX Wrap Event (39).
    MfindexWrapEvent = 39,
}

/// Completion Code: xHCI §6.4.5, Table 6-90.
#[bitenum]
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompletionCode {
    /// Invalid (0): the field was not updated.
    Invalid = 0,
    /// Success (1).
    Success = 1,
    /// Data Buffer Error (2).
    DataBufferError = 2,
    /// Babble Detected Error (3).
    BabbleDetectedError = 3,
    /// USB Transaction Error (4).
    UsbTransactionError = 4,
    /// TRB Error (5).
    TrbError = 5,
    /// Stall Error (6).
    StallError = 6,
    /// Resource Error (7).
    ResourceError = 7,
    /// Bandwidth Error (8).
    BandwidthError = 8,
    /// No Slots Available Error (9).
    NoSlotsAvailableError = 9,
    /// Invalid Stream Type Error (10).
    InvalidStreamTypeError = 10,
    /// Slot Not Enabled Error (11).
    SlotNotEnabledError = 11,
    /// Endpoint Not Enabled Error (12).
    EndpointNotEnabledError = 12,
    /// Short Packet (13).
    ShortPacket = 13,
    /// Ring Underrun (14).
    RingUnderrun = 14,
    /// Ring Overrun (15).
    RingOverrun = 15,
    /// VF Event Ring Full Error (16).
    VfEventRingFullError = 16,
    /// Parameter Error (17).
    ParameterError = 17,
    /// Bandwidth Overrun Error (18).
    BandwidthOverrunError = 18,
    /// Context State Error (19).
    ContextStateError = 19,
    /// No Ping Response Error (20).
    NoPingResponseError = 20,
    /// Event Ring Full Error (21).
    EventRingFullError = 21,
    /// Incompatible Device Error (22).
    IncompatibleDeviceError = 22,
    /// Missed Service Error (23).
    MissedServiceError = 23,
    /// Command Ring Stopped (24).
    CommandRingStopped = 24,
    /// Command Aborted (25).
    CommandAborted = 25,
    /// Stopped (26).
    Stopped = 26,
    /// Stopped - Length Invalid (27).
    StoppedLengthInvalid = 27,
    /// Stopped - Short Packet (28).
    StoppedShortPacket = 28,
    /// Max Exit Latency Too Large Error (29).
    MaxExitLatencyTooLargeError = 29,
    /// Reserved (30), and every value the table leaves reserved or to vendors
    /// (37-255).
    #[fallback]
    Reserved = 30,
    /// Isoch Buffer Overrun (31).
    IsochBufferOverrun = 31,
    /// Event Lost Error (32).
    EventLostError = 32,
    /// Undefined Error (33).
    UndefinedError = 33,
    /// Invalid Stream ID Error (34).
    InvalidStreamIdError = 34,
    /// Secondary Bandwidth Error (35).
    SecondaryBandwidthError = 35,
    /// Split Transaction Error (36).
    SplitTransactionError = 36,
}

/// Endpoint State (EP State) of an Endpoint Context: xHCI Table 6-8.
#[bitenum]
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndpointState {
    /// Disabled (0): the endpoint is not operational.
    Disabled = 0,
    /// Running (1): waiting for a doorbell or processing TDs.
    Running = 1,
    /// Halted (2): a halt condition was detected on the USB.
    Halted = 2,
    /// Stopped (3): by a Stop Endpoint Command, or recovering from a halt.
    Stopped = 3,
    /// Error (4): by a TRB Error.
    Error = 4,
    /// Reserved (5-7).
    #[fallback]
    Reserved = 5,
}

/// Endpoint Type (EP Type) of an Endpoint Context: xHCI Table 6-9.
///
/// The table defines every value of its three bits, so this decodes
/// losslessly; [`Self::NotValid`] doubles as the fallback the decoder needs
/// and never takes.
#[bitenum]
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndpointType {
    /// Not Valid (0).
    #[fallback]
    NotValid = 0,
    /// Isoch Out (1).
    IsochOut = 1,
    /// Bulk Out (2).
    BulkOut = 2,
    /// Interrupt Out (3).
    InterruptOut = 3,
    /// Control, bidirectional (4).
    Control = 4,
    /// Isoch In (5).
    IsochIn = 5,
    /// Bulk In (6).
    BulkIn = 6,
    /// Interrupt In (7).
    InterruptIn = 7,
}

/// Slot State of a Slot Context: xHCI Table 6-7, §4.5.3.
#[bitenum]
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotState {
    /// Disabled or Enabled (0): the two are not told apart.
    DisabledEnabled = 0,
    /// Default (1).
    Default = 1,
    /// Addressed (2).
    Addressed = 2,
    /// Configured (3).
    Configured = 3,
    /// Reserved (4-31).
    #[fallback]
    Reserved = 4,
}

/// Transfer Type (TRT) of a Setup Stage TRB: xHCI Table 6-26.
///
/// Only one value is reserved, and it is the fallback, so this decodes
/// losslessly.
#[bitenum]
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferType {
    /// No Data Stage (0).
    NoDataStage = 0,
    /// Reserved (1).
    #[fallback]
    Reserved = 1,
    /// OUT Data Stage (2).
    OutDataStage = 2,
    /// IN Data Stage (3).
    InDataStage = 3,
}

/// The default meaning of a Protocol Speed ID: xHCI §7.2.2.1.1, Table 7-13.
///
/// A port reports these values only if its Supported Protocol capability
/// defines no PSI Dwords (PSIC = 0); otherwise every speed ID is defined by a
/// PSI Dword of its own.
#[bitenum]
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefaultSpeed {
    /// Undefined (0), and every value the table does not define (8-15).
    #[fallback]
    Undefined = 0,
    /// Full-speed, 12 Mb/s, USB 2.0 (1).
    FullSpeed = 1,
    /// Low-speed, 1.5 Mb/s, USB 2.0 (2).
    LowSpeed = 2,
    /// High-speed, 480 Mb/s, USB 2.0 (3).
    HighSpeed = 3,
    /// `SuperSpeed` Gen1 x1, 5 Gb/s, USB 3.x (4).
    SuperSpeedGen1x1 = 4,
    /// `SuperSpeedPlus` Gen2 x1, 10 Gb/s, USB 3.1 (5).
    SuperSpeedPlusGen2x1 = 5,
    /// `SuperSpeedPlus` Gen1 x2, 5 Gb/s, USB 3.2 (6).
    SuperSpeedPlusGen1x2 = 6,
    /// `SuperSpeedPlus` Gen2 x2, 10 Gb/s, USB 3.2 (7).
    SuperSpeedPlusGen2x2 = 7,
}

#[cfg(test)]
mod tests {
    //! Each table transcribed from the specification's text, value by value,
    //! against the enum: every listed value decodes to its variant and encodes
    //! back, and every value the table does not list decodes to the fallback.

    use super::{
        CompletionCode, DefaultSpeed, EndpointState, EndpointType, SlotState, TransferType, TrbType,
    };

    /// Asserts that `decode` maps each `(value, variant)` of `table` to its
    /// variant, that `encode` maps it back, and that every other value below
    /// `limit` decodes to `fallback`.
    fn check<T: Copy + PartialEq + core::fmt::Debug>(
        table: &[(u8, T)],
        fallback: T,
        limit: u16,
        decode: fn(u8) -> T,
        encode: fn(T) -> u8,
    ) {
        for value in 0..limit {
            let value = u8::try_from(value).expect("a field of at most eight bits");
            match table.iter().find(|(listed, _)| *listed == value) {
                Some(&(_, variant)) => {
                    assert_eq!(decode(value), variant, "{value}");
                    assert_eq!(encode(variant), value, "{value}");
                }
                None => assert_eq!(decode(value), fallback, "{value}"),
            }
        }
    }

    #[test]
    fn trb_types_are_table_6_91() {
        let table = [
            (0, TrbType::Reserved),
            (1, TrbType::Normal),
            (2, TrbType::SetupStage),
            (3, TrbType::DataStage),
            (4, TrbType::StatusStage),
            (5, TrbType::Isoch),
            (6, TrbType::Link),
            (7, TrbType::EventData),
            (8, TrbType::NoOp),
            (9, TrbType::EnableSlotCommand),
            (10, TrbType::DisableSlotCommand),
            (11, TrbType::AddressDeviceCommand),
            (12, TrbType::ConfigureEndpointCommand),
            (13, TrbType::EvaluateContextCommand),
            (14, TrbType::ResetEndpointCommand),
            (15, TrbType::StopEndpointCommand),
            (16, TrbType::SetTrDequeuePointerCommand),
            (17, TrbType::ResetDeviceCommand),
            (18, TrbType::ForceEventCommand),
            (19, TrbType::NegotiateBandwidthCommand),
            (20, TrbType::SetLatencyToleranceValueCommand),
            (21, TrbType::GetPortBandwidthCommand),
            (22, TrbType::ForceHeaderCommand),
            (23, TrbType::NoOpCommand),
            (24, TrbType::GetExtendedPropertyCommand),
            (25, TrbType::SetExtendedPropertyCommand),
            (32, TrbType::TransferEvent),
            (33, TrbType::CommandCompletionEvent),
            (34, TrbType::PortStatusChangeEvent),
            (35, TrbType::BandwidthRequestEvent),
            (36, TrbType::DoorbellEvent),
            (37, TrbType::HostControllerEvent),
            (38, TrbType::DeviceNotificationEvent),
            (39, TrbType::MfindexWrapEvent),
        ];
        check(
            &table,
            TrbType::Reserved,
            64,
            TrbType::from_bits,
            TrbType::into_bits,
        );
    }

    #[test]
    fn completion_codes_are_table_6_90() {
        let table = [
            (0, CompletionCode::Invalid),
            (1, CompletionCode::Success),
            (2, CompletionCode::DataBufferError),
            (3, CompletionCode::BabbleDetectedError),
            (4, CompletionCode::UsbTransactionError),
            (5, CompletionCode::TrbError),
            (6, CompletionCode::StallError),
            (7, CompletionCode::ResourceError),
            (8, CompletionCode::BandwidthError),
            (9, CompletionCode::NoSlotsAvailableError),
            (10, CompletionCode::InvalidStreamTypeError),
            (11, CompletionCode::SlotNotEnabledError),
            (12, CompletionCode::EndpointNotEnabledError),
            (13, CompletionCode::ShortPacket),
            (14, CompletionCode::RingUnderrun),
            (15, CompletionCode::RingOverrun),
            (16, CompletionCode::VfEventRingFullError),
            (17, CompletionCode::ParameterError),
            (18, CompletionCode::BandwidthOverrunError),
            (19, CompletionCode::ContextStateError),
            (20, CompletionCode::NoPingResponseError),
            (21, CompletionCode::EventRingFullError),
            (22, CompletionCode::IncompatibleDeviceError),
            (23, CompletionCode::MissedServiceError),
            (24, CompletionCode::CommandRingStopped),
            (25, CompletionCode::CommandAborted),
            (26, CompletionCode::Stopped),
            (27, CompletionCode::StoppedLengthInvalid),
            (28, CompletionCode::StoppedShortPacket),
            (29, CompletionCode::MaxExitLatencyTooLargeError),
            (30, CompletionCode::Reserved),
            (31, CompletionCode::IsochBufferOverrun),
            (32, CompletionCode::EventLostError),
            (33, CompletionCode::UndefinedError),
            (34, CompletionCode::InvalidStreamIdError),
            (35, CompletionCode::SecondaryBandwidthError),
            (36, CompletionCode::SplitTransactionError),
        ];
        check(
            &table,
            CompletionCode::Reserved,
            256,
            CompletionCode::from_bits,
            CompletionCode::into_bits,
        );
    }

    #[test]
    fn endpoint_states_are_table_6_8() {
        let table = [
            (0, EndpointState::Disabled),
            (1, EndpointState::Running),
            (2, EndpointState::Halted),
            (3, EndpointState::Stopped),
            (4, EndpointState::Error),
            (5, EndpointState::Reserved),
        ];
        check(
            &table,
            EndpointState::Reserved,
            8,
            EndpointState::from_bits,
            EndpointState::into_bits,
        );
    }

    #[test]
    fn endpoint_types_are_table_6_9() {
        let table = [
            (0, EndpointType::NotValid),
            (1, EndpointType::IsochOut),
            (2, EndpointType::BulkOut),
            (3, EndpointType::InterruptOut),
            (4, EndpointType::Control),
            (5, EndpointType::IsochIn),
            (6, EndpointType::BulkIn),
            (7, EndpointType::InterruptIn),
        ];
        check(
            &table,
            EndpointType::NotValid,
            8,
            EndpointType::from_bits,
            EndpointType::into_bits,
        );
    }

    #[test]
    fn slot_states_are_table_6_7() {
        let table = [
            (0, SlotState::DisabledEnabled),
            (1, SlotState::Default),
            (2, SlotState::Addressed),
            (3, SlotState::Configured),
            (4, SlotState::Reserved),
        ];
        check(
            &table,
            SlotState::Reserved,
            32,
            SlotState::from_bits,
            SlotState::into_bits,
        );
    }

    #[test]
    fn transfer_types_are_table_6_26() {
        let table = [
            (0, TransferType::NoDataStage),
            (1, TransferType::Reserved),
            (2, TransferType::OutDataStage),
            (3, TransferType::InDataStage),
        ];
        check(
            &table,
            TransferType::Reserved,
            4,
            TransferType::from_bits,
            TransferType::into_bits,
        );
    }

    #[test]
    fn default_speeds_are_table_7_13() {
        let table = [
            (0, DefaultSpeed::Undefined),
            (1, DefaultSpeed::FullSpeed),
            (2, DefaultSpeed::LowSpeed),
            (3, DefaultSpeed::HighSpeed),
            (4, DefaultSpeed::SuperSpeedGen1x1),
            (5, DefaultSpeed::SuperSpeedPlusGen2x1),
            (6, DefaultSpeed::SuperSpeedPlusGen1x2),
            (7, DefaultSpeed::SuperSpeedPlusGen2x2),
        ];
        check(
            &table,
            DefaultSpeed::Undefined,
            16,
            DefaultSpeed::from_bits,
            DefaultSpeed::into_bits,
        );
    }
}
