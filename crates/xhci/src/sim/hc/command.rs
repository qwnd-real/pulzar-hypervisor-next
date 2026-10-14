//! The Command Ring and the commands (xHCI §4.6).
//!
//! A command takes time, and its effects happen when it ends: a command that
//! is aborted before then changes nothing, which is the "checkpoint" xHCI
//! §4.6.1.2 asks an implementation for. A command that waits for a device,
//! such as a `SET_ADDRESS` request the device answers with a NAK, waits as long
//! as the device does, and only an abort ends it.

use alloc::vec::Vec;

use usb::SetupPacket;
use zerocopy::FromZeros;

use super::{CommandRun, MICROFRAME, Nanos, State, StopRequest, Violation, state::Change};
use crate::{
    DmaSpace, Iova,
    layout::{
        AddressDeviceCommandTrb, CommandCompletionEventTrb, CompletionCode, CompletionParameter,
        ConfigureEndpointCommandTrb, DeviceContext, DisableSlotCommandTrb, EndpointContext,
        EndpointId, EndpointType, EvaluateContextCommandTrb, InputContext, InputControlContext,
        LinkTrb, Ptr16, ResetDeviceCommandTrb, ResetEndpointCommandTrb,
        SetTrDequeuePointerCommandTrb, SlotContext, StopEndpointCommandTrb, TrDequeuePointer,
        TransferEventTrb, Trb, TrbType, TrbView,
    },
    sim::{
        config::RingFull,
        context::{load, output_context, store},
        device::Response,
        events::Fault,
        slot::{DCIS, Endpoint, EpState, Slot, SlotState},
    },
};

/// The command in execution.
#[derive(Clone, Copy, Debug)]
pub(super) struct Executing {
    /// Where the Command TRB is.
    at: u64,
    /// The Command TRB.
    trb: Trb,
    /// When it ends, or asks again.
    pub(super) ends: Nanos,
}

/// How a command ended.
struct Completion {
    /// The Completion Code.
    code: CompletionCode,
    /// The Slot ID the event reports.
    slot: u8,
    /// The Command Completion Parameter.
    parameter: u32,
}

impl Completion {
    /// A completion with `code` for slot `slot`.
    fn new(code: CompletionCode, slot: u8) -> Self {
        Self {
            code,
            slot,
            parameter: 0,
        }
    }
}

/// What a Configure Endpoint Command asks for.
struct Configuration {
    /// The Input Slot Context.
    slot: SlotContext,
    /// Whether A0 is set, so that the Input Slot Context counts.
    has_slot: bool,
    /// The endpoints to add, with their Input Endpoint Contexts.
    endpoints: Vec<(u8, EndpointContext)>,
    /// The endpoints to drop.
    drops: Vec<u8>,
}

/// What an Address Device Command's Input Context holds.
struct AddressInput {
    /// The Input Slot Context.
    slot: SlotContext,
    /// The Input Endpoint 0 Context.
    endpoint: EndpointContext,
    /// The root hub port the device is on.
    port: u8,
}

/// How sending `SET_ADDRESS` went.
enum SetAddress {
    /// The device took this address.
    Address(u8),
    /// The device is not ready.
    Wait,
    /// It failed, with this code.
    Failed(CompletionCode),
}

/// What executing a command came to.
enum Outcome {
    /// It ended.
    Done(Completion),
    /// It must ask again at this time, as it waits for a device.
    Retry(Nanos),
}

/// `SET_ADDRESS` (USB 2.0 §9.4, Table 9-4).
const SET_ADDRESS: u8 = 5;

/// The most addresses a USB bus has besides the default one (USB 2.0 §9.1.1.4).
const ADDRESSES: u8 = 127;

impl State {
    /// A write to the Host Controller doorbell: the Command Ring runs if
    /// Run/Stop is set (xHCI §4.6.1, §5.4.5).
    pub(super) fn ring_commands(&mut self) {
        if !self.command.run_stop() {
            return;
        }
        // The doorbell after a stop request and before the ring has stopped is
        // undefined (xHCI §5.4.5).
        if self.command_ring.stop.is_some() {
            self.violate(Violation::DoorbellBeforeStopped);
        }
        if self.command_ring.run == CommandRun::Running {
            return;
        }
        // A pointer written while the ring was stopped is where it restarts,
        // and the current dequeue pointer otherwise (xHCI §4.6.1.1).
        if self.command_ring.dirty {
            let written =
                crate::layout::CommandRingControlWrite::from_bits(self.command_ring.written);
            self.command_ring.dequeue = written.command_ring_pointer().iova().as_u64();
            self.command_ring.cycle = written.ring_cycle_state();
            self.command_ring.dirty = false;
        }
        self.command_ring.run = CommandRun::Running;
    }

    /// A write to the doorbell of slot `id` with DB Target `target` (xHCI
    /// §4.7, §4.8.3).
    pub(super) fn ring_endpoint(&mut self, id: u8, target: u8) {
        let Some(dci) = EndpointId::new(target).filter(|dci| dci.get() != 0) else {
            // DB Target values 0 and 32 to 255 are reserved.
            return;
        };
        let state = self
            .slot(id)
            .filter(|slot| slot.state.has_device())
            .and_then(|slot| slot.endpoints.get(usize::from(dci.get()) - 1))
            .map(|endpoint| endpoint.state);
        match state {
            // A slot or an endpoint that is disabled: software may not ring
            // it, and an Endpoint Not Enabled Error says so on the Primary
            // Event Ring (xHCI §5.6).
            None | Some(EpState::Disabled) => {
                self.violate(Violation::DoorbellDisabled { slot: id, target });
                let event = TransferEventTrb::typed()
                    .with_completion_code(CompletionCode::EndpointNotEnabledError.into())
                    .with_endpoint_id(dci)
                    .with_slot_id(id);
                self.post(0, event.into_trb(), true);
            }
            // The controller ignores a doorbell for a halted endpoint or one in
            // error (xHCI §4.8.3).
            Some(EpState::Halted | EpState::Error) => {}
            Some(EpState::Running) => self.kick(id, dci.get()),
            // A doorbell starts a stopped endpoint (xHCI §4.8.3).
            Some(EpState::Stopped) => {
                if let Some(endpoint) = self.slot_mut(id).and_then(|slot| slot.endpoint(dci.get()))
                {
                    endpoint.state = EpState::Running;
                }
                self.kick(id, dci.get());
                let lag = self.lag_of(Change::Restart);
                if let Err(Fault(at)) = self.note_change(id, dci.get(), lag) {
                    self.fail(at);
                }
            }
        }
    }

    /// Carries a Command Ring forward as far as time and the ring allow.
    pub(super) fn step_commands(&mut self) {
        while let Some(more) = self.step_command().transpose() {
            match more {
                Ok(()) => {}
                Err(Fault(at)) => {
                    self.fail(at);
                    return;
                }
            }
        }
    }

    /// One step of the Command Ring. `None` when there is nothing more to do
    /// until time passes or software acts.
    fn step_command(&mut self) -> Result<Option<()>, Fault> {
        let now = self.now;
        if let Some(executing) = self.command_ring.executing {
            if self.command_ring.stop == Some(StopRequest::Abort) {
                self.abort_command(executing);
                return Ok(Some(()));
            }
            if executing.ends > now {
                return Ok(None);
            }
            self.finish_command(executing)?;
            return Ok(Some(()));
        }
        if let Some(request) = self.command_ring.stop.take() {
            // Stopping, or aborting with no command executing: the ring stops
            // and says so (xHCI §4.6.1.1, §4.6.1.2). No Command Aborted event
            // is found when no command was executing.
            let _ = request;
            self.stop_command_ring();
            return Ok(Some(()));
        }
        if self.command_ring.run == CommandRun::Stopped || self.commands_blocked() {
            return Ok(None);
        }
        self.fetch_command().map(|started| started.then_some(()))
    }

    /// Whether a full Event Ring stops the Command Ring (xHCI §4.9.4): a full
    /// Primary Event Ring does, and a full Secondary one unless the
    /// controller stops only the Transfer Rings that target it.
    fn commands_blocked(&self) -> bool {
        self.interrupters
            .iter()
            .enumerate()
            .any(|(index, interrupter)| {
                interrupter.ring_ref().waiting_for_room()
                    && (index == 0 || self.config.knobs.ring_full == RingFull::All)
            })
    }

    /// Takes the next Command TRB off the ring and starts it, following Link
    /// TRBs. Returns whether it started one.
    fn fetch_command(&mut self) -> Result<bool, Fault> {
        loop {
            let at = self.command_ring.dequeue;
            let trb = self.memory.read_trb(Iova::new(at)).map_err(Fault::from)?;
            // A TRB the consumer does not own yet: the ring is empty, and
            // stays running (xHCI §4.9.2, §5.4.5 CRR); a ring the controller
            // drains before it halts is done.
            if trb.cycle_bit() != self.command_ring.cycle {
                if self.command_ring.run == CommandRun::Draining {
                    self.command_ring.run = CommandRun::Stopped;
                }
                return Ok(false);
            }
            if let Some(link) = trb.view::<LinkTrb>() {
                if link.toggle_cycle() {
                    self.command_ring.cycle = !self.command_ring.cycle;
                }
                self.command_ring.dequeue = link.ring_segment_pointer().iova().as_u64();
                continue;
            }
            let duration = match trb.trb_type().known() {
                Some(TrbType::AddressDeviceCommand) => self.config.device_command,
                _ => self.config.command,
            };
            self.command_ring.executing = Some(Executing {
                at,
                trb,
                ends: self.now + duration,
            });
            return Ok(true);
        }
    }

    /// Ends a command, or lets it wait again.
    fn finish_command(&mut self, executing: Executing) -> Result<(), Fault> {
        match self.execute(executing.trb)? {
            Outcome::Retry(again) => {
                if let Some(running) = self.command_ring.executing.as_mut() {
                    running.ends = again;
                }
            }
            Outcome::Done(done) => {
                self.command_ring.executing = None;
                self.command_ring.dequeue = executing.at + TRB;
                self.complete(executing.at, done.code, done.slot, done.parameter);
            }
        }
        Ok(())
    }

    /// Aborts the command in execution (xHCI §4.6.1.2): none of its effects
    /// happened, it is reported as aborted, the Dequeue Pointer moves past it,
    /// and the ring stops.
    fn abort_command(&mut self, executing: Executing) {
        self.command_ring.stop = None;
        self.command_ring.executing = None;
        self.command_ring.dequeue = executing.at + TRB;
        self.complete(executing.at, CompletionCode::CommandAborted, 0, 0);
        self.stop_command_ring();
    }

    /// Stops the ring, with the event that says so, whose Command TRB Pointer
    /// is the Dequeue Pointer (xHCI §4.6.1.1).
    fn stop_command_ring(&mut self) {
        self.command_ring.run = CommandRun::Stopped;
        let at = self.command_ring.dequeue;
        self.complete(at, CompletionCode::CommandRingStopped, 0, 0);
    }

    /// Posts a Command Completion Event on the Primary Event Ring (xHCI
    /// §4.6.1.1), after the endpoint states that wait for it.
    fn complete(&mut self, at: u64, code: CompletionCode, slot: u8, parameter: u32) {
        if let Err(Fault(fault)) = self.before_completion() {
            self.fail(fault);
            return;
        }
        let event = CommandCompletionEventTrb::typed()
            .with_command_trb_pointer(Ptr16::new(Iova::new(at)).expect("a TRB address"))
            .with_completion_code(code.into())
            .with_slot_id(slot)
            .with_command_completion_parameter(
                CompletionParameter::new(parameter).expect("a parameter of 24 bits"),
            );
        self.post(0, event.into_trb(), true);
    }

    /// Executes the command `trb`.
    fn execute(&mut self, trb: Trb) -> Result<Outcome, Fault> {
        // The Slot ID of a command, in the top byte of its last Dword.
        let slot = trb.to_le_bytes()[15];
        let done = |code, slot| Ok(Outcome::Done(Completion::new(code, slot)));
        let Some(kind) = trb.trb_type().known() else {
            return done(CompletionCode::TrbError, slot);
        };
        match kind {
            TrbType::NoOpCommand => done(CompletionCode::Success, 0),
            TrbType::EnableSlotCommand => Ok(Outcome::Done(self.enable_slot())),
            TrbType::DisableSlotCommand => self
                .disable_slot(DisableSlotCommandTrb::from_trb(trb))
                .map(Outcome::Done),
            TrbType::AddressDeviceCommand => {
                self.address_device(AddressDeviceCommandTrb::from_trb(trb))
            }
            TrbType::ConfigureEndpointCommand => self
                .configure_endpoint(ConfigureEndpointCommandTrb::from_trb(trb))
                .map(Outcome::Done),
            TrbType::EvaluateContextCommand => self
                .evaluate_context(EvaluateContextCommandTrb::from_trb(trb))
                .map(Outcome::Done),
            TrbType::ResetEndpointCommand => self
                .reset_endpoint(ResetEndpointCommandTrb::from_trb(trb))
                .map(Outcome::Done),
            TrbType::StopEndpointCommand => self
                .stop_endpoint(StopEndpointCommandTrb::from_trb(trb))
                .map(Outcome::Done),
            TrbType::SetTrDequeuePointerCommand => self
                .set_tr_dequeue_pointer(SetTrDequeuePointerCommandTrb::from_trb(trb))
                .map(Outcome::Done),
            TrbType::ResetDeviceCommand => self
                .reset_device(ResetDeviceCommandTrb::from_trb(trb))
                .map(Outcome::Done),
            // Commands the controller does not implement: bandwidth, latency
            // and port commands, and the ones for virtualization (xHCI
            // §4.6).
            _ => done(CompletionCode::TrbError, slot),
        }
    }

    /// Slot `id`, if there is one with that number.
    pub(super) fn slot(&self, id: u8) -> Option<&Slot> {
        self.slots.get(usize::from(id).checked_sub(1)?)
    }

    /// Slot `id`, if there is one with that number.
    pub(super) fn slot_mut(&mut self, id: u8) -> Option<&mut Slot> {
        self.slots.get_mut(usize::from(id).checked_sub(1)?)
    }

    /// Checks that slot `id` is enabled and in a state `wanted` accepts, with
    /// the completion code the commands give when it is not.
    fn check_slot(&self, id: u8, wanted: fn(SlotState) -> bool) -> Result<(), CompletionCode> {
        match self.slot(id) {
            Some(slot) if slot.state.is_enabled() => {
                if wanted(slot.state) {
                    Ok(())
                } else {
                    Err(CompletionCode::ContextStateError)
                }
            }
            _ => Err(CompletionCode::SlotNotEnabledError),
        }
    }

    /// The Output Device Context of slot `id`, if its address is known.
    fn output(&self, id: u8) -> Option<DeviceContext> {
        let base = self.slot(id)?.output?;
        DeviceContext::new(Iova::new(base), self.config.context_stride)
    }

    /// Changes the Output Slot Context of slot `id` in memory with `change`,
    /// if the slot has one.
    fn update_slot(
        &self,
        id: u8,
        change: impl FnOnce(SlotContext) -> SlotContext,
    ) -> Result<(), Fault> {
        let Some(output) = self.output(id) else {
            return Ok(());
        };
        let slot: SlotContext = load(&*self.memory, output.slot())?;
        store(&*self.memory, output.slot(), &change(slot))
    }

    /// Changes the Output Endpoint Context of slot `id`'s endpoint `dci` in
    /// memory with `change`, if the slot has an Output Device Context.
    pub(super) fn update_endpoint(
        &self,
        id: u8,
        dci: u8,
        change: impl FnOnce(EndpointContext) -> EndpointContext,
    ) -> Result<(), Fault> {
        let (Some(output), Some(index)) = (self.output(id), EndpointId::new(dci)) else {
            return Ok(());
        };
        let at = output.endpoint(index);
        let endpoint: EndpointContext = load(&*self.memory, at)?;
        store(&*self.memory, at, &change(endpoint))
    }

    /// Writes the state of slot `id`'s endpoint `dci` to the Output Endpoint
    /// Context, with the Dequeue Pointer if the endpoint is Halted or Stopped,
    /// which is where the controller stores it when an endpoint enters either
    /// state (xHCI Table 6-10): a Reset Endpoint Command that overtook a halt
    /// not written yet stores it too. A change of state that waited to be
    /// written waits no more.
    pub(super) fn write_endpoint_state(&mut self, id: u8, dci: u8) -> Result<(), Fault> {
        self.forget_lag(id, dci);
        let Some(state) = self
            .slot(id)
            .and_then(|slot| slot.endpoints.get(usize::from(dci).checked_sub(1)?))
            .map(|endpoint| endpoint.state)
        else {
            return Ok(());
        };
        if matches!(state, EpState::Halted | EpState::Stopped) {
            self.write_dequeue(id, dci)?;
        }
        self.update_endpoint(id, dci, |mut endpoint| {
            endpoint.dword0 = endpoint.dword0.with_endpoint_state(state.context().into());
            endpoint
        })
    }

    /// Enable Slot (xHCI §4.6.3): the lowest free slot within `MaxSlotsEn`.
    fn enable_slot(&mut self) -> Completion {
        let enabled = usize::from(self.configuration.max_device_slots_enabled());
        for (index, slot) in self.slots.iter_mut().enumerate().take(enabled) {
            if slot.state == SlotState::Disabled {
                slot.state = SlotState::Enabled;
                let id = u8::try_from(index + 1).expect("a slot number");
                return Completion::new(CompletionCode::Success, id);
            }
        }
        Completion::new(CompletionCode::NoSlotsAvailableError, 0)
    }

    /// Disable Slot (xHCI §4.6.4).
    fn disable_slot(&mut self, trb: DisableSlotCommandTrb) -> Result<Completion, Fault> {
        let id = trb.slot_id();
        if let Err(code) = self.check_slot(id, |_| true) {
            return Ok(Completion::new(code, id));
        }
        self.update_slot(id, |slot| SlotContext {
            dword3: slot
                .dword3
                .with_slot_state(SlotState::Disabled.context().into()),
            ..slot
        })?;
        if let Some(slot) = self.slot_mut(id) {
            slot.clear();
        }
        self.forget_lags(id);
        Ok(Completion::new(CompletionCode::Success, id))
    }

    /// Address Device (xHCI §4.6.5).
    fn address_device(&mut self, trb: AddressDeviceCommandTrb) -> Result<Outcome, Fault> {
        let id = trb.slot_id();
        let blocking = trb.block_set_address_request();
        let wanted: fn(SlotState) -> bool = if blocking {
            |state| state == SlotState::Enabled
        } else {
            |state| matches!(state, SlotState::Enabled | SlotState::Default)
        };
        let invalid = |code| Ok(Outcome::Done(Completion::new(code, id)));
        if let Err(code) = self.check_slot(id, wanted) {
            return invalid(code);
        }
        let input = match self.read_address_input(trb.input_context_pointer().iova())? {
            Ok(input) => input,
            Err(code) => return invalid(code),
        };
        let Some(output) = output_context(&*self.memory, self.context_base, id)? else {
            return invalid(CompletionCode::ParameterError);
        };
        let address = if blocking {
            0
        } else {
            match self.set_address(id, &input) {
                SetAddress::Address(address) => address,
                SetAddress::Wait => return Ok(Outcome::Retry(self.now + MICROFRAME)),
                SetAddress::Failed(code) => return invalid(code),
            }
        };
        let state = if blocking {
            SlotState::Default
        } else {
            SlotState::Addressed
        };
        self.record_address(id, output, &input, address, state)?;
        invalid(CompletionCode::Success)
    }

    /// Reads the Input Context of an Address Device Command, and checks that
    /// it is valid (xHCI §6.2.2.1, §6.2.3.1): A0 and A1 are set, the port
    /// exists, only the Default Control Endpoint is valid, and that is a
    /// control endpoint with a ring cycle state of 1 and no streams.
    fn read_address_input(&self, at: Iova) -> Result<Result<AddressInput, CompletionCode>, Fault> {
        let input = InputContext::new(at, self.config.context_stride).ok_or(Fault(at.as_u64()))?;
        let control: InputControlContext = load(&*self.memory, input.input_control())?;
        let (add, drop) = (
            control.dword1.add_context_flags(),
            control.dword0.drop_context_flags(),
        );
        let index = |dci| EndpointId::new(dci).expect("a Device Context Index");
        let slot: SlotContext = load(&*self.memory, input.slot())?;
        let endpoint: EndpointContext = load(&*self.memory, input.endpoint(index(1)))?;
        let port = slot.dword1.root_hub_port_number();
        let valid = add.contains(index(0))
            && add.contains(index(1))
            && drop.into_bits() == 0
            && (1..=self.config.ports()).contains(&port)
            && slot.dword0.context_entries() == 1
            && endpoint.dword1.endpoint_type() == EndpointType::Control
            && endpoint.dword0.max_primary_streams() == 0
            && endpoint.tr_dequeue.dequeue_cycle_state()
            && usize::from(slot.dword2.interrupter_target().get()) < self.interrupters.len();
        Ok(if valid {
            Ok(AddressInput {
                slot,
                endpoint,
                port,
            })
        } else {
            Err(CompletionCode::ParameterError)
        })
    }

    /// Selects an address for the device of slot `id` and sends it a
    /// `SET_ADDRESS` request (xHCI §4.6.5): bmRequestType 0, wValue the
    /// address, wIndex and wLength 0, sent to address 0 or along the route.
    fn set_address(&mut self, id: u8, input: &AddressInput) -> SetAddress {
        let Some(address) = self.free_address(id) else {
            return SetAddress::Failed(CompletionCode::ResourceError);
        };
        let setup = SetupPacket::from_trb_parameter(u64::from_le_bytes([
            0,
            SET_ADDRESS,
            address,
            0,
            0,
            0,
            0,
            0,
        ]));
        let route = input.slot.dword0.route_string();
        match self
            .device_at(input.port, route)
            .map(|device| device.control(setup, &[]))
        {
            Some(Response::Data(_)) => SetAddress::Address(address),
            Some(Response::Nak) => SetAddress::Wait,
            _ => {
                // The slot stays in the Default state after a request that
                // failed (xHCI §4.6.5).
                if let Some(record) = self.slot_mut(id) {
                    record.state = SlotState::Default;
                }
                SetAddress::Failed(CompletionCode::UsbTransactionError)
            }
        }
    }

    /// Copies the Input Slot and Endpoint 0 Contexts to the Output Device
    /// Context at `output`, with the state and address the command sets, and
    /// records them (xHCI §4.6.5).
    fn record_address(
        &mut self,
        id: u8,
        output: Iova,
        input: &AddressInput,
        address: u8,
        state: SlotState,
    ) -> Result<(), Fault> {
        let device =
            DeviceContext::new(output, self.config.context_stride).ok_or(Fault(output.as_u64()))?;
        let (slot, endpoint) = (input.slot, input.endpoint);
        let out_slot = SlotContext {
            dword3: slot
                .dword3
                .with_slot_state(state.context().into())
                .with_usb_device_address(address),
            ..slot
        };
        store(&*self.memory, device.slot(), &out_slot)?;
        let out_endpoint = EndpointContext {
            dword0: endpoint
                .dword0
                .with_endpoint_state(EpState::Running.context().into()),
            ..endpoint
        };
        let first = EndpointId::new(1).expect("a Device Context Index");
        store(&*self.memory, device.endpoint(first), &out_endpoint)?;
        self.forget_lag(id, 1);
        let entry = Endpoint::new(
            EpState::Running,
            out_endpoint,
            endpoint.tr_dequeue.tr_dequeue_pointer().iova().as_u64(),
            endpoint.tr_dequeue.dequeue_cycle_state(),
        );
        if let Some(record) = self.slot_mut(id) {
            record.state = state;
            record.output = Some(output.as_u64());
            record.port = input.port;
            record.route = slot.dword0.route_string();
            record.address = address;
            record.interrupter = slot.dword2.interrupter_target().get();
            record.endpoints[0] = entry;
        }
        Ok(())
    }

    /// The lowest USB address no other slot uses, if there is one.
    fn free_address(&self, id: u8) -> Option<u8> {
        (1..=ADDRESSES).find(|address| {
            !self.slots.iter().enumerate().any(|(index, slot)| {
                usize::from(id) != index + 1 && slot.state.has_device() && slot.address == *address
            })
        })
    }

    /// The device on root hub port `port` along `route`, if there is one: the
    /// route string names the port to take on each hub below the root, the
    /// first hub's in the lowest four bits (xHCI §8.9).
    pub(super) fn device_at(
        &mut self,
        port: u8,
        route: u32,
    ) -> Option<&mut dyn crate::sim::Device> {
        let mut device: &mut dyn crate::sim::Device = self.port(port)?.device_mut()?;
        let mut route = route;
        while route != 0 {
            let hub_port = u8::try_from(route % 16).expect("a nibble");
            device = device.downstream(hub_port)?;
            route /= 16;
        }
        Some(device)
    }

    /// Configure Endpoint (xHCI §4.6.6).
    fn configure_endpoint(
        &mut self,
        trb: ConfigureEndpointCommandTrb,
    ) -> Result<Completion, Fault> {
        let id = trb.slot_id();
        let done = |code| Ok::<_, Fault>(Completion::new(code, id));
        if let Err(code) = self.check_slot(id, |state| {
            matches!(state, SlotState::Addressed | SlotState::Configured)
        }) {
            return done(code);
        }
        if trb.deconfigure() {
            self.deconfigure(id)?;
            return done(CompletionCode::Success);
        }
        let configuration = match self.read_configuration(id, trb.input_context_pointer().iova())? {
            Ok(configuration) => configuration,
            Err(code) => return done(code),
        };
        if let Some(code) = self.check_resources(id, &configuration) {
            return done(code);
        }
        self.apply_configuration(id, &configuration)?;
        done(CompletionCode::Success)
    }

    /// Reads the Input Context of a Configure Endpoint Command and checks it
    /// is valid: A1 is clear, and an endpoint to add lies within Context
    /// Entries (xHCI §4.6.6).
    fn read_configuration(
        &self,
        id: u8,
        at: Iova,
    ) -> Result<Result<Configuration, CompletionCode>, Fault> {
        let input = InputContext::new(at, self.config.context_stride).ok_or(Fault(at.as_u64()))?;
        let control: InputControlContext = load(&*self.memory, input.input_control())?;
        let (add, drop) = (
            control.dword1.add_context_flags(),
            control.dword0.drop_context_flags(),
        );
        let index = |dci: u8| EndpointId::new(dci).expect("a Device Context Index");
        let slot: SlotContext = load(&*self.memory, input.slot())?;
        let has_slot = add.contains(index(0));
        let entries = if has_slot {
            slot.dword0.context_entries()
        } else {
            self.highest_enabled(id)
        };
        let adds: Vec<u8> = (2..=31).filter(|&dci| add.contains(index(dci))).collect();
        if add.contains(index(1)) || adds.iter().any(|&dci| dci > entries) {
            return Ok(Err(CompletionCode::ParameterError));
        }
        let mut endpoints = Vec::new();
        for dci in adds {
            let context: EndpointContext = load(&*self.memory, input.endpoint(index(dci)))?;
            endpoints.push((dci, context));
        }
        Ok(Ok(Configuration {
            slot,
            has_slot,
            endpoints,
            drops: (2..=31).filter(|&dci| drop.contains(index(dci))).collect(),
        }))
    }

    /// Whether the resources and the bandwidth the command needs are available:
    /// the endpoints dropped are freed first, then the ones added are charged
    /// (xHCI §4.6.6). Returns the error code if they are not.
    fn check_resources(&mut self, id: u8, configuration: &Configuration) -> Option<CompletionCode> {
        let mut resources = i64::from(self.resources_used());
        let mut bandwidth = i64::from(self.bandwidth_used());
        let current = |controller: &Self, dci: u8| {
            controller
                .slot(id)
                .and_then(|slot| slot.endpoints.get(usize::from(dci) - 1))
                .filter(|endpoint| endpoint.state != EpState::Disabled)
                .cloned()
        };
        for &dci in &configuration.drops {
            if let Some(endpoint) = current(self, dci) {
                resources -= 1;
                bandwidth -= i64::from(periodic_cost(&endpoint.context));
            }
        }
        for (dci, context) in &configuration.endpoints {
            if let Some(endpoint) = current(self, *dci)
                && !configuration.drops.contains(dci)
            {
                // The endpoint is added without dropping its current resources:
                // undefined (xHCI §4.6.6).
                self.violate(Violation::AddWithoutDrop {
                    slot: id,
                    dci: *dci,
                });
                resources -= 1;
                bandwidth -= i64::from(periodic_cost(&endpoint.context));
            }
            resources += 1;
            bandwidth += i64::from(periodic_cost(context));
        }
        if resources > i64::from(self.config.resources) {
            Some(CompletionCode::ResourceError)
        } else if bandwidth > i64::from(self.config.bandwidth) {
            Some(CompletionCode::BandwidthError)
        } else {
            None
        }
    }

    /// Drops the endpoints a Configure Endpoint Command drops, enables the ones
    /// it adds, and updates the slot (xHCI §4.6.6).
    fn apply_configuration(&mut self, id: u8, configuration: &Configuration) -> Result<(), Fault> {
        for &dci in &configuration.drops {
            self.disable_endpoint(id, dci)?;
        }
        for (dci, endpoint) in &configuration.endpoints {
            let enabled = EndpointContext {
                dword0: endpoint
                    .dword0
                    .with_endpoint_state(EpState::Running.context().into()),
                ..*endpoint
            };
            if let Some(output) = self.output(id) {
                let index = EndpointId::new(*dci).expect("a Device Context Index");
                store(&*self.memory, output.endpoint(index), &enabled)?;
            }
            self.forget_lag(id, *dci);
            if let Some(record) = self.slot_mut(id) {
                record.endpoints[usize::from(*dci) - 1] = Endpoint::new(
                    EpState::Running,
                    enabled,
                    endpoint.tr_dequeue.tr_dequeue_pointer().iova().as_u64(),
                    endpoint.tr_dequeue.dequeue_cycle_state(),
                );
            }
        }
        // The slot is Configured if any endpoint besides Endpoint 0 is
        // enabled, and Addressed if none is (xHCI §4.6.6).
        let last = self.highest_enabled(id);
        let state = if last > 1 {
            SlotState::Configured
        } else {
            SlotState::Addressed
        };
        let input = configuration.slot;
        let hub = configuration.has_slot;
        self.update_slot(id, |output| SlotContext {
            dword0: if hub {
                input
                    .dword0
                    .with_route_string(output.dword0.route_string())
                    .with_speed(output.dword0.speed())
                    .with_context_entries(last)
            } else {
                output.dword0.with_context_entries(last)
            },
            dword1: if hub {
                output
                    .dword1
                    .with_number_of_ports(input.dword1.number_of_ports())
            } else {
                output.dword1
            },
            dword2: if hub {
                output
                    .dword2
                    .with_tt_think_time(input.dword2.tt_think_time())
            } else {
                output.dword2
            },
            dword3: output.dword3.with_slot_state(state.context().into()),
            ..output
        })?;
        if let Some(record) = self.slot_mut(id) {
            record.state = state;
        }
        Ok(())
    }

    /// Drops every endpoint but the Default Control Endpoint and returns the
    /// slot to Addressed (xHCI §4.6.6, Deconfigure).
    fn deconfigure(&mut self, id: u8) -> Result<(), Fault> {
        for dci in 2..=31 {
            self.disable_endpoint(id, dci)?;
        }
        self.update_slot(id, |slot| SlotContext {
            dword0: slot.dword0.with_context_entries(1),
            dword3: slot
                .dword3
                .with_slot_state(SlotState::Addressed.context().into()),
            ..slot
        })?;
        if let Some(slot) = self.slot_mut(id) {
            slot.state = SlotState::Addressed;
        }
        Ok(())
    }

    /// Disables endpoint `dci` of slot `id`, in the controller and in the
    /// Output Endpoint Context, if it is enabled.
    fn disable_endpoint(&mut self, id: u8, dci: u8) -> Result<(), Fault> {
        let enabled = self
            .slot(id)
            .and_then(|slot| slot.endpoints.get(usize::from(dci) - 1))
            .is_some_and(|endpoint| endpoint.state != EpState::Disabled);
        if !enabled {
            return Ok(());
        }
        if let Some(slot) = self.slot_mut(id) {
            slot.endpoints[usize::from(dci) - 1] = Endpoint::disabled();
        }
        self.write_endpoint_state(id, dci)
    }

    /// The Device Context Index of the last endpoint of slot `id` that is
    /// enabled, at least 1.
    fn highest_enabled(&self, id: u8) -> u8 {
        self.slot(id)
            .and_then(|slot| {
                slot.endpoints
                    .iter()
                    .rposition(|endpoint| endpoint.state != EpState::Disabled)
            })
            .map_or(1, |index| {
                u8::try_from(index + 1).expect("a Device Context Index")
            })
    }

    /// Endpoints enabled in all slots: the resources in use.
    fn resources_used(&self) -> u32 {
        self.slots
            .iter()
            .flat_map(|slot| slot.endpoints.iter())
            .filter(|endpoint| endpoint.state != EpState::Disabled)
            .count()
            .try_into()
            .expect("a count of endpoints")
    }

    /// Bandwidth the enabled periodic endpoints hold.
    fn bandwidth_used(&self) -> u32 {
        self.slots
            .iter()
            .flat_map(|slot| slot.endpoints.iter())
            .filter(|endpoint| endpoint.state != EpState::Disabled)
            .map(|endpoint| periodic_cost(&endpoint.context))
            .sum()
    }

    /// Evaluate Context (xHCI §4.6.7).
    fn evaluate_context(&mut self, trb: EvaluateContextCommandTrb) -> Result<Completion, Fault> {
        let id = trb.slot_id();
        let done = |code| Ok::<_, Fault>(Completion::new(code, id));
        if let Err(code) = self.check_slot(id, SlotState::has_device) {
            return done(code);
        }
        let stride = self.config.context_stride;
        let input_at = trb.input_context_pointer().iova();
        let input = InputContext::new(input_at, stride).ok_or(Fault(input_at.as_u64()))?;
        let control: InputControlContext = load(&*self.memory, input.input_control())?;
        let (add, drop) = (
            control.dword1.add_context_flags(),
            control.dword0.drop_context_flags(),
        );
        let index = |dci: u8| EndpointId::new(dci).expect("a Device Context Index");
        let slot: SlotContext = load(&*self.memory, input.slot())?;
        let target = usize::from(slot.dword2.interrupter_target().get());
        // The Drop flags are clear, and an interrupter target is in range.
        if drop.into_bits() != 0 || (add.contains(index(0)) && target >= self.interrupters.len()) {
            return done(CompletionCode::ParameterError);
        }
        if add.contains(index(0)) {
            self.update_slot(id, |output| SlotContext {
                dword1: output
                    .dword1
                    .with_max_exit_latency(slot.dword1.max_exit_latency()),
                dword2: output
                    .dword2
                    .with_interrupter_target(slot.dword2.interrupter_target()),
                ..output
            })?;
            if let Some(record) = self.slot_mut(id) {
                record.interrupter = slot.dword2.interrupter_target().get();
            }
        }
        if add.contains(index(1)) {
            let endpoint: EndpointContext = load(&*self.memory, input.endpoint(index(1)))?;
            let size = endpoint.dword1.max_packet_size();
            self.update_endpoint(id, 1, |output| EndpointContext {
                dword1: output.dword1.with_max_packet_size(size),
                ..output
            })?;
            if let Some(record) = self.slot_mut(id) {
                let ep0 = &mut record.endpoints[0];
                ep0.context.dword1 = ep0.context.dword1.with_max_packet_size(size);
            }
        }
        done(CompletionCode::Success)
    }

    /// Reset Endpoint (xHCI §4.6.8).
    fn reset_endpoint(&mut self, trb: ResetEndpointCommandTrb) -> Result<Completion, Fault> {
        let id = trb.slot_id();
        let dci = trb.endpoint_id().get();
        let done = |code| Ok::<_, Fault>(Completion::new(code, id));
        if let Err(code) = self.check_slot(id, SlotState::has_device) {
            return done(code);
        }
        let halted = self
            .slot(id)
            .and_then(|slot| slot.endpoints.get(usize::from(dci).checked_sub(1)?))
            .is_some_and(|endpoint| endpoint.state == EpState::Halted);
        if !halted {
            return done(CompletionCode::ContextStateError);
        }
        if let Some(endpoint) = self.slot_mut(id).and_then(|slot| slot.endpoint(dci)) {
            endpoint.state = EpState::Stopped;
            // The Error Count is reloaded, and with TSP clear the TRBs read
            // ahead are forgotten (xHCI §4.6.8).
            endpoint.errors = endpoint.context.dword1.error_count();
            if !trb.transfer_state_preserve() {
                endpoint.cache.clear();
            }
        }
        self.write_endpoint_state(id, dci)?;
        done(CompletionCode::Success)
    }

    /// Stop Endpoint (xHCI §4.6.9).
    fn stop_endpoint(&mut self, trb: StopEndpointCommandTrb) -> Result<Completion, Fault> {
        let id = trb.slot_id();
        let dci = trb.endpoint_id().get();
        let done = |code| Ok::<_, Fault>(Completion::new(code, id));
        if let Err(code) = self.check_slot(id, SlotState::has_device) {
            return done(code);
        }
        let running = self
            .slot(id)
            .and_then(|slot| slot.endpoints.get(usize::from(dci).checked_sub(1)?))
            .is_some_and(|endpoint| endpoint.state == EpState::Running);
        if !running {
            return done(CompletionCode::ContextStateError);
        }
        // The TD in progress reports where it stopped, and a ring stopped
        // between TDs forces a Stopped event (xHCI §4.6.9, Table 4-2).
        self.stop_transfer(id, dci);
        // The final Dequeue Pointer and the cycle state go to the Output
        // Endpoint Context before the completion event.
        if let Some(record) = self.slot_mut(id).and_then(|slot| slot.endpoint(dci)) {
            record.state = EpState::Stopped;
        }
        self.write_dequeue(id, dci)?;
        self.write_endpoint_state(id, dci)?;
        done(CompletionCode::Success)
    }

    /// Writes the Dequeue Pointer and the cycle state of slot `id`'s endpoint
    /// `dci` to its Output Endpoint Context.
    pub(super) fn write_dequeue(&self, id: u8, dci: u8) -> Result<(), Fault> {
        let Some(endpoint) = self
            .slot(id)
            .and_then(|slot| slot.endpoints.get(usize::from(dci).checked_sub(1)?))
            .cloned()
        else {
            return Ok(());
        };
        self.update_endpoint(id, dci, |output| EndpointContext {
            tr_dequeue: TrDequeuePointer::new()
                .with_dequeue_cycle_state(endpoint.cycle)
                .with_tr_dequeue_pointer(
                    Ptr16::new(Iova::new(endpoint.dequeue)).expect("a TRB address"),
                ),
            ..output
        })
    }

    /// Set TR Dequeue Pointer (xHCI §4.6.10).
    fn set_tr_dequeue_pointer(
        &mut self,
        trb: SetTrDequeuePointerCommandTrb,
    ) -> Result<Completion, Fault> {
        let id = trb.slot_id();
        let dci = trb.endpoint_id().get();
        let done = |code| Ok::<_, Fault>(Completion::new(code, id));
        if let Err(code) = self.check_slot(id, SlotState::has_device) {
            return done(code);
        }
        let Some(endpoint) = self
            .slot(id)
            .and_then(|slot| slot.endpoints.get(usize::from(dci).checked_sub(1)?))
            .cloned()
            .filter(|endpoint| matches!(endpoint.state, EpState::Stopped | EpState::Error))
        else {
            return done(CompletionCode::ContextStateError);
        };
        // Streams are not implemented: a Stream ID is wrong when the endpoint
        // has none, and so is the lack of one when it has (xHCI §4.6.10).
        let streams = endpoint.context.dword0.max_primary_streams();
        if (trb.stream_id() != 0) != (streams != 0) {
            return done(CompletionCode::TrbError);
        }
        if let Some(record) = self.slot_mut(id).and_then(|slot| slot.endpoint(dci)) {
            record.dequeue = trb.new_tr_dequeue_pointer().iova().as_u64();
            record.cycle = trb.dequeue_cycle_state();
            record.clear_transfer();
            // An endpoint in the Error state is recovered by this command,
            // which leaves it Stopped (xHCI §4.8.3).
            record.state = EpState::Stopped;
        }
        self.write_dequeue(id, dci)?;
        self.write_endpoint_state(id, dci)?;
        done(CompletionCode::Success)
    }

    /// Reset Device (xHCI §4.6.11).
    fn reset_device(&mut self, trb: ResetDeviceCommandTrb) -> Result<Completion, Fault> {
        let id = trb.slot_id();
        let done = |code| Ok::<_, Fault>(Completion::new(code, id));
        if let Err(code) = self.check_slot(id, |state| {
            matches!(state, SlotState::Addressed | SlotState::Configured)
        }) {
            return done(code);
        }
        for dci in 2..=31 {
            self.disable_endpoint(id, dci)?;
        }
        // The Default Control Endpoint keeps its packet size, type, error
        // count, ring position and average TRB length, runs, and has every
        // other field clear (xHCI §6.2.3.7).
        let kept = self
            .slot(id)
            .map(|slot| slot.endpoints[0].clone())
            .filter(|endpoint| endpoint.state != EpState::Disabled);
        if let Some(kept) = kept {
            let reset = EndpointContext {
                dword0: EndpointContext::new_zeroed()
                    .dword0
                    .with_endpoint_state(EpState::Running.context().into()),
                dword1: EndpointContext::new_zeroed()
                    .dword1
                    .with_max_packet_size(kept.context.dword1.max_packet_size())
                    .with_endpoint_type(kept.context.dword1.endpoint_type())
                    .with_error_count(kept.context.dword1.error_count()),
                tr_dequeue: TrDequeuePointer::new()
                    .with_dequeue_cycle_state(kept.cycle)
                    .with_tr_dequeue_pointer(
                        Ptr16::new(Iova::new(kept.dequeue)).expect("a TRB address"),
                    ),
                dword4: EndpointContext::new_zeroed()
                    .dword4
                    .with_average_trb_length(kept.context.dword4.average_trb_length()),
                ..kept.context
            };
            self.update_endpoint(id, 1, |_| reset)?;
            self.forget_lag(id, 1);
            if let Some(record) = self.slot_mut(id).and_then(|slot| slot.endpoint(1)) {
                record.state = EpState::Running;
                record.context = reset;
            }
        }
        self.update_slot(id, |slot| SlotContext {
            dword0: slot.dword0.with_context_entries(1),
            dword3: slot
                .dword3
                .with_slot_state(SlotState::Default.context().into())
                .with_usb_device_address(0),
            ..slot
        })?;
        if let Some(slot) = self.slot_mut(id) {
            slot.state = SlotState::Default;
            slot.address = 0;
        }
        done(CompletionCode::Success)
    }
}

/// Bandwidth a periodic endpoint reserves: its packet size times its bursts
/// (xHCI §4.14.2, reduced to a figure). Others reserve none.
fn periodic_cost(context: &EndpointContext) -> u32 {
    match context.dword1.endpoint_type() {
        EndpointType::IsochIn
        | EndpointType::IsochOut
        | EndpointType::InterruptIn
        | EndpointType::InterruptOut => {
            u32::from(context.dword1.max_packet_size())
                * (u32::from(context.dword1.max_burst_size()) + 1)
        }
        _ => 0,
    }
}

/// Bytes in a TRB.
const TRB: u64 = 16;

/// Endpoints a slot has.
const _: () = assert!(DCIS == 31);

#[cfg(test)]
mod tests;
