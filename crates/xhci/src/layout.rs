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
mod context;
mod enums;
mod regs;
mod tables;
mod trb;

pub use self::{
    aligned::{
        AddContextFlags, Aligned, CompletionParameter, ContextFlags, DropContextFlags, EndpointId,
        InterrupterTarget, Ptr16, Ptr64, PtrPage, ResidualLength, TdSize, TransferLength,
    },
    codes::{CompletionCodeRaw, EndpointStateRaw, PortSpeedId, SlotStateRaw, TrbTypeCode},
    context::{
        ContextStride, DeviceContext, EndpointContext, EndpointContextDword0,
        EndpointContextDword1, EndpointContextDword4, InputContext, InputControlContext,
        InputControlContextDword0, InputControlContextDword1, InputControlContextDword7,
        SlotContext, SlotContextDword0, SlotContextDword1, SlotContextDword2, SlotContextDword3,
        TrDequeuePointer,
    },
    enums::{
        CompletionCode, DefaultSpeed, EndpointState, EndpointType, SlotState, TransferType, TrbType,
    },
    regs::{
        CapabilityLength, CapabilityParameters1, CapabilityParameters2, CommandRingControl,
        CommandRingControlWrite, Config, DeviceContextBaseAddressArrayPointer,
        DeviceNotificationControl, Doorbell, DoorbellOffset, EventRingDequeuePointer,
        EventRingDequeuePointerWrite, EventRingSegmentTableBaseAddress, EventRingSegmentTableSize,
        InterrupterManagement, InterrupterManagementWrite, InterrupterModeration, MicroframeIndex,
        PageSize, PortStatusControl, RuntimeRegisterSpaceOffset, StructuralParameters1,
        StructuralParameters2, StructuralParameters3, UsbCommand, UsbStatus, UsbStatusClear,
        UsbStatusImage,
    },
    tables::{DcbaaEntry, DcbaaScratchpadEntry, EventRingSegmentTableEntry, ScratchpadBufferEntry},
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
