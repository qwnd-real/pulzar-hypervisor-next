//! The structures a driver builds for a controller: commands and contexts
//! (xHCI §6.2, §6.4.3), written as software writes them.

use alloc::vec::Vec;

use usb::{Direction, RequestType};
use zerocopy::FromZeros;

use crate::{
    Iova,
    iova::TestMemory,
    layout::{
        AddContextFlags, AddressDeviceCommandTrb, ConfigureEndpointCommandTrb, ContextStride,
        DataStageTrb, DisableSlotCommandTrb, DropContextFlags, EnableSlotCommandTrb,
        EndpointContext, EndpointId, EndpointType, EvaluateContextCommandTrb, EventDataTrb,
        InputContext, InputControlContext, InterrupterTarget, NoOpCommandTrb, NoOpTrb, NormalTrb,
        Ptr16, ResetDeviceCommandTrb, ResetEndpointCommandTrb, SetTrDequeuePointerCommandTrb,
        SetupStageTrb, SlotContext, StatusStageTrb, StopEndpointCommandTrb, TrDequeuePointer,
        TransferLength, TransferType, Trb, TrbView,
    },
    sim::context::store,
};

/// A Device Context Index.
pub(super) fn dci(index: u8) -> EndpointId {
    EndpointId::new(index).expect("a Device Context Index")
}

/// A pointer to a TRB, as a field holds it.
fn pointer(at: Iova) -> Ptr16 {
    Ptr16::new(at).expect("a pointer to a TRB")
}

/// A No Op Command.
pub(super) fn no_op() -> Trb {
    NoOpCommandTrb::typed().into_trb()
}

/// An Enable Slot Command.
pub(super) fn enable_slot() -> Trb {
    EnableSlotCommandTrb::typed().into_trb()
}

/// A Disable Slot Command for slot `slot`.
pub(super) fn disable_slot(slot: u8) -> Trb {
    DisableSlotCommandTrb::typed().with_slot_id(slot).into_trb()
}

/// An Address Device Command for slot `slot` with the Input Context at
/// `input`.
pub(super) fn address_device(slot: u8, input: Iova, block_set_address: bool) -> Trb {
    AddressDeviceCommandTrb::typed()
        .with_slot_id(slot)
        .with_input_context_pointer(pointer(input))
        .with_block_set_address_request(block_set_address)
        .into_trb()
}

/// A Configure Endpoint Command for slot `slot` with the Input Context at
/// `input`.
pub(super) fn configure_endpoint(slot: u8, input: Iova, deconfigure: bool) -> Trb {
    ConfigureEndpointCommandTrb::typed()
        .with_slot_id(slot)
        .with_input_context_pointer(pointer(input))
        .with_deconfigure(deconfigure)
        .into_trb()
}

/// An Evaluate Context Command for slot `slot` with the Input Context at
/// `input`.
pub(super) fn evaluate_context(slot: u8, input: Iova) -> Trb {
    EvaluateContextCommandTrb::typed()
        .with_slot_id(slot)
        .with_input_context_pointer(pointer(input))
        .into_trb()
}

/// A Reset Endpoint Command.
pub(super) fn reset_endpoint(slot: u8, endpoint: u8, preserve: bool) -> Trb {
    ResetEndpointCommandTrb::typed()
        .with_slot_id(slot)
        .with_endpoint_id(dci(endpoint))
        .with_transfer_state_preserve(preserve)
        .into_trb()
}

/// A Stop Endpoint Command.
pub(super) fn stop_endpoint(slot: u8, endpoint: u8) -> Trb {
    StopEndpointCommandTrb::typed()
        .with_slot_id(slot)
        .with_endpoint_id(dci(endpoint))
        .into_trb()
}

/// A Set TR Dequeue Pointer Command.
pub(super) fn set_tr_dequeue_pointer(slot: u8, endpoint: u8, at: Iova, cycle: bool) -> Trb {
    SetTrDequeuePointerCommandTrb::typed()
        .with_slot_id(slot)
        .with_endpoint_id(dci(endpoint))
        .with_new_tr_dequeue_pointer(pointer(at))
        .with_dequeue_cycle_state(cycle)
        .into_trb()
}

/// A Reset Device Command.
pub(super) fn reset_device(slot: u8) -> Trb {
    ResetDeviceCommandTrb::typed().with_slot_id(slot).into_trb()
}

/// A Slot Context for a device on root hub port `port` reached along `route`,
/// whose last valid endpoint is `entries` and whose events go to interrupter
/// `interrupter`.
pub(super) fn slot_context(port: u8, route: u32, entries: u8, interrupter: u16) -> SlotContext {
    let mut slot = SlotContext::new_zeroed();
    slot.dword0 = slot
        .dword0
        .with_route_string(route)
        .with_context_entries(entries);
    slot.dword1 = slot.dword1.with_root_hub_port_number(port);
    slot.dword2 = slot
        .dword2
        .with_interrupter_target(InterrupterTarget::new(interrupter).expect("an interrupter"));
    slot
}

/// An Endpoint Context of type `kind` for a ring at `ring` whose consumer cycle
/// state is `cycle`.
pub(super) fn endpoint_context(
    kind: EndpointType,
    ring: Iova,
    cycle: bool,
    max_packet: u16,
    interval: u8,
) -> EndpointContext {
    let mut endpoint = EndpointContext::new_zeroed();
    endpoint.dword0 = endpoint.dword0.with_interval(interval);
    endpoint.dword1 = endpoint
        .dword1
        .with_error_count(3)
        .with_endpoint_type(kind)
        .with_max_packet_size(max_packet);
    endpoint.tr_dequeue = TrDequeuePointer::new()
        .with_dequeue_cycle_state(cycle)
        .with_tr_dequeue_pointer(pointer(ring));
    endpoint.dword4 = endpoint.dword4.with_average_trb_length(8);
    endpoint
}

/// An Input Context: which contexts the command adds and drops, and the
/// contexts themselves.
#[derive(Clone, Debug)]
pub(super) struct Input {
    /// Device Context Indexes with an Add Context flag; 0 is the slot.
    pub(super) add: Vec<u8>,
    /// Device Context Indexes with a Drop Context flag.
    pub(super) drop: Vec<u8>,
    /// The Input Slot Context.
    pub(super) slot: SlotContext,
    /// The Input Endpoint Contexts.
    pub(super) endpoints: Vec<(u8, EndpointContext)>,
}

impl Input {
    /// An Input Context that adds the slot and Endpoint 0, as an Address
    /// Device Command wants one.
    pub(super) fn address(slot: SlotContext, control: EndpointContext) -> Self {
        Self {
            add: alloc::vec![0, 1],
            drop: Vec::new(),
            slot,
            endpoints: alloc::vec![(1, control)],
        }
    }

    /// Writes it at `at`, laid out with `stride`.
    pub(super) fn write(&self, memory: &TestMemory, stride: ContextStride, at: Iova) {
        let context = InputContext::new(at, stride).expect("an Input Context");
        memory.ram(at, context.bytes());
        let mut control = InputControlContext::new_zeroed();
        let mut add = AddContextFlags::NONE;
        let mut drop = DropContextFlags::NONE;
        for &index in &self.add {
            add = add.with(dci(index)).expect("an Add Context flag");
        }
        for &index in &self.drop {
            drop = drop.with(dci(index)).expect("a Drop Context flag");
        }
        control.dword0 = control.dword0.with_drop_context_flags(drop);
        control.dword1 = control.dword1.with_add_context_flags(add);
        store(memory, context.input_control(), &control).expect("test memory");
        store(memory, context.slot(), &self.slot).expect("test memory");
        for (index, endpoint) in &self.endpoints {
            store(memory, context.endpoint(dci(*index)), endpoint).expect("test memory");
        }
    }
}

/// A Normal TRB for `length` bytes at `buffer`.
pub(super) fn normal(buffer: u64, length: u32) -> NormalTrb {
    NormalTrb::typed()
        .with_data_buffer_pointer(buffer)
        .with_trb_transfer_length(TransferLength::new(length).expect("a TRB length"))
}

/// A Setup Stage TRB for a request of `kind` (bmRequestType), `request`,
/// `value`, `index` and `length`, whose Data Stage is `transfer`.
pub(super) fn setup(
    kind: u8,
    request: u8,
    value: u16,
    index: u16,
    length: u16,
    transfer: TransferType,
) -> SetupStageTrb {
    SetupStageTrb::typed()
        .with_bm_request_type(RequestType::from_bits(kind))
        .with_b_request(request)
        .with_w_value(value)
        .with_w_index(index)
        .with_w_length(length)
        .with_trb_transfer_length(TransferLength::new(8).expect("eight bytes"))
        .with_immediate_data(true)
        .with_transfer_type(transfer)
}

/// A Data Stage TRB for `length` bytes at `buffer`.
pub(super) fn data(buffer: u64, length: u32, direction: Direction) -> DataStageTrb {
    DataStageTrb::typed()
        .with_data_buffer_pointer(buffer)
        .with_trb_transfer_length(TransferLength::new(length).expect("a TRB length"))
        .with_direction(direction)
}

/// A Status Stage TRB.
pub(super) fn status(direction: Direction) -> StatusStageTrb {
    StatusStageTrb::typed().with_direction(direction)
}

/// An Event Data TRB carrying `value`.
pub(super) fn event_data(value: u64) -> EventDataTrb {
    EventDataTrb::typed().with_event_data(value)
}

/// A No-Op TRB for a Transfer Ring.
pub(super) fn transfer_no_op() -> NoOpTrb {
    NoOpTrb::typed()
}
