//! The xHCI specification's registers and data structures, as types.
//!
//! Every type here is one figure or table of the xHCI specification, named
//! as the specification names it, with its fields in the specification's bit
//! order and its reserved bits written out, so that it can be compared line by
//! line with the text it cites. Nothing here behaves: decoding and encoding
//! is all there is. Every register and data structure field is little-endian
//! (xHCI §5.1.1, §6).

mod aligned;
mod codes;
mod enums;
mod trb;

pub use self::{
    aligned::{
        Aligned, CompletionParameter, EndpointId, InterrupterTarget, Ptr16, Ptr64, PtrPage,
        ResidualLength, TdSize, TransferLength,
    },
    codes::{CompletionCodeRaw, EndpointStateRaw, PortSpeedId, SlotStateRaw, TrbTypeCode},
    enums::{
        CompletionCode, DefaultSpeed, EndpointState, EndpointType, SlotState, TransferType, TrbType,
    },
    trb::{
        AddressDeviceCommandTrb, BandwidthRequestEventTrb, CommandCompletionEventTrb,
        ConfigureEndpointCommandTrb, DataStageTrb, DeviceNotificationEventTrb,
        DisableSlotCommandTrb, DoorbellEventTrb, EnableSlotCommandTrb, EvaluateContextCommandTrb,
        EventDataTrb, HostControllerEventTrb, IsochTrb, LinkTrb, MfindexWrapEventTrb,
        NoOpCommandTrb, NoOpTrb, NormalTrb, PortStatusChangeEventTrb, ResetDeviceCommandTrb,
        ResetEndpointCommandTrb, SetTrDequeuePointerCommandTrb, SetupStageTrb, StatusStageTrb,
        StopEndpointCommandTrb, TransferEventTrb, Trb, TrbView,
    },
};
