//! Transfer Request Blocks: xHCI §4.11.1 and §6.4.
//!
//! A TRB is 16 bytes, four little-endian Dwords, which each type here holds as
//! one 128-bit value: Dword 0 is bits 31:0 and Dword 3 bits 127:96, so a field
//! at bits `h:l` of the Dword at offset `o` is at bits `8o + h : 8o + l` here.
//! Every type is also the TRB's memory image, read and written with
//! `zerocopy`.
//!
//! [`Trb`] is the template every TRB follows (Figure 4-13): what can be known
//! of one before its type is. Each other type is one figure of §6.4; a
//! [`Trb`] of that type is viewed through it with [`Trb::view`].

use bitfield_struct::bitfield;
use usb::{Direction, RequestType, SetupPacket};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout, Unaligned, little_endian::U128};

use super::{
    CompletionCodeRaw, CompletionParameter, EndpointId, InterrupterTarget, Ptr16, ResidualLength,
    TdSize, TransferLength, TransferType, TrbType, TrbTypeCode,
};

/// Any TRB, before its type is known: the TRB Template, xHCI §4.11.1,
/// Figure 4-13.
///
/// Every TRB keeps its Cycle bit in bit 0 and its type in bits 15:10 of its
/// Control component; everything else depends on the type.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct Trb {
    /// Dwords 0-1: the Parameter component.
    pub parameter: u64,
    /// Dword 2: the Status component.
    pub status: u32,
    /// Dword 3 bit 0: Cycle bit (C).
    pub cycle_bit: bool,
    /// Dword 3 bits 9:1: defined by the TRB's type.
    #[bits(9)]
    __: u16,
    /// Dword 3 bits 15:10: TRB Type.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// Dword 3 bits 31:16: defined by the TRB's type.
    #[bits(16)]
    __: u16,
}

impl Trb {
    /// The TRB whose memory image is `bytes`.
    #[must_use]
    pub const fn from_le_bytes(bytes: [u8; 16]) -> Self {
        zerocopy::transmute!(bytes)
    }

    /// This TRB's memory image.
    #[must_use]
    pub const fn to_le_bytes(self) -> [u8; 16] {
        zerocopy::transmute!(self)
    }

    /// This TRB through the layout of its type, if its TRB Type is `T`'s.
    #[must_use]
    pub fn view<T: TrbView>(self) -> Option<T> {
        (self.trb_type().known() == Some(T::TYPE)).then(|| T::from_trb(self))
    }
}

/// A TRB of one type, through that type's layout.
pub trait TrbView: Copy {
    /// The type this layout is for.
    const TYPE: TrbType;

    /// `trb`'s bits through this layout, whatever its TRB Type says.
    fn from_trb(trb: Trb) -> Self;

    /// The same bits as a TRB of any type.
    fn into_trb(self) -> Trb;

    /// A TRB of this type with every other field zero, which is how every TRB
    /// is initialized (xHCI §4.11.1.1).
    #[must_use]
    fn typed() -> Self {
        Self::from_trb(Trb::new().with_trb_type(Self::TYPE.into()))
    }
}

/// Implements [`TrbView`] for each layout and the TRB Type it is for.
macro_rules! views {
    ($($view:ident: $kind:ident,)*) => {$(
        impl TrbView for $view {
            const TYPE: TrbType = TrbType::$kind;

            fn from_trb(trb: Trb) -> Self {
                Self::from_bits(trb.into_bits())
            }

            fn into_trb(self) -> Trb {
                Trb::from_bits(self.into_bits())
            }
        }
    )*};
}

views! {
    NormalTrb: Normal,
    SetupStageTrb: SetupStage,
    DataStageTrb: DataStage,
    StatusStageTrb: StatusStage,
    IsochTrb: Isoch,
    NoOpTrb: NoOp,
    LinkTrb: Link,
    EventDataTrb: EventData,
    TransferEventTrb: TransferEvent,
    CommandCompletionEventTrb: CommandCompletionEvent,
    PortStatusChangeEventTrb: PortStatusChangeEvent,
    BandwidthRequestEventTrb: BandwidthRequestEvent,
    DoorbellEventTrb: DoorbellEvent,
    HostControllerEventTrb: HostControllerEvent,
    DeviceNotificationEventTrb: DeviceNotificationEvent,
    MfindexWrapEventTrb: MfindexWrapEvent,
    NoOpCommandTrb: NoOpCommand,
    EnableSlotCommandTrb: EnableSlotCommand,
    DisableSlotCommandTrb: DisableSlotCommand,
    AddressDeviceCommandTrb: AddressDeviceCommand,
    ConfigureEndpointCommandTrb: ConfigureEndpointCommand,
    EvaluateContextCommandTrb: EvaluateContextCommand,
    ResetEndpointCommandTrb: ResetEndpointCommand,
    StopEndpointCommandTrb: StopEndpointCommand,
    SetTrDequeuePointerCommandTrb: SetTrDequeuePointerCommand,
    ResetDeviceCommandTrb: ResetDeviceCommand,
}

/// Normal TRB: xHCI §6.4.1.1, Figure 6-8, Tables 6-20 to 6-22.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct NormalTrb {
    /// Data Buffer Pointer: the buffer's address, or with IDT its first eight
    /// bytes.
    pub data_buffer_pointer: u64,
    /// TRB Transfer Length.
    #[bits(17)]
    pub trb_transfer_length: TransferLength,
    /// TD Size.
    #[bits(5)]
    pub td_size: TdSize,
    /// Interrupter Target.
    #[bits(10)]
    pub interrupter_target: InterrupterTarget,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// Evaluate Next TRB (ENT).
    pub evaluate_next_trb: bool,
    /// Interrupt-on Short Packet (ISP).
    pub interrupt_on_short_packet: bool,
    /// No Snoop (NS).
    pub no_snoop: bool,
    /// Chain bit (CH).
    pub chain_bit: bool,
    /// Interrupt On Completion (IOC).
    pub interrupt_on_completion: bool,
    /// Immediate Data (IDT).
    pub immediate_data: bool,
    /// RsvdZ, Dword 3 bits 8:7.
    #[bits(2)]
    __: u8,
    /// Block Event Interrupt (BEI).
    pub block_event_interrupt: bool,
    /// TRB Type: Normal.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// RsvdZ, Dword 3 bits 31:16.
    #[bits(16)]
    __: u16,
}

/// Setup Stage TRB: xHCI §6.4.1.2.1, Figure 6-9, Tables 6-23 to 6-26.
///
/// Its parameter is the setup packet, laid out as on the wire (Figure 4-14).
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct SetupStageTrb {
    /// `bmRequestType`.
    #[bits(8)]
    pub bm_request_type: RequestType,
    /// `bRequest`.
    pub b_request: u8,
    /// `wValue`.
    pub w_value: u16,
    /// `wIndex`.
    pub w_index: u16,
    /// `wLength`.
    pub w_length: u16,
    /// TRB Transfer Length: always 8.
    #[bits(17)]
    pub trb_transfer_length: TransferLength,
    /// RsvdZ, Dword 2 bits 21:17.
    #[bits(5)]
    __: u8,
    /// Interrupter Target.
    #[bits(10)]
    pub interrupter_target: InterrupterTarget,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bits 4:1.
    #[bits(4)]
    __: u8,
    /// Interrupt On Completion (IOC).
    pub interrupt_on_completion: bool,
    /// Immediate Data (IDT): always 1.
    pub immediate_data: bool,
    /// RsvdZ, Dword 3 bits 9:7.
    #[bits(3)]
    __: u8,
    /// TRB Type: Setup Stage.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// Transfer Type (TRT).
    #[bits(2)]
    pub transfer_type: TransferType,
    /// RsvdZ, Dword 3 bits 31:18.
    #[bits(14)]
    __: u16,
}

impl SetupStageTrb {
    /// The setup packet this TRB sends.
    #[must_use]
    pub fn setup_packet(self) -> SetupPacket {
        SetupPacket::from_trb_parameter(self.into_trb().parameter())
    }
}

/// Data Stage TRB: xHCI §6.4.1.2.2, Figure 6-10, Tables 6-27 to 6-29.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct DataStageTrb {
    /// Data Buffer Pointer: the buffer's address, or with IDT its first eight
    /// bytes.
    pub data_buffer_pointer: u64,
    /// TRB Transfer Length.
    #[bits(17)]
    pub trb_transfer_length: TransferLength,
    /// TD Size.
    #[bits(5)]
    pub td_size: TdSize,
    /// Interrupter Target.
    #[bits(10)]
    pub interrupter_target: InterrupterTarget,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// Evaluate Next TRB (ENT).
    pub evaluate_next_trb: bool,
    /// Interrupt-on Short Packet (ISP).
    pub interrupt_on_short_packet: bool,
    /// No Snoop (NS).
    pub no_snoop: bool,
    /// Chain bit (CH).
    pub chain_bit: bool,
    /// Interrupt On Completion (IOC).
    pub interrupt_on_completion: bool,
    /// Immediate Data (IDT).
    pub immediate_data: bool,
    /// RsvdZ, Dword 3 bits 9:7.
    #[bits(3)]
    __: u8,
    /// TRB Type: Data Stage.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// Direction (DIR) of the data stage.
    #[bits(1)]
    pub direction: Direction,
    /// RsvdZ, Dword 3 bits 31:17.
    #[bits(15)]
    __: u16,
}

/// Status Stage TRB: xHCI §6.4.1.2.3, Figure 6-11, Tables 6-30 and 6-31.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct StatusStageTrb {
    /// RsvdZ, Dwords 0-1.
    __: u64,
    /// RsvdZ, Dword 2 bits 21:0.
    #[bits(22)]
    __: u32,
    /// Interrupter Target.
    #[bits(10)]
    pub interrupter_target: InterrupterTarget,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// Evaluate Next TRB (ENT).
    pub evaluate_next_trb: bool,
    /// RsvdZ, Dword 3 bits 3:2.
    #[bits(2)]
    __: u8,
    /// Chain bit (CH).
    pub chain_bit: bool,
    /// Interrupt On Completion (IOC).
    pub interrupt_on_completion: bool,
    /// RsvdZ, Dword 3 bits 9:6.
    #[bits(4)]
    __: u8,
    /// TRB Type: Status Stage.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// Direction (DIR) of the status stage.
    #[bits(1)]
    pub direction: Direction,
    /// RsvdZ, Dword 3 bits 31:17.
    #[bits(15)]
    __: u16,
}

/// Isoch TRB: xHCI §6.4.1.3, Figure 6-12, Tables 6-32 to 6-34.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct IsochTrb {
    /// Data Buffer Pointer: the buffer's address, or with IDT its first eight
    /// bytes.
    pub data_buffer_pointer: u64,
    /// TRB Transfer Length.
    #[bits(17)]
    pub trb_transfer_length: TransferLength,
    /// TD Size/TBC: the TD Size, or with ETE = 1 the Transfer Burst Count.
    #[bits(5)]
    pub td_size_tbc: TdSize,
    /// Interrupter Target.
    #[bits(10)]
    pub interrupter_target: InterrupterTarget,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// Evaluate Next TRB (ENT).
    pub evaluate_next_trb: bool,
    /// Interrupt-on Short Packet (ISP).
    pub interrupt_on_short_packet: bool,
    /// No Snoop (NS).
    pub no_snoop: bool,
    /// Chain bit (CH).
    pub chain_bit: bool,
    /// Interrupt On Completion (IOC).
    pub interrupt_on_completion: bool,
    /// Immediate Data (IDT).
    pub immediate_data: bool,
    /// Transfer Burst Count (TBC/TRBSts).
    #[bits(2)]
    pub transfer_burst_count: u8,
    /// Block Event Interrupt (BEI).
    pub block_event_interrupt: bool,
    /// TRB Type: Isoch.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// Transfer Last Burst Packet Count (TLBPC).
    #[bits(4)]
    pub transfer_last_burst_packet_count: u8,
    /// Frame ID.
    #[bits(11)]
    pub frame_id: u16,
    /// Start Isoch ASAP (SIA).
    pub start_isoch_asap: bool,
}

/// No Op TRB, on a transfer ring: xHCI §6.4.1.4, Figure 6-13, Tables 6-35
/// and 6-36.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct NoOpTrb {
    /// RsvdZ, Dwords 0-1.
    __: u64,
    /// RsvdZ, Dword 2 bits 21:0.
    #[bits(22)]
    __: u32,
    /// Interrupter Target.
    #[bits(10)]
    pub interrupter_target: InterrupterTarget,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// Evaluate Next TRB (ENT).
    pub evaluate_next_trb: bool,
    /// RsvdZ, Dword 3 bits 3:2.
    #[bits(2)]
    __: u8,
    /// Chain bit (CH).
    pub chain_bit: bool,
    /// Interrupt On Completion (IOC).
    pub interrupt_on_completion: bool,
    /// RsvdZ, Dword 3 bits 9:6.
    #[bits(4)]
    __: u8,
    /// TRB Type: No-Op.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// RsvdZ, Dword 3 bits 31:16.
    #[bits(16)]
    __: u16,
}

/// Link TRB: xHCI §6.4.4.1, Figure 6-38, Tables 6-84 to 6-86.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct LinkTrb {
    /// RsvdZ, Dword 0 bits 3:0.
    #[bits(4)]
    __: u8,
    /// Ring Segment Pointer: the segment the ring continues in.
    #[bits(60)]
    pub ring_segment_pointer: Ptr16,
    /// RsvdZ, Dword 2 bits 21:0.
    #[bits(22)]
    __: u32,
    /// Interrupter Target.
    #[bits(10)]
    pub interrupter_target: InterrupterTarget,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// Toggle Cycle (TC).
    pub toggle_cycle: bool,
    /// RsvdZ, Dword 3 bits 3:2.
    #[bits(2)]
    __: u8,
    /// Chain bit (CH).
    pub chain_bit: bool,
    /// Interrupt On Completion (IOC).
    pub interrupt_on_completion: bool,
    /// RsvdZ, Dword 3 bits 9:6.
    #[bits(4)]
    __: u8,
    /// TRB Type: Link.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// RsvdZ, Dword 3 bits 31:16.
    #[bits(16)]
    __: u16,
}

/// Event Data TRB: xHCI §6.4.4.2, Figure 6-39, Tables 6-87 to 6-89.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct EventDataTrb {
    /// Event Data: the value copied into the Transfer Event this TRB
    /// generates.
    pub event_data: u64,
    /// RsvdZ, Dword 2 bits 21:0.
    #[bits(22)]
    __: u32,
    /// Interrupter Target.
    #[bits(10)]
    pub interrupter_target: InterrupterTarget,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// Evaluate Next TRB (ENT).
    pub evaluate_next_trb: bool,
    /// RsvdZ, Dword 3 bits 3:2.
    #[bits(2)]
    __: u8,
    /// Chain bit (CH).
    pub chain_bit: bool,
    /// Interrupt On Completion (IOC).
    pub interrupt_on_completion: bool,
    /// RsvdZ, Dword 3 bits 8:6.
    #[bits(3)]
    __: u8,
    /// Block Event Interrupt (BEI).
    pub block_event_interrupt: bool,
    /// TRB Type: Event Data.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// RsvdZ, Dword 3 bits 31:16.
    #[bits(16)]
    __: u16,
}

/// Transfer Event TRB: xHCI §6.4.2.1, Figure 6-14, Tables 6-37 to 6-39.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct TransferEventTrb {
    /// TRB Pointer: the address of the TRB that generated the event, or with
    /// ED the Event Data of the Event Data TRB that did.
    pub trb_pointer: u64,
    /// TRB Transfer Length: the residual, or with ED the bytes transferred.
    #[bits(24)]
    pub trb_transfer_length: ResidualLength,
    /// Completion Code.
    #[bits(8)]
    pub completion_code: CompletionCodeRaw,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bit 1.
    #[bits(1)]
    __: u8,
    /// Event Data (ED).
    pub event_data: bool,
    /// RsvdZ, Dword 3 bits 9:3.
    #[bits(7)]
    __: u8,
    /// TRB Type: Transfer Event.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// Endpoint ID.
    #[bits(5)]
    pub endpoint_id: EndpointId,
    /// RsvdZ, Dword 3 bits 23:21.
    #[bits(3)]
    __: u8,
    /// Slot ID.
    pub slot_id: u8,
}

/// Command Completion Event TRB: xHCI §6.4.2.2, Figure 6-15, Tables 6-40 to
/// 6-42.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct CommandCompletionEventTrb {
    /// RsvdZ, Dword 0 bits 3:0.
    #[bits(4)]
    __: u8,
    /// Command TRB Pointer: the command this event completes.
    #[bits(60)]
    pub command_trb_pointer: Ptr16,
    /// Command Completion Parameter.
    #[bits(24)]
    pub command_completion_parameter: CompletionParameter,
    /// Completion Code.
    #[bits(8)]
    pub completion_code: CompletionCodeRaw,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bits 9:1.
    #[bits(9)]
    __: u16,
    /// TRB Type: Command Completion Event.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// VF ID.
    pub vf_id: u8,
    /// Slot ID.
    pub slot_id: u8,
}

/// Port Status Change Event TRB: xHCI §6.4.2.3, Figure 6-16, Tables 6-43 to
/// 6-45.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct PortStatusChangeEventTrb {
    /// RsvdZ, Dword 0 bits 23:0.
    #[bits(24)]
    __: u32,
    /// Port ID: the root hub port that generated the event.
    pub port_id: u8,
    /// RsvdZ, Dword 1.
    __: u32,
    /// RsvdZ, Dword 2 bits 23:0.
    #[bits(24)]
    __: u32,
    /// Completion Code.
    #[bits(8)]
    pub completion_code: CompletionCodeRaw,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bits 9:1.
    #[bits(9)]
    __: u16,
    /// TRB Type: Port Status Change Event.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// RsvdZ, Dword 3 bits 31:16.
    #[bits(16)]
    __: u16,
}

/// Bandwidth Request Event TRB: xHCI §6.4.2.4, Figure 6-17, Tables 6-46 and
/// 6-47.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct BandwidthRequestEventTrb {
    /// RsvdZ, Dwords 0-1.
    __: u64,
    /// RsvdZ, Dword 2 bits 23:0.
    #[bits(24)]
    __: u32,
    /// Completion Code.
    #[bits(8)]
    pub completion_code: CompletionCodeRaw,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bits 9:1.
    #[bits(9)]
    __: u16,
    /// TRB Type: Bandwidth Request Event.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// RsvdZ, Dword 3 bits 23:16.
    __: u8,
    /// Slot ID.
    pub slot_id: u8,
}

/// Doorbell Event TRB: xHCI §6.4.2.5, Figure 6-18, Tables 6-48 to 6-50.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct DoorbellEventTrb {
    /// DB Reason: the DB Target written to the doorbell.
    #[bits(5)]
    pub db_reason: u8,
    /// RsvdZ, Dword 0 bits 31:5.
    #[bits(27)]
    __: u32,
    /// RsvdZ, Dword 1.
    __: u32,
    /// RsvdZ, Dword 2 bits 23:0.
    #[bits(24)]
    __: u32,
    /// Completion Code.
    #[bits(8)]
    pub completion_code: CompletionCodeRaw,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bits 9:1.
    #[bits(9)]
    __: u16,
    /// TRB Type: Doorbell Event.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// VF ID.
    pub vf_id: u8,
    /// Slot ID.
    pub slot_id: u8,
}

/// Host Controller Event TRB: xHCI §6.4.2.6, Figure 6-19, Tables 6-51 and
/// 6-52.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct HostControllerEventTrb {
    /// RsvdZ, Dwords 0-1.
    __: u64,
    /// RsvdZ, Dword 2 bits 23:0.
    #[bits(24)]
    __: u32,
    /// Completion Code.
    #[bits(8)]
    pub completion_code: CompletionCodeRaw,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bits 9:1.
    #[bits(9)]
    __: u16,
    /// TRB Type: Host Controller Event.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// RsvdZ, Dword 3 bits 31:16.
    #[bits(16)]
    __: u16,
}

/// Device Notification Event TRB: xHCI §6.4.2.7, Figure 6-20, Tables 6-53 to
/// 6-55.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct DeviceNotificationEventTrb {
    /// RsvdZ, Dword 0 bits 3:0.
    #[bits(4)]
    __: u8,
    /// Notification Type of the Device Notification packet received.
    #[bits(4)]
    pub notification_type: u8,
    /// Device Notification Data: bytes 05h to 0Bh of that packet.
    #[bits(56)]
    pub device_notification_data: u64,
    /// RsvdZ, Dword 2 bits 23:0.
    #[bits(24)]
    __: u32,
    /// Completion Code.
    #[bits(8)]
    pub completion_code: CompletionCodeRaw,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bits 9:1.
    #[bits(9)]
    __: u16,
    /// TRB Type: Device Notification Event.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// RsvdZ, Dword 3 bits 23:16.
    __: u8,
    /// Slot ID.
    pub slot_id: u8,
}

/// MFINDEX Wrap Event TRB: xHCI §6.4.2.8, Figure 6-21, Tables 6-56 and 6-57.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct MfindexWrapEventTrb {
    /// RsvdZ, Dwords 0-1.
    __: u64,
    /// RsvdZ, Dword 2 bits 23:0.
    #[bits(24)]
    __: u32,
    /// Completion Code.
    #[bits(8)]
    pub completion_code: CompletionCodeRaw,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bits 9:1.
    #[bits(9)]
    __: u16,
    /// TRB Type: MFINDEX Wrap Event.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// RsvdZ, Dword 3 bits 31:16.
    #[bits(16)]
    __: u16,
}

/// No Op Command TRB: xHCI §6.4.3.1, Figure 6-22, Table 6-58.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct NoOpCommandTrb {
    /// RsvdZ, Dwords 0-1.
    __: u64,
    /// RsvdZ, Dword 2.
    __: u32,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bits 9:1.
    #[bits(9)]
    __: u16,
    /// TRB Type: No Op Command.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// RsvdZ, Dword 3 bits 31:16.
    #[bits(16)]
    __: u16,
}

/// Enable Slot Command TRB: xHCI §6.4.3.2, Figure 6-23, Table 6-59.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct EnableSlotCommandTrb {
    /// RsvdZ, Dwords 0-1.
    __: u64,
    /// RsvdZ, Dword 2.
    __: u32,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bits 9:1.
    #[bits(9)]
    __: u16,
    /// TRB Type: Enable Slot Command.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// Slot Type: the Protocol Slot Type of the port's Supported Protocol
    /// capability.
    #[bits(5)]
    pub slot_type: u8,
    /// RsvdZ, Dword 3 bits 31:21.
    #[bits(11)]
    __: u16,
}

/// Disable Slot Command TRB: xHCI §6.4.3.3, Figure 6-24, Table 6-60.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct DisableSlotCommandTrb {
    /// RsvdZ, Dwords 0-1.
    __: u64,
    /// RsvdZ, Dword 2.
    __: u32,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bits 9:1.
    #[bits(9)]
    __: u16,
    /// TRB Type: Disable Slot Command.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// RsvdZ, Dword 3 bits 23:16.
    __: u8,
    /// Slot ID.
    pub slot_id: u8,
}

/// Address Device Command TRB: xHCI §6.4.3.4, Figure 6-25, Tables 6-61 and
/// 6-62.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct AddressDeviceCommandTrb {
    /// RsvdZ, Dword 0 bits 3:0.
    #[bits(4)]
    __: u8,
    /// Input Context Pointer.
    #[bits(60)]
    pub input_context_pointer: Ptr16,
    /// RsvdZ, Dword 2.
    __: u32,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bits 8:1.
    __: u8,
    /// Block Set Address Request (BSR).
    pub block_set_address_request: bool,
    /// TRB Type: Address Device Command.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// RsvdZ, Dword 3 bits 23:16.
    __: u8,
    /// Slot ID.
    pub slot_id: u8,
}

/// Configure Endpoint Command TRB: xHCI §6.4.3.5, Figure 6-26, Tables 6-63
/// and 6-64.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct ConfigureEndpointCommandTrb {
    /// RsvdZ, Dword 0 bits 3:0.
    #[bits(4)]
    __: u8,
    /// Input Context Pointer.
    #[bits(60)]
    pub input_context_pointer: Ptr16,
    /// RsvdZ, Dword 2.
    __: u32,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bits 8:1.
    __: u8,
    /// Deconfigure (DC).
    pub deconfigure: bool,
    /// TRB Type: Configure Endpoint Command.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// RsvdZ, Dword 3 bits 23:16.
    __: u8,
    /// Slot ID.
    pub slot_id: u8,
}

/// Evaluate Context Command TRB: xHCI §6.4.3.6, Figure 6-27.
///
/// The Address Device Command's format (Table 6-62) without its BSR flag,
/// which this command does not use.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct EvaluateContextCommandTrb {
    /// RsvdZ, Dword 0 bits 3:0.
    #[bits(4)]
    __: u8,
    /// Input Context Pointer.
    #[bits(60)]
    pub input_context_pointer: Ptr16,
    /// RsvdZ, Dword 2.
    __: u32,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bits 8:1, and bit 9 (BSR), which this command does not
    /// use.
    #[bits(9)]
    __: u16,
    /// TRB Type: Evaluate Context Command.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// RsvdZ, Dword 3 bits 23:16.
    __: u8,
    /// Slot ID.
    pub slot_id: u8,
}

/// Reset Endpoint Command TRB: xHCI §6.4.3.7, Figure 6-28, Table 6-65.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct ResetEndpointCommandTrb {
    /// RsvdZ, Dwords 0-1.
    __: u64,
    /// RsvdZ, Dword 2.
    __: u32,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bits 8:1.
    __: u8,
    /// Transfer State Preserve (TSP).
    pub transfer_state_preserve: bool,
    /// TRB Type: Reset Endpoint Command.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// Endpoint ID: the DCI of the endpoint to reset.
    #[bits(5)]
    pub endpoint_id: EndpointId,
    /// RsvdZ, Dword 3 bits 23:21.
    #[bits(3)]
    __: u8,
    /// Slot ID.
    pub slot_id: u8,
}

/// Stop Endpoint Command TRB: xHCI §6.4.3.8, Figure 6-29, Table 6-66.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct StopEndpointCommandTrb {
    /// RsvdZ, Dwords 0-1.
    __: u64,
    /// RsvdZ, Dword 2.
    __: u32,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bits 9:1.
    #[bits(9)]
    __: u16,
    /// TRB Type: Stop Endpoint Command.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// Endpoint ID: the DCI of the endpoint to stop.
    #[bits(5)]
    pub endpoint_id: EndpointId,
    /// RsvdZ, Dword 3 bits 22:21.
    #[bits(2)]
    __: u8,
    /// Suspend (SP).
    pub suspend: bool,
    /// Slot ID.
    pub slot_id: u8,
}

/// Set TR Dequeue Pointer Command TRB: xHCI §6.4.3.9, Figure 6-30, Tables
/// 6-67 to 6-69.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct SetTrDequeuePointerCommandTrb {
    /// Dequeue Cycle State (DCS).
    pub dequeue_cycle_state: bool,
    /// Stream Context Type (SCT).
    #[bits(3)]
    pub stream_context_type: u8,
    /// New TR Dequeue Pointer.
    #[bits(60)]
    pub new_tr_dequeue_pointer: Ptr16,
    /// RsvdZ, Dword 2 bits 15:0.
    __: u16,
    /// Stream ID.
    pub stream_id: u16,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bits 9:1.
    #[bits(9)]
    __: u16,
    /// TRB Type: Set TR Dequeue Pointer Command.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// Endpoint ID: the DCI of the endpoint whose dequeue pointer is set.
    #[bits(5)]
    pub endpoint_id: EndpointId,
    /// RsvdZ, Dword 3 bits 23:21.
    #[bits(3)]
    __: u8,
    /// Slot ID.
    pub slot_id: u8,
}

/// Reset Device Command TRB: xHCI §6.4.3.10, Figure 6-31, Table 6-70.
#[bitfield(u128, repr = U128, from = U128::new, into = U128::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct ResetDeviceCommandTrb {
    /// RsvdZ, Dwords 0-1.
    __: u64,
    /// RsvdZ, Dword 2.
    __: u32,
    /// Cycle bit (C).
    pub cycle_bit: bool,
    /// RsvdZ, Dword 3 bits 9:1.
    #[bits(9)]
    __: u16,
    /// TRB Type: Reset Device Command.
    #[bits(6)]
    pub trb_type: TrbTypeCode,
    /// RsvdZ, Dword 3 bits 23:16.
    __: u8,
    /// Slot ID.
    pub slot_id: u8,
}

#[cfg(test)]
mod tests {
    //! The golden tables are the specification's field tables, transcribed as
    //! `(Dword offset, high bit, low bit)` rows independently of the structs,
    //! and compared with the offsets and widths the structs generate.

    use proptest::prelude::*;
    use usb::{Direction, Recipient, RequestKind};

    use super::{
        AddressDeviceCommandTrb, BandwidthRequestEventTrb, CommandCompletionEventTrb,
        ConfigureEndpointCommandTrb, DataStageTrb, DeviceNotificationEventTrb,
        DisableSlotCommandTrb, DoorbellEventTrb, EnableSlotCommandTrb, EvaluateContextCommandTrb,
        EventDataTrb, HostControllerEventTrb, IsochTrb, LinkTrb, MfindexWrapEventTrb,
        NoOpCommandTrb, NoOpTrb, NormalTrb, PortStatusChangeEventTrb, ResetDeviceCommandTrb,
        ResetEndpointCommandTrb, SetTrDequeuePointerCommandTrb, SetupStageTrb, StatusStageTrb,
        StopEndpointCommandTrb, TransferEventTrb, Trb, TrbView,
    };
    use crate::{
        Iova,
        layout::{
            CompletionCode, CompletionCodeRaw, EndpointId, InterrupterTarget, Ptr16,
            ResidualLength, TransferLength, TransferType, TrbType,
        },
    };

    /// A field the specification places at bits `high:low` of the Dword at
    /// byte `offset`, as `(first bit, width)` of the 128-bit TRB.
    const fn at(offset: usize, high: usize, low: usize) -> (usize, usize) {
        (offset * 8 + low, high - low + 1)
    }

    #[test]
    fn the_template_is_figure_4_13() {
        let fields = [
            (Trb::PARAMETER_OFFSET, Trb::PARAMETER_BITS),
            (Trb::STATUS_OFFSET, Trb::STATUS_BITS),
            (Trb::CYCLE_BIT_OFFSET, Trb::CYCLE_BIT_BITS),
            (Trb::TRB_TYPE_OFFSET, Trb::TRB_TYPE_BITS),
        ];
        let spec = [
            at(0x00, 63, 0),
            at(0x08, 31, 0),
            at(0x0C, 0, 0),
            at(0x0C, 15, 10),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn a_normal_trb_is_tables_6_20_to_6_22() {
        type T = NormalTrb;
        let fields = [
            (T::DATA_BUFFER_POINTER_OFFSET, T::DATA_BUFFER_POINTER_BITS),
            (T::TRB_TRANSFER_LENGTH_OFFSET, T::TRB_TRANSFER_LENGTH_BITS),
            (T::TD_SIZE_OFFSET, T::TD_SIZE_BITS),
            (T::INTERRUPTER_TARGET_OFFSET, T::INTERRUPTER_TARGET_BITS),
            (T::CYCLE_BIT_OFFSET, T::CYCLE_BIT_BITS),
            (T::EVALUATE_NEXT_TRB_OFFSET, T::EVALUATE_NEXT_TRB_BITS),
            (
                T::INTERRUPT_ON_SHORT_PACKET_OFFSET,
                T::INTERRUPT_ON_SHORT_PACKET_BITS,
            ),
            (T::NO_SNOOP_OFFSET, T::NO_SNOOP_BITS),
            (T::CHAIN_BIT_OFFSET, T::CHAIN_BIT_BITS),
            (
                T::INTERRUPT_ON_COMPLETION_OFFSET,
                T::INTERRUPT_ON_COMPLETION_BITS,
            ),
            (T::IMMEDIATE_DATA_OFFSET, T::IMMEDIATE_DATA_BITS),
            (
                T::BLOCK_EVENT_INTERRUPT_OFFSET,
                T::BLOCK_EVENT_INTERRUPT_BITS,
            ),
            (T::TRB_TYPE_OFFSET, T::TRB_TYPE_BITS),
        ];
        let spec = [
            at(0x00, 63, 0),
            at(0x08, 16, 0),
            at(0x08, 21, 17),
            at(0x08, 31, 22),
            at(0x0C, 0, 0),
            at(0x0C, 1, 1),
            at(0x0C, 2, 2),
            at(0x0C, 3, 3),
            at(0x0C, 4, 4),
            at(0x0C, 5, 5),
            at(0x0C, 6, 6),
            at(0x0C, 9, 9),
            at(0x0C, 15, 10),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn a_setup_stage_trb_is_tables_6_23_to_6_26() {
        type T = SetupStageTrb;
        let fields = [
            (T::BM_REQUEST_TYPE_OFFSET, T::BM_REQUEST_TYPE_BITS),
            (T::B_REQUEST_OFFSET, T::B_REQUEST_BITS),
            (T::W_VALUE_OFFSET, T::W_VALUE_BITS),
            (T::W_INDEX_OFFSET, T::W_INDEX_BITS),
            (T::W_LENGTH_OFFSET, T::W_LENGTH_BITS),
            (T::TRB_TRANSFER_LENGTH_OFFSET, T::TRB_TRANSFER_LENGTH_BITS),
            (T::INTERRUPTER_TARGET_OFFSET, T::INTERRUPTER_TARGET_BITS),
            (T::CYCLE_BIT_OFFSET, T::CYCLE_BIT_BITS),
            (
                T::INTERRUPT_ON_COMPLETION_OFFSET,
                T::INTERRUPT_ON_COMPLETION_BITS,
            ),
            (T::IMMEDIATE_DATA_OFFSET, T::IMMEDIATE_DATA_BITS),
            (T::TRB_TYPE_OFFSET, T::TRB_TYPE_BITS),
            (T::TRANSFER_TYPE_OFFSET, T::TRANSFER_TYPE_BITS),
        ];
        let spec = [
            at(0x00, 7, 0),
            at(0x00, 15, 8),
            at(0x00, 31, 16),
            at(0x04, 15, 0),
            at(0x04, 31, 16),
            at(0x08, 16, 0),
            at(0x08, 31, 22),
            at(0x0C, 0, 0),
            at(0x0C, 5, 5),
            at(0x0C, 6, 6),
            at(0x0C, 15, 10),
            at(0x0C, 17, 16),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn a_data_stage_trb_is_tables_6_27_to_6_29() {
        type T = DataStageTrb;
        let fields = [
            (T::DATA_BUFFER_POINTER_OFFSET, T::DATA_BUFFER_POINTER_BITS),
            (T::TRB_TRANSFER_LENGTH_OFFSET, T::TRB_TRANSFER_LENGTH_BITS),
            (T::TD_SIZE_OFFSET, T::TD_SIZE_BITS),
            (T::INTERRUPTER_TARGET_OFFSET, T::INTERRUPTER_TARGET_BITS),
            (T::CYCLE_BIT_OFFSET, T::CYCLE_BIT_BITS),
            (T::EVALUATE_NEXT_TRB_OFFSET, T::EVALUATE_NEXT_TRB_BITS),
            (
                T::INTERRUPT_ON_SHORT_PACKET_OFFSET,
                T::INTERRUPT_ON_SHORT_PACKET_BITS,
            ),
            (T::NO_SNOOP_OFFSET, T::NO_SNOOP_BITS),
            (T::CHAIN_BIT_OFFSET, T::CHAIN_BIT_BITS),
            (
                T::INTERRUPT_ON_COMPLETION_OFFSET,
                T::INTERRUPT_ON_COMPLETION_BITS,
            ),
            (T::IMMEDIATE_DATA_OFFSET, T::IMMEDIATE_DATA_BITS),
            (T::TRB_TYPE_OFFSET, T::TRB_TYPE_BITS),
            (T::DIRECTION_OFFSET, T::DIRECTION_BITS),
        ];
        let spec = [
            at(0x00, 63, 0),
            at(0x08, 16, 0),
            at(0x08, 21, 17),
            at(0x08, 31, 22),
            at(0x0C, 0, 0),
            at(0x0C, 1, 1),
            at(0x0C, 2, 2),
            at(0x0C, 3, 3),
            at(0x0C, 4, 4),
            at(0x0C, 5, 5),
            at(0x0C, 6, 6),
            at(0x0C, 15, 10),
            at(0x0C, 16, 16),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn a_status_stage_trb_is_tables_6_30_and_6_31() {
        type T = StatusStageTrb;
        let fields = [
            (T::INTERRUPTER_TARGET_OFFSET, T::INTERRUPTER_TARGET_BITS),
            (T::CYCLE_BIT_OFFSET, T::CYCLE_BIT_BITS),
            (T::EVALUATE_NEXT_TRB_OFFSET, T::EVALUATE_NEXT_TRB_BITS),
            (T::CHAIN_BIT_OFFSET, T::CHAIN_BIT_BITS),
            (
                T::INTERRUPT_ON_COMPLETION_OFFSET,
                T::INTERRUPT_ON_COMPLETION_BITS,
            ),
            (T::TRB_TYPE_OFFSET, T::TRB_TYPE_BITS),
            (T::DIRECTION_OFFSET, T::DIRECTION_BITS),
        ];
        let spec = [
            at(0x08, 31, 22),
            at(0x0C, 0, 0),
            at(0x0C, 1, 1),
            at(0x0C, 4, 4),
            at(0x0C, 5, 5),
            at(0x0C, 15, 10),
            at(0x0C, 16, 16),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn an_isoch_trb_is_tables_6_32_to_6_34() {
        type T = IsochTrb;
        let fields = [
            (T::DATA_BUFFER_POINTER_OFFSET, T::DATA_BUFFER_POINTER_BITS),
            (T::TRB_TRANSFER_LENGTH_OFFSET, T::TRB_TRANSFER_LENGTH_BITS),
            (T::TD_SIZE_TBC_OFFSET, T::TD_SIZE_TBC_BITS),
            (T::INTERRUPTER_TARGET_OFFSET, T::INTERRUPTER_TARGET_BITS),
            (T::CYCLE_BIT_OFFSET, T::CYCLE_BIT_BITS),
            (T::EVALUATE_NEXT_TRB_OFFSET, T::EVALUATE_NEXT_TRB_BITS),
            (
                T::INTERRUPT_ON_SHORT_PACKET_OFFSET,
                T::INTERRUPT_ON_SHORT_PACKET_BITS,
            ),
            (T::NO_SNOOP_OFFSET, T::NO_SNOOP_BITS),
            (T::CHAIN_BIT_OFFSET, T::CHAIN_BIT_BITS),
            (
                T::INTERRUPT_ON_COMPLETION_OFFSET,
                T::INTERRUPT_ON_COMPLETION_BITS,
            ),
            (T::IMMEDIATE_DATA_OFFSET, T::IMMEDIATE_DATA_BITS),
            (T::TRANSFER_BURST_COUNT_OFFSET, T::TRANSFER_BURST_COUNT_BITS),
            (
                T::BLOCK_EVENT_INTERRUPT_OFFSET,
                T::BLOCK_EVENT_INTERRUPT_BITS,
            ),
            (T::TRB_TYPE_OFFSET, T::TRB_TYPE_BITS),
            (
                T::TRANSFER_LAST_BURST_PACKET_COUNT_OFFSET,
                T::TRANSFER_LAST_BURST_PACKET_COUNT_BITS,
            ),
            (T::FRAME_ID_OFFSET, T::FRAME_ID_BITS),
            (T::START_ISOCH_ASAP_OFFSET, T::START_ISOCH_ASAP_BITS),
        ];
        let spec = [
            at(0x00, 63, 0),
            at(0x08, 16, 0),
            at(0x08, 21, 17),
            at(0x08, 31, 22),
            at(0x0C, 0, 0),
            at(0x0C, 1, 1),
            at(0x0C, 2, 2),
            at(0x0C, 3, 3),
            at(0x0C, 4, 4),
            at(0x0C, 5, 5),
            at(0x0C, 6, 6),
            at(0x0C, 8, 7),
            at(0x0C, 9, 9),
            at(0x0C, 15, 10),
            at(0x0C, 19, 16),
            at(0x0C, 30, 20),
            at(0x0C, 31, 31),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn a_no_op_trb_is_tables_6_35_and_6_36() {
        type T = NoOpTrb;
        let fields = [
            (T::INTERRUPTER_TARGET_OFFSET, T::INTERRUPTER_TARGET_BITS),
            (T::CYCLE_BIT_OFFSET, T::CYCLE_BIT_BITS),
            (T::EVALUATE_NEXT_TRB_OFFSET, T::EVALUATE_NEXT_TRB_BITS),
            (T::CHAIN_BIT_OFFSET, T::CHAIN_BIT_BITS),
            (
                T::INTERRUPT_ON_COMPLETION_OFFSET,
                T::INTERRUPT_ON_COMPLETION_BITS,
            ),
            (T::TRB_TYPE_OFFSET, T::TRB_TYPE_BITS),
        ];
        let spec = [
            at(0x08, 31, 22),
            at(0x0C, 0, 0),
            at(0x0C, 1, 1),
            at(0x0C, 4, 4),
            at(0x0C, 5, 5),
            at(0x0C, 15, 10),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn a_link_trb_is_tables_6_84_to_6_86() {
        type T = LinkTrb;
        let fields = [
            (T::RING_SEGMENT_POINTER_OFFSET, T::RING_SEGMENT_POINTER_BITS),
            (T::INTERRUPTER_TARGET_OFFSET, T::INTERRUPTER_TARGET_BITS),
            (T::CYCLE_BIT_OFFSET, T::CYCLE_BIT_BITS),
            (T::TOGGLE_CYCLE_OFFSET, T::TOGGLE_CYCLE_BITS),
            (T::CHAIN_BIT_OFFSET, T::CHAIN_BIT_BITS),
            (
                T::INTERRUPT_ON_COMPLETION_OFFSET,
                T::INTERRUPT_ON_COMPLETION_BITS,
            ),
            (T::TRB_TYPE_OFFSET, T::TRB_TYPE_BITS),
        ];
        let spec = [
            at(0x00, 63, 4),
            at(0x08, 31, 22),
            at(0x0C, 0, 0),
            at(0x0C, 1, 1),
            at(0x0C, 4, 4),
            at(0x0C, 5, 5),
            at(0x0C, 15, 10),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn an_event_data_trb_is_tables_6_87_to_6_89() {
        type T = EventDataTrb;
        let fields = [
            (T::EVENT_DATA_OFFSET, T::EVENT_DATA_BITS),
            (T::INTERRUPTER_TARGET_OFFSET, T::INTERRUPTER_TARGET_BITS),
            (T::CYCLE_BIT_OFFSET, T::CYCLE_BIT_BITS),
            (T::EVALUATE_NEXT_TRB_OFFSET, T::EVALUATE_NEXT_TRB_BITS),
            (T::CHAIN_BIT_OFFSET, T::CHAIN_BIT_BITS),
            (
                T::INTERRUPT_ON_COMPLETION_OFFSET,
                T::INTERRUPT_ON_COMPLETION_BITS,
            ),
            (
                T::BLOCK_EVENT_INTERRUPT_OFFSET,
                T::BLOCK_EVENT_INTERRUPT_BITS,
            ),
            (T::TRB_TYPE_OFFSET, T::TRB_TYPE_BITS),
        ];
        let spec = [
            at(0x00, 63, 0),
            at(0x08, 31, 22),
            at(0x0C, 0, 0),
            at(0x0C, 1, 1),
            at(0x0C, 4, 4),
            at(0x0C, 5, 5),
            at(0x0C, 9, 9),
            at(0x0C, 15, 10),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn a_transfer_event_trb_is_tables_6_37_to_6_39() {
        type T = TransferEventTrb;
        let fields = [
            (T::TRB_POINTER_OFFSET, T::TRB_POINTER_BITS),
            (T::TRB_TRANSFER_LENGTH_OFFSET, T::TRB_TRANSFER_LENGTH_BITS),
            (T::COMPLETION_CODE_OFFSET, T::COMPLETION_CODE_BITS),
            (T::CYCLE_BIT_OFFSET, T::CYCLE_BIT_BITS),
            (T::EVENT_DATA_OFFSET, T::EVENT_DATA_BITS),
            (T::TRB_TYPE_OFFSET, T::TRB_TYPE_BITS),
            (T::ENDPOINT_ID_OFFSET, T::ENDPOINT_ID_BITS),
            (T::SLOT_ID_OFFSET, T::SLOT_ID_BITS),
        ];
        let spec = [
            at(0x00, 63, 0),
            at(0x08, 23, 0),
            at(0x08, 31, 24),
            at(0x0C, 0, 0),
            at(0x0C, 2, 2),
            at(0x0C, 15, 10),
            at(0x0C, 20, 16),
            at(0x0C, 31, 24),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn a_command_completion_event_trb_is_tables_6_40_to_6_42() {
        type T = CommandCompletionEventTrb;
        let fields = [
            (T::COMMAND_TRB_POINTER_OFFSET, T::COMMAND_TRB_POINTER_BITS),
            (
                T::COMMAND_COMPLETION_PARAMETER_OFFSET,
                T::COMMAND_COMPLETION_PARAMETER_BITS,
            ),
            (T::COMPLETION_CODE_OFFSET, T::COMPLETION_CODE_BITS),
            (T::CYCLE_BIT_OFFSET, T::CYCLE_BIT_BITS),
            (T::TRB_TYPE_OFFSET, T::TRB_TYPE_BITS),
            (T::VF_ID_OFFSET, T::VF_ID_BITS),
            (T::SLOT_ID_OFFSET, T::SLOT_ID_BITS),
        ];
        let spec = [
            at(0x00, 63, 4),
            at(0x08, 23, 0),
            at(0x08, 31, 24),
            at(0x0C, 0, 0),
            at(0x0C, 15, 10),
            at(0x0C, 23, 16),
            at(0x0C, 31, 24),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn a_port_status_change_event_trb_is_tables_6_43_to_6_45() {
        type T = PortStatusChangeEventTrb;
        let fields = [
            (T::PORT_ID_OFFSET, T::PORT_ID_BITS),
            (T::COMPLETION_CODE_OFFSET, T::COMPLETION_CODE_BITS),
            (T::CYCLE_BIT_OFFSET, T::CYCLE_BIT_BITS),
            (T::TRB_TYPE_OFFSET, T::TRB_TYPE_BITS),
        ];
        let spec = [
            at(0x00, 31, 24),
            at(0x08, 31, 24),
            at(0x0C, 0, 0),
            at(0x0C, 15, 10),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn a_bandwidth_request_event_trb_is_tables_6_46_and_6_47() {
        type T = BandwidthRequestEventTrb;
        let fields = [
            (T::COMPLETION_CODE_OFFSET, T::COMPLETION_CODE_BITS),
            (T::CYCLE_BIT_OFFSET, T::CYCLE_BIT_BITS),
            (T::TRB_TYPE_OFFSET, T::TRB_TYPE_BITS),
            (T::SLOT_ID_OFFSET, T::SLOT_ID_BITS),
        ];
        let spec = [
            at(0x08, 31, 24),
            at(0x0C, 0, 0),
            at(0x0C, 15, 10),
            at(0x0C, 31, 24),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn a_doorbell_event_trb_is_tables_6_48_to_6_50() {
        type T = DoorbellEventTrb;
        let fields = [
            (T::DB_REASON_OFFSET, T::DB_REASON_BITS),
            (T::COMPLETION_CODE_OFFSET, T::COMPLETION_CODE_BITS),
            (T::CYCLE_BIT_OFFSET, T::CYCLE_BIT_BITS),
            (T::TRB_TYPE_OFFSET, T::TRB_TYPE_BITS),
            (T::VF_ID_OFFSET, T::VF_ID_BITS),
            (T::SLOT_ID_OFFSET, T::SLOT_ID_BITS),
        ];
        let spec = [
            at(0x00, 4, 0),
            at(0x08, 31, 24),
            at(0x0C, 0, 0),
            at(0x0C, 15, 10),
            at(0x0C, 23, 16),
            at(0x0C, 31, 24),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn host_controller_and_mfindex_wrap_events_are_tables_6_51_to_6_57() {
        let host_controller = [
            (
                HostControllerEventTrb::COMPLETION_CODE_OFFSET,
                HostControllerEventTrb::COMPLETION_CODE_BITS,
            ),
            (
                HostControllerEventTrb::CYCLE_BIT_OFFSET,
                HostControllerEventTrb::CYCLE_BIT_BITS,
            ),
            (
                HostControllerEventTrb::TRB_TYPE_OFFSET,
                HostControllerEventTrb::TRB_TYPE_BITS,
            ),
        ];
        let wrap = [
            (
                MfindexWrapEventTrb::COMPLETION_CODE_OFFSET,
                MfindexWrapEventTrb::COMPLETION_CODE_BITS,
            ),
            (
                MfindexWrapEventTrb::CYCLE_BIT_OFFSET,
                MfindexWrapEventTrb::CYCLE_BIT_BITS,
            ),
            (
                MfindexWrapEventTrb::TRB_TYPE_OFFSET,
                MfindexWrapEventTrb::TRB_TYPE_BITS,
            ),
        ];
        let spec = [at(0x08, 31, 24), at(0x0C, 0, 0), at(0x0C, 15, 10)];
        assert_eq!(host_controller, spec);
        assert_eq!(wrap, spec);
    }

    #[test]
    fn a_device_notification_event_trb_is_tables_6_53_to_6_55() {
        type T = DeviceNotificationEventTrb;
        let fields = [
            (T::NOTIFICATION_TYPE_OFFSET, T::NOTIFICATION_TYPE_BITS),
            (
                T::DEVICE_NOTIFICATION_DATA_OFFSET,
                T::DEVICE_NOTIFICATION_DATA_BITS,
            ),
            (T::COMPLETION_CODE_OFFSET, T::COMPLETION_CODE_BITS),
            (T::CYCLE_BIT_OFFSET, T::CYCLE_BIT_BITS),
            (T::TRB_TYPE_OFFSET, T::TRB_TYPE_BITS),
            (T::SLOT_ID_OFFSET, T::SLOT_ID_BITS),
        ];
        let spec = [
            at(0x00, 7, 4),
            at(0x00, 63, 8),
            at(0x08, 31, 24),
            at(0x0C, 0, 0),
            at(0x0C, 15, 10),
            at(0x0C, 31, 24),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn slotless_commands_are_tables_6_58_and_6_59() {
        let no_op = [
            (
                NoOpCommandTrb::CYCLE_BIT_OFFSET,
                NoOpCommandTrb::CYCLE_BIT_BITS,
            ),
            (
                NoOpCommandTrb::TRB_TYPE_OFFSET,
                NoOpCommandTrb::TRB_TYPE_BITS,
            ),
        ];
        assert_eq!(no_op, [at(0x0C, 0, 0), at(0x0C, 15, 10)]);
        let enable = [
            (
                EnableSlotCommandTrb::CYCLE_BIT_OFFSET,
                EnableSlotCommandTrb::CYCLE_BIT_BITS,
            ),
            (
                EnableSlotCommandTrb::TRB_TYPE_OFFSET,
                EnableSlotCommandTrb::TRB_TYPE_BITS,
            ),
            (
                EnableSlotCommandTrb::SLOT_TYPE_OFFSET,
                EnableSlotCommandTrb::SLOT_TYPE_BITS,
            ),
        ];
        assert_eq!(enable, [at(0x0C, 0, 0), at(0x0C, 15, 10), at(0x0C, 20, 16)]);
    }

    #[test]
    fn slot_commands_are_tables_6_60_and_6_70() {
        let disable = [
            (
                DisableSlotCommandTrb::CYCLE_BIT_OFFSET,
                DisableSlotCommandTrb::CYCLE_BIT_BITS,
            ),
            (
                DisableSlotCommandTrb::TRB_TYPE_OFFSET,
                DisableSlotCommandTrb::TRB_TYPE_BITS,
            ),
            (
                DisableSlotCommandTrb::SLOT_ID_OFFSET,
                DisableSlotCommandTrb::SLOT_ID_BITS,
            ),
        ];
        let reset = [
            (
                ResetDeviceCommandTrb::CYCLE_BIT_OFFSET,
                ResetDeviceCommandTrb::CYCLE_BIT_BITS,
            ),
            (
                ResetDeviceCommandTrb::TRB_TYPE_OFFSET,
                ResetDeviceCommandTrb::TRB_TYPE_BITS,
            ),
            (
                ResetDeviceCommandTrb::SLOT_ID_OFFSET,
                ResetDeviceCommandTrb::SLOT_ID_BITS,
            ),
        ];
        let spec = [at(0x0C, 0, 0), at(0x0C, 15, 10), at(0x0C, 31, 24)];
        assert_eq!(disable, spec);
        assert_eq!(reset, spec);
    }

    #[test]
    fn context_commands_are_tables_6_61_to_6_64_and_figure_6_27() {
        type A = AddressDeviceCommandTrb;
        type C = ConfigureEndpointCommandTrb;
        type E = EvaluateContextCommandTrb;
        let address = [
            (
                A::INPUT_CONTEXT_POINTER_OFFSET,
                A::INPUT_CONTEXT_POINTER_BITS,
            ),
            (A::CYCLE_BIT_OFFSET, A::CYCLE_BIT_BITS),
            (
                A::BLOCK_SET_ADDRESS_REQUEST_OFFSET,
                A::BLOCK_SET_ADDRESS_REQUEST_BITS,
            ),
            (A::TRB_TYPE_OFFSET, A::TRB_TYPE_BITS),
            (A::SLOT_ID_OFFSET, A::SLOT_ID_BITS),
        ];
        let configure = [
            (
                C::INPUT_CONTEXT_POINTER_OFFSET,
                C::INPUT_CONTEXT_POINTER_BITS,
            ),
            (C::CYCLE_BIT_OFFSET, C::CYCLE_BIT_BITS),
            (C::DECONFIGURE_OFFSET, C::DECONFIGURE_BITS),
            (C::TRB_TYPE_OFFSET, C::TRB_TYPE_BITS),
            (C::SLOT_ID_OFFSET, C::SLOT_ID_BITS),
        ];
        let evaluate = [
            (
                E::INPUT_CONTEXT_POINTER_OFFSET,
                E::INPUT_CONTEXT_POINTER_BITS,
            ),
            (E::CYCLE_BIT_OFFSET, E::CYCLE_BIT_BITS),
            (E::TRB_TYPE_OFFSET, E::TRB_TYPE_BITS),
            (E::SLOT_ID_OFFSET, E::SLOT_ID_BITS),
        ];
        let flagged = [
            at(0x00, 63, 4),
            at(0x0C, 0, 0),
            at(0x0C, 9, 9),
            at(0x0C, 15, 10),
            at(0x0C, 31, 24),
        ];
        assert_eq!(address, flagged);
        assert_eq!(configure, flagged);
        assert_eq!(
            evaluate,
            [
                at(0x00, 63, 4),
                at(0x0C, 0, 0),
                at(0x0C, 15, 10),
                at(0x0C, 31, 24),
            ]
        );
    }

    #[test]
    fn endpoint_commands_are_tables_6_65_to_6_69() {
        type R = ResetEndpointCommandTrb;
        type S = StopEndpointCommandTrb;
        type D = SetTrDequeuePointerCommandTrb;
        let reset = [
            (R::CYCLE_BIT_OFFSET, R::CYCLE_BIT_BITS),
            (
                R::TRANSFER_STATE_PRESERVE_OFFSET,
                R::TRANSFER_STATE_PRESERVE_BITS,
            ),
            (R::TRB_TYPE_OFFSET, R::TRB_TYPE_BITS),
            (R::ENDPOINT_ID_OFFSET, R::ENDPOINT_ID_BITS),
            (R::SLOT_ID_OFFSET, R::SLOT_ID_BITS),
        ];
        assert_eq!(
            reset,
            [
                at(0x0C, 0, 0),
                at(0x0C, 9, 9),
                at(0x0C, 15, 10),
                at(0x0C, 20, 16),
                at(0x0C, 31, 24),
            ]
        );
        let stop = [
            (S::CYCLE_BIT_OFFSET, S::CYCLE_BIT_BITS),
            (S::TRB_TYPE_OFFSET, S::TRB_TYPE_BITS),
            (S::ENDPOINT_ID_OFFSET, S::ENDPOINT_ID_BITS),
            (S::SUSPEND_OFFSET, S::SUSPEND_BITS),
            (S::SLOT_ID_OFFSET, S::SLOT_ID_BITS),
        ];
        assert_eq!(
            stop,
            [
                at(0x0C, 0, 0),
                at(0x0C, 15, 10),
                at(0x0C, 20, 16),
                at(0x0C, 23, 23),
                at(0x0C, 31, 24),
            ]
        );
        let dequeue = [
            (D::DEQUEUE_CYCLE_STATE_OFFSET, D::DEQUEUE_CYCLE_STATE_BITS),
            (D::STREAM_CONTEXT_TYPE_OFFSET, D::STREAM_CONTEXT_TYPE_BITS),
            (
                D::NEW_TR_DEQUEUE_POINTER_OFFSET,
                D::NEW_TR_DEQUEUE_POINTER_BITS,
            ),
            (D::STREAM_ID_OFFSET, D::STREAM_ID_BITS),
            (D::CYCLE_BIT_OFFSET, D::CYCLE_BIT_BITS),
            (D::TRB_TYPE_OFFSET, D::TRB_TYPE_BITS),
            (D::ENDPOINT_ID_OFFSET, D::ENDPOINT_ID_BITS),
            (D::SLOT_ID_OFFSET, D::SLOT_ID_BITS),
        ];
        assert_eq!(
            dequeue,
            [
                at(0x00, 0, 0),
                at(0x00, 3, 1),
                at(0x00, 63, 4),
                at(0x08, 31, 16),
                at(0x0C, 0, 0),
                at(0x0C, 15, 10),
                at(0x0C, 20, 16),
                at(0x0C, 31, 24),
            ]
        );
    }

    #[test]
    fn a_setup_stage_trb_carries_the_setup_packet_as_figure_4_14_maps_it() {
        // GET_DESCRIPTOR(Device) for 18 bytes, the first request of every
        // enumeration: 80 06 00 01 00 00 12 00, then length 8, IDT, TRT = IN.
        let mut bytes = [0; 16];
        bytes[..8].copy_from_slice(&[0x80, 0x06, 0x00, 0x01, 0x00, 0x00, 0x12, 0x00]);
        bytes[8] = 8;
        bytes[12] = 0b0100_0001;
        bytes[13] = 0b0000_1000; // Setup Stage (2) in bits 15:10
        bytes[14] = 3;
        let trb = Trb::from_le_bytes(bytes);
        let setup = trb.view::<SetupStageTrb>().expect("a Setup Stage TRB");
        assert_eq!(setup.bm_request_type().direction(), Direction::In);
        assert_eq!(setup.bm_request_type().kind(), RequestKind::Standard);
        assert_eq!(setup.bm_request_type().recipient(), Recipient::Device);
        assert_eq!(setup.b_request(), 6);
        assert_eq!(setup.w_value(), 0x0100);
        assert_eq!(setup.w_index(), 0);
        assert_eq!(setup.w_length(), 18);
        assert_eq!(
            setup.trb_transfer_length(),
            TransferLength::new(8).expect("8")
        );
        assert!(setup.cycle_bit());
        assert!(setup.immediate_data());
        assert!(!setup.interrupt_on_completion());
        assert_eq!(setup.transfer_type(), TransferType::InDataStage);
        assert_eq!(setup.setup_packet().w_length.get(), 18);
        assert_eq!(setup.into_trb().to_le_bytes(), bytes);
    }

    #[test]
    fn a_transfer_event_reads_back_as_it_was_built() {
        let event = TransferEventTrb::typed()
            .with_trb_pointer(0x1234_5670)
            .with_trb_transfer_length(ResidualLength::new(5).expect("5"))
            .with_completion_code(CompletionCode::ShortPacket.into())
            .with_cycle_bit(true)
            .with_endpoint_id(EndpointId::new(3).expect("3"))
            .with_slot_id(7);
        let bytes = event.into_trb().to_le_bytes();
        assert_eq!(
            bytes,
            [
                0x70,
                0x56,
                0x34,
                0x12,
                0,
                0,
                0,
                0,
                5,
                0,
                0,
                13,
                0x01,
                0b1000_0000,
                3,
                7
            ]
        );
        let trb = Trb::from_le_bytes(bytes);
        assert_eq!(trb.trb_type().known(), Some(TrbType::TransferEvent));
        assert_eq!(trb.view::<TransferEventTrb>(), Some(event));
        assert_eq!(trb.view::<CommandCompletionEventTrb>(), None);
    }

    #[test]
    fn a_link_trb_points_at_its_segment() {
        let segment = Ptr16::new(Iova::new(0xABCD_E000)).expect("aligned");
        let link = LinkTrb::typed()
            .with_ring_segment_pointer(segment)
            .with_toggle_cycle(true)
            .with_interrupter_target(InterrupterTarget::new(2).expect("2"));
        let bytes = link.into_trb().to_le_bytes();
        assert_eq!(bytes[..8], 0xABCD_E000_u64.to_le_bytes());
        // Interrupter Target 2 is bit 23 of Dword 2, the top bit of byte 10.
        assert_eq!(&bytes[10..12], &[0b1000_0000, 0]);
        assert_eq!(bytes[12], 0b10);
        assert_eq!(bytes[13], 0b0001_1000);
        assert_eq!(
            Trb::from_le_bytes(bytes)
                .view::<LinkTrb>()
                .map(|link| link.ring_segment_pointer()),
            Some(segment)
        );
    }

    proptest! {
        #[test]
        fn every_trb_image_round_trips(bytes in any::<[u8; 16]>()) {
            let trb = Trb::from_le_bytes(bytes);
            prop_assert_eq!(trb.to_le_bytes(), bytes);
            prop_assert_eq!(NormalTrb::from_trb(trb).into_trb(), trb);
            prop_assert_eq!(TransferEventTrb::from_trb(trb).into_trb(), trb);
            prop_assert_eq!(SetTrDequeuePointerCommandTrb::from_trb(trb).into_trb(), trb);
        }

        #[test]
        fn a_trb_is_viewed_only_as_its_own_type(bytes in any::<[u8; 16]>()) {
            let trb = Trb::from_le_bytes(bytes);
            let code = trb.trb_type();
            prop_assert_eq!(trb.view::<NormalTrb>().is_some(), code.known() == Some(TrbType::Normal));
            prop_assert_eq!(
                trb.view::<CommandCompletionEventTrb>().is_some(),
                code.known() == Some(TrbType::CommandCompletionEvent)
            );
        }

        #[test]
        fn the_template_rewrites_only_the_cycle_bit(bytes in any::<[u8; 16]>(), cycle: bool) {
            let trb = Trb::from_le_bytes(bytes);
            let rewritten = trb.with_cycle_bit(cycle).to_le_bytes();
            prop_assert_eq!(&rewritten[..12], &bytes[..12]);
            prop_assert_eq!(rewritten[12] % 2 == 1, cycle);
            prop_assert_eq!(rewritten[12] / 2, bytes[12] / 2);
            prop_assert_eq!(&rewritten[13..], &bytes[13..]);
        }

        #[test]
        fn a_completion_code_is_carried_whatever_its_value(code: u8) {
            let event = CommandCompletionEventTrb::typed()
                .with_completion_code(CompletionCodeRaw::from_bits(code));
            let bytes = event.into_trb().to_le_bytes();
            prop_assert_eq!(bytes[11], code);
        }
    }
}
