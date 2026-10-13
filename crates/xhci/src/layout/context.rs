//! Contexts: xHCI §6.2.
//!
//! A context is a run of Dwords whose fields the specification defines one
//! table per Dword, so each context here is a `#[repr(C)]` struct of one
//! bitfield per Dword, and an offset in a table is the offset of the field in
//! the struct. Each struct is also the context's 32-byte memory image.
//!
//! A controller lays its contexts out every 32 or every 64 bytes, as its
//! HCCPARAMS1 says; with 64, the second half of each is reserved for it
//! (xHCI §6.2.2, §6.2.3). That is a property of the controller rather than of
//! any context, so it is a [`ContextStride`] that [`DeviceContext`] and
//! [`InputContext`] place their contexts by.

use bitfield_struct::bitfield;
use zerocopy::{
    FromBytes, Immutable, IntoBytes, KnownLayout, Unaligned,
    little_endian::{U32, U64},
};

use super::{
    AddContextFlags, DropContextFlags, EndpointId, EndpointStateRaw, EndpointType,
    InterrupterTarget, PortSpeedId, Ptr16, SlotStateRaw,
};
use crate::Iova;

/// Slot Context: xHCI §6.2.2, Figure 6-2.
#[repr(C)]
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned,
)]
pub struct SlotContext {
    /// Offset 00h: Table 6-4.
    pub dword0: SlotContextDword0,
    /// Offset 04h: Table 6-5.
    pub dword1: SlotContextDword1,
    /// Offset 08h: Table 6-6.
    pub dword2: SlotContextDword2,
    /// Offset 0Ch: Table 6-7.
    pub dword3: SlotContextDword3,
    /// Offsets 10h-1Fh: xHCI Reserved (`RsvdO`), the controller's alone.
    pub xhci_reserved: [U32; 4],
}

const _: () = assert!(size_of::<SlotContext>() == 0x20);
const _: () = assert!(core::mem::offset_of!(SlotContext, dword1) == 0x04);
const _: () = assert!(core::mem::offset_of!(SlotContext, dword2) == 0x08);
const _: () = assert!(core::mem::offset_of!(SlotContext, dword3) == 0x0C);
const _: () = assert!(core::mem::offset_of!(SlotContext, xhci_reserved) == 0x10);

/// Slot Context, offset 00h: xHCI Table 6-4.
#[bitfield(u32, repr = U32, from = U32::new, into = U32::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct SlotContextDword0 {
    /// Route String.
    #[bits(20)]
    pub route_string: u32,
    /// Speed: deprecated and reserved; once the device's port speed.
    #[bits(4)]
    pub speed: PortSpeedId,
    /// RsvdZ, bit 24.
    #[bits(1)]
    __: u8,
    /// Multi-TT (MTT).
    pub multi_tt: bool,
    /// Hub.
    pub hub: bool,
    /// Context Entries: the index of the last valid Endpoint Context.
    #[bits(5)]
    pub context_entries: u8,
}

/// Slot Context, offset 04h: xHCI Table 6-5.
#[bitfield(u32, repr = U32, from = U32::new, into = U32::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct SlotContextDword1 {
    /// Max Exit Latency, in microseconds.
    pub max_exit_latency: u16,
    /// Root Hub Port Number.
    pub root_hub_port_number: u8,
    /// Number of Ports, of a hub.
    pub number_of_ports: u8,
}

/// Slot Context, offset 08h: xHCI Table 6-6.
#[bitfield(u32, repr = U32, from = U32::new, into = U32::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct SlotContextDword2 {
    /// Parent Hub Slot ID.
    pub parent_hub_slot_id: u8,
    /// Parent Port Number.
    pub parent_port_number: u8,
    /// TT Think Time (TTT).
    #[bits(2)]
    pub tt_think_time: u8,
    /// RsvdZ, bits 21:18.
    #[bits(4)]
    __: u8,
    /// Interrupter Target.
    #[bits(10)]
    pub interrupter_target: InterrupterTarget,
}

/// Slot Context, offset 0Ch: xHCI Table 6-7.
#[bitfield(u32, repr = U32, from = U32::new, into = U32::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct SlotContextDword3 {
    /// USB Device Address.
    pub usb_device_address: u8,
    /// RsvdZ, bits 26:8.
    #[bits(19)]
    __: u32,
    /// Slot State.
    #[bits(5)]
    pub slot_state: SlotStateRaw,
}

/// Endpoint Context: xHCI §6.2.3, Figure 6-3.
#[repr(C)]
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned,
)]
pub struct EndpointContext {
    /// Offset 00h: Table 6-8.
    pub dword0: EndpointContextDword0,
    /// Offset 04h: Table 6-9.
    pub dword1: EndpointContextDword1,
    /// Offsets 08h-0Fh: Table 6-10.
    pub tr_dequeue: TrDequeuePointer,
    /// Offset 10h: Table 6-11.
    pub dword4: EndpointContextDword4,
    /// Offsets 14h-1Fh: xHCI Reserved (`RsvdO`), the controller's alone.
    pub xhci_reserved: [U32; 3],
}

const _: () = assert!(size_of::<EndpointContext>() == 0x20);
const _: () = assert!(core::mem::offset_of!(EndpointContext, dword1) == 0x04);
const _: () = assert!(core::mem::offset_of!(EndpointContext, tr_dequeue) == 0x08);
const _: () = assert!(core::mem::offset_of!(EndpointContext, dword4) == 0x10);
const _: () = assert!(core::mem::offset_of!(EndpointContext, xhci_reserved) == 0x14);

/// Endpoint Context, offset 00h: xHCI Table 6-8.
#[bitfield(u32, repr = U32, from = U32::new, into = U32::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct EndpointContextDword0 {
    /// Endpoint State (EP State).
    #[bits(3)]
    pub endpoint_state: EndpointStateRaw,
    /// RsvdZ, bits 7:3.
    #[bits(5)]
    __: u8,
    /// Mult.
    #[bits(2)]
    pub mult: u8,
    /// Max Primary Streams (`MaxPStreams`).
    #[bits(5)]
    pub max_primary_streams: u8,
    /// Linear Stream Array (LSA).
    pub linear_stream_array: bool,
    /// Interval, as an exponent of 125 µs.
    pub interval: u8,
    /// Max Endpoint Service Time Interval Payload High (Max ESIT Payload Hi).
    pub max_esit_payload_hi: u8,
}

/// Endpoint Context, offset 04h: xHCI Table 6-9.
#[bitfield(u32, repr = U32, from = U32::new, into = U32::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct EndpointContextDword1 {
    /// RsvdZ, bit 0.
    #[bits(1)]
    __: u8,
    /// Error Count (`CErr`).
    #[bits(2)]
    pub error_count: u8,
    /// Endpoint Type (EP Type).
    #[bits(3)]
    pub endpoint_type: EndpointType,
    /// RsvdZ, bit 6.
    #[bits(1)]
    __: u8,
    /// Host Initiate Disable (HID).
    pub host_initiate_disable: bool,
    /// Max Burst Size.
    pub max_burst_size: u8,
    /// Max Packet Size.
    pub max_packet_size: u16,
}

/// Endpoint Context, offsets 08h-0Fh: xHCI Table 6-10.
#[bitfield(u64, repr = U64, from = U64::new, into = U64::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct TrDequeuePointer {
    /// Dequeue Cycle State (DCS).
    pub dequeue_cycle_state: bool,
    /// RsvdZ, bits 3:1.
    #[bits(3)]
    __: u8,
    /// TR Dequeue Pointer: of a transfer ring, or with streams of a Stream
    /// Context Array. As output, meaningful only while the endpoint is Halted
    /// or Stopped.
    #[bits(60)]
    pub tr_dequeue_pointer: Ptr16,
}

/// Endpoint Context, offset 10h: xHCI Table 6-11.
#[bitfield(u32, repr = U32, from = U32::new, into = U32::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct EndpointContextDword4 {
    /// Average TRB Length.
    pub average_trb_length: u16,
    /// Max Endpoint Service Time Interval Payload Low (Max ESIT Payload Lo).
    pub max_esit_payload_lo: u16,
}

/// Input Control Context: xHCI §6.2.5.1, Figure 6-6.
#[repr(C)]
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned,
)]
pub struct InputControlContext {
    /// Offset 00h: Table 6-15.
    pub dword0: InputControlContextDword0,
    /// Offset 04h: Table 6-16.
    pub dword1: InputControlContextDword1,
    /// Offsets 08h-1Bh: `RsvdZ`.
    pub rsvdz: [U32; 5],
    /// Offset 1Ch: Table 6-17.
    pub dword7: InputControlContextDword7,
}

const _: () = assert!(size_of::<InputControlContext>() == 0x20);
const _: () = assert!(core::mem::offset_of!(InputControlContext, dword1) == 0x04);
const _: () = assert!(core::mem::offset_of!(InputControlContext, rsvdz) == 0x08);
const _: () = assert!(core::mem::offset_of!(InputControlContext, dword7) == 0x1C);

/// Input Control Context, offset 00h: xHCI Table 6-15.
#[bitfield(u32, repr = U32, from = U32::new, into = U32::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct InputControlContextDword0 {
    /// RsvdZ, bits 1:0.
    #[bits(2)]
    __: u8,
    /// Drop Context flags (D2-D31).
    #[bits(30)]
    pub drop_context_flags: DropContextFlags,
}

/// Input Control Context, offset 04h: xHCI Table 6-16.
#[bitfield(u32, repr = U32, from = U32::new, into = U32::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct InputControlContextDword1 {
    /// Add Context flags (A0-A31).
    #[bits(32)]
    pub add_context_flags: AddContextFlags,
}

/// Input Control Context, offset 1Ch: xHCI Table 6-17.
#[bitfield(u32, repr = U32, from = U32::new, into = U32::get)]
#[derive(PartialEq, Eq, FromBytes, IntoBytes, Immutable, KnownLayout, Unaligned)]
pub struct InputControlContextDword7 {
    /// Configuration Value.
    pub configuration_value: u8,
    /// Interface Number.
    pub interface_number: u8,
    /// Alternate Setting.
    pub alternate_setting: u8,
    /// RsvdZ, bits 31:24.
    __: u8,
}

/// How far apart a controller lays its contexts: the Context Size (CSZ) flag
/// of HCCPARAMS1 (xHCI Table 5-13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextStride {
    /// 32-byte contexts (CSZ = 0).
    Bytes32,
    /// 64-byte contexts (CSZ = 1), each a 32-byte one followed by 32 bytes
    /// reserved for the controller.
    Bytes64,
}

impl ContextStride {
    /// The stride a controller's CSZ flag says it uses.
    #[must_use]
    pub const fn of(context_size: bool) -> Self {
        if context_size {
            Self::Bytes64
        } else {
            Self::Bytes32
        }
    }

    /// Bytes from one context to the next.
    #[must_use]
    pub const fn bytes(self) -> u64 {
        match self {
            Self::Bytes32 => 32,
            Self::Bytes64 => 64,
        }
    }
}

/// Where the contexts of a Device Context lie: xHCI §6.2.1, Figure 6-1.
///
/// Entry 0 is the Slot Context and entry `n` the Endpoint Context of Device
/// Context Index `n`, 32 entries in all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceContext {
    /// The first entry.
    base: Iova,
    /// How far apart the entries are.
    stride: ContextStride,
}

impl DeviceContext {
    /// Entries in a Device Context.
    pub(crate) const ENTRIES: u64 = 32;

    /// The Device Context at `base`, unless it would run past the end of the
    /// address space.
    #[must_use]
    pub const fn new(base: Iova, stride: ContextStride) -> Option<Self> {
        match base.checked_add(Self::ENTRIES * stride.bytes()) {
            Some(_) => Some(Self { base, stride }),
            None => None,
        }
    }

    /// Bytes the Device Context occupies.
    #[must_use]
    pub const fn bytes(self) -> u64 {
        Self::ENTRIES * self.stride.bytes()
    }

    /// Where its Slot Context lies.
    #[must_use]
    pub const fn slot(self) -> Iova {
        self.base
    }

    /// Where the Endpoint Context of `dci` lies; index 0 is the Slot Context.
    #[must_use]
    pub const fn endpoint(self, dci: EndpointId) -> Iova {
        entry(self.base, self.stride, dci.get() as u64)
    }
}

/// Where the contexts of an Input Context lie: xHCI §6.2.5, Figure 6-5.
///
/// Entry 0 is the Input Control Context; a Device Context follows it, so the
/// Slot Context is entry 1 and the Endpoint Context of Device Context Index
/// `n` entry `n + 1`, 33 entries in all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputContext {
    /// The first entry.
    base: Iova,
    /// How far apart the entries are.
    stride: ContextStride,
}

impl InputContext {
    /// Entries in an Input Context.
    const ENTRIES: u64 = 33;

    /// The Input Context at `base`, unless it would run past the end of the
    /// address space.
    #[must_use]
    pub const fn new(base: Iova, stride: ContextStride) -> Option<Self> {
        match base.checked_add(Self::ENTRIES * stride.bytes()) {
            Some(_) => Some(Self { base, stride }),
            None => None,
        }
    }

    /// Bytes the Input Context occupies.
    #[must_use]
    pub const fn bytes(self) -> u64 {
        Self::ENTRIES * self.stride.bytes()
    }

    /// Where its Input Control Context lies.
    #[must_use]
    pub const fn input_control(self) -> Iova {
        self.base
    }

    /// Where its Slot Context lies.
    #[must_use]
    pub const fn slot(self) -> Iova {
        entry(self.base, self.stride, 1)
    }

    /// Where the Endpoint Context of `dci` lies; index 0 is the Slot Context.
    #[must_use]
    pub const fn endpoint(self, dci: EndpointId) -> Iova {
        entry(self.base, self.stride, dci.get() as u64 + 1)
    }
}

/// Entry `index` of a context array at `base`, which its constructor proved
/// to lie inside the address space.
const fn entry(base: Iova, stride: ContextStride, index: u64) -> Iova {
    Iova::new(base.as_u64() + index * stride.bytes())
}

#[cfg(test)]
mod tests {
    //! The golden tables transcribe each Dword's field table as bit ranges,
    //! independently of the structs, and compare them with the offsets and
    //! widths the structs generate.

    use zerocopy::{FromBytes, IntoBytes, little_endian::U32};

    use super::{
        ContextStride, DeviceContext, EndpointContext, EndpointContextDword0,
        EndpointContextDword1, EndpointContextDword4, InputContext, InputControlContext,
        InputControlContextDword0, InputControlContextDword1, InputControlContextDword7,
        SlotContext, SlotContextDword0, SlotContextDword1, SlotContextDword2, SlotContextDword3,
        TrDequeuePointer,
    };
    use crate::{
        Iova,
        layout::{EndpointId, EndpointState, EndpointType, Ptr16, SlotState},
    };

    /// A field at bits `high:low`, as `(first bit, width)`.
    const fn bits(high: usize, low: usize) -> (usize, usize) {
        (low, high - low + 1)
    }

    #[test]
    fn a_slot_context_is_tables_6_4_to_6_7() {
        type D0 = SlotContextDword0;
        type D1 = SlotContextDword1;
        type D2 = SlotContextDword2;
        type D3 = SlotContextDword3;
        let fields = [
            (D0::ROUTE_STRING_OFFSET, D0::ROUTE_STRING_BITS),
            (D0::SPEED_OFFSET, D0::SPEED_BITS),
            (D0::MULTI_TT_OFFSET, D0::MULTI_TT_BITS),
            (D0::HUB_OFFSET, D0::HUB_BITS),
            (D0::CONTEXT_ENTRIES_OFFSET, D0::CONTEXT_ENTRIES_BITS),
            (D1::MAX_EXIT_LATENCY_OFFSET, D1::MAX_EXIT_LATENCY_BITS),
            (
                D1::ROOT_HUB_PORT_NUMBER_OFFSET,
                D1::ROOT_HUB_PORT_NUMBER_BITS,
            ),
            (D1::NUMBER_OF_PORTS_OFFSET, D1::NUMBER_OF_PORTS_BITS),
            (D2::PARENT_HUB_SLOT_ID_OFFSET, D2::PARENT_HUB_SLOT_ID_BITS),
            (D2::PARENT_PORT_NUMBER_OFFSET, D2::PARENT_PORT_NUMBER_BITS),
            (D2::TT_THINK_TIME_OFFSET, D2::TT_THINK_TIME_BITS),
            (D2::INTERRUPTER_TARGET_OFFSET, D2::INTERRUPTER_TARGET_BITS),
            (D3::USB_DEVICE_ADDRESS_OFFSET, D3::USB_DEVICE_ADDRESS_BITS),
            (D3::SLOT_STATE_OFFSET, D3::SLOT_STATE_BITS),
        ];
        let spec = [
            bits(19, 0),
            bits(23, 20),
            bits(25, 25),
            bits(26, 26),
            bits(31, 27),
            bits(15, 0),
            bits(23, 16),
            bits(31, 24),
            bits(7, 0),
            bits(15, 8),
            bits(17, 16),
            bits(31, 22),
            bits(7, 0),
            bits(31, 27),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn an_endpoint_context_is_tables_6_8_to_6_11() {
        type D0 = EndpointContextDword0;
        type D1 = EndpointContextDword1;
        type D2 = TrDequeuePointer;
        type D4 = EndpointContextDword4;
        let fields = [
            (D0::ENDPOINT_STATE_OFFSET, D0::ENDPOINT_STATE_BITS),
            (D0::MULT_OFFSET, D0::MULT_BITS),
            (D0::MAX_PRIMARY_STREAMS_OFFSET, D0::MAX_PRIMARY_STREAMS_BITS),
            (D0::LINEAR_STREAM_ARRAY_OFFSET, D0::LINEAR_STREAM_ARRAY_BITS),
            (D0::INTERVAL_OFFSET, D0::INTERVAL_BITS),
            (D0::MAX_ESIT_PAYLOAD_HI_OFFSET, D0::MAX_ESIT_PAYLOAD_HI_BITS),
            (D1::ERROR_COUNT_OFFSET, D1::ERROR_COUNT_BITS),
            (D1::ENDPOINT_TYPE_OFFSET, D1::ENDPOINT_TYPE_BITS),
            (
                D1::HOST_INITIATE_DISABLE_OFFSET,
                D1::HOST_INITIATE_DISABLE_BITS,
            ),
            (D1::MAX_BURST_SIZE_OFFSET, D1::MAX_BURST_SIZE_BITS),
            (D1::MAX_PACKET_SIZE_OFFSET, D1::MAX_PACKET_SIZE_BITS),
            (D2::DEQUEUE_CYCLE_STATE_OFFSET, D2::DEQUEUE_CYCLE_STATE_BITS),
            (D2::TR_DEQUEUE_POINTER_OFFSET, D2::TR_DEQUEUE_POINTER_BITS),
            (D4::AVERAGE_TRB_LENGTH_OFFSET, D4::AVERAGE_TRB_LENGTH_BITS),
            (D4::MAX_ESIT_PAYLOAD_LO_OFFSET, D4::MAX_ESIT_PAYLOAD_LO_BITS),
        ];
        let spec = [
            bits(2, 0),
            bits(9, 8),
            bits(14, 10),
            bits(15, 15),
            bits(23, 16),
            bits(31, 24),
            bits(2, 1),
            bits(5, 3),
            bits(7, 7),
            bits(15, 8),
            bits(31, 16),
            bits(0, 0),
            bits(63, 4),
            bits(15, 0),
            bits(31, 16),
        ];
        assert_eq!(fields, spec);
    }

    #[test]
    fn an_input_control_context_is_tables_6_15_to_6_17() {
        type D0 = InputControlContextDword0;
        type D1 = InputControlContextDword1;
        type D7 = InputControlContextDword7;
        let fields = [
            (D0::DROP_CONTEXT_FLAGS_OFFSET, D0::DROP_CONTEXT_FLAGS_BITS),
            (D1::ADD_CONTEXT_FLAGS_OFFSET, D1::ADD_CONTEXT_FLAGS_BITS),
            (D7::CONFIGURATION_VALUE_OFFSET, D7::CONFIGURATION_VALUE_BITS),
            (D7::INTERFACE_NUMBER_OFFSET, D7::INTERFACE_NUMBER_BITS),
            (D7::ALTERNATE_SETTING_OFFSET, D7::ALTERNATE_SETTING_BITS),
        ];
        let spec = [
            bits(31, 2),
            bits(31, 0),
            bits(7, 0),
            bits(15, 8),
            bits(23, 16),
        ];
        assert_eq!(fields, spec);
    }

    /// The memory image of a context's eight Dwords.
    fn image(dwords: [u32; 8]) -> [u8; 32] {
        zerocopy::transmute!(dwords.map(U32::new))
    }

    #[test]
    fn an_interrupt_in_endpoint_reads_from_its_memory_image() {
        // EP State Stopped, Interval 2^3 x 125 us, CErr 3, EP Type Interrupt
        // In, Max Packet Size 8, a ring at 0x1234_5670 with DCS 1, Average
        // TRB Length 8 and Max ESIT Payload 8.
        let bytes = image([
            0x0003_0003,
            0x0008_003E,
            0x1234_5671,
            0,
            0x0008_0008,
            0,
            0,
            0,
        ]);
        let context = EndpointContext::read_from_bytes(&bytes).expect("32 bytes");
        assert_eq!(
            context.dword0.endpoint_state().known(),
            Some(EndpointState::Stopped)
        );
        assert_eq!(context.dword0.interval(), 3);
        assert_eq!(context.dword1.error_count(), 3);
        assert_eq!(context.dword1.endpoint_type(), EndpointType::InterruptIn);
        assert_eq!(context.dword1.max_packet_size(), 8);
        assert!(context.tr_dequeue.dequeue_cycle_state());
        assert_eq!(
            context.tr_dequeue.tr_dequeue_pointer(),
            Ptr16::new(Iova::new(0x1234_5670)).expect("aligned")
        );
        assert_eq!(context.dword4.average_trb_length(), 8);
        assert_eq!(context.dword4.max_esit_payload_lo(), 8);
        assert_eq!(context.as_bytes(), bytes);
    }

    #[test]
    fn a_slot_context_reads_its_state_and_target() {
        let bytes = image([0, 0, 0x00C0_0000, 0x1800_0005, 0, 0, 0, 0]);
        let context = SlotContext::read_from_bytes(&bytes).expect("32 bytes");
        assert_eq!(context.dword2.interrupter_target().get(), 3);
        assert_eq!(context.dword3.usb_device_address(), 5);
        assert_eq!(
            context.dword3.slot_state().known(),
            Some(SlotState::Configured)
        );
    }

    #[test]
    fn an_input_control_context_names_its_contexts_by_index() {
        let bytes = image([0x0000_0008, 0x0000_0009, 0, 0, 0, 0, 0, 0]);
        let context = InputControlContext::read_from_bytes(&bytes).expect("32 bytes");
        let index = |n| EndpointId::new(n).expect("below 32");
        assert!(context.dword0.drop_context_flags().contains(index(3)));
        assert!(!context.dword0.drop_context_flags().contains(index(2)));
        assert!(context.dword1.add_context_flags().contains(index(0)));
        assert!(context.dword1.add_context_flags().contains(index(3)));
        assert!(!context.dword1.add_context_flags().contains(index(1)));
    }

    #[test]
    fn contexts_lie_a_stride_apart() {
        let index = |n| EndpointId::new(n).expect("below 32");
        let device = DeviceContext::new(Iova::new(0x1000), ContextStride::Bytes64)
            .expect("inside the address space");
        assert_eq!(device.slot(), Iova::new(0x1000));
        assert_eq!(device.endpoint(index(1)), Iova::new(0x1040));
        assert_eq!(device.endpoint(index(31)), Iova::new(0x17C0));
        assert_eq!(device.bytes(), 0x800);
        let input = InputContext::new(Iova::new(0x2000), ContextStride::Bytes32)
            .expect("inside the address space");
        assert_eq!(input.input_control(), Iova::new(0x2000));
        assert_eq!(input.slot(), Iova::new(0x2020));
        assert_eq!(input.endpoint(index(1)), Iova::new(0x2040));
        assert_eq!(input.endpoint(index(31)), Iova::new(0x2400));
        assert_eq!(input.bytes(), 0x420);
        assert_eq!(ContextStride::of(true), ContextStride::Bytes64);
        assert_eq!(
            InputContext::new(Iova::new(u64::MAX - 0x400), ContextStride::Bytes32),
            None
        );
    }
}
