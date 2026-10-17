//! The controller: its registers, its run state and its clock.
//!
//! Every register is decoded from an offset, as a driver reaches it, and has
//! the access and side effects the specification gives it. The 64-bit
//! registers are reached as two Dwords or as one Qword; what a write of one
//! does, it does with the half or the whole it was given.
//!
//! The controller's work is done as time passes. [`SimHc::advance`] moves the
//! clock a microframe at a time, or less, and after each step does whatever has
//! fallen due.

mod command;
mod state;
mod transfer;

use alloc::{boxed::Box, vec::Vec};
use std::sync::{Arc, Mutex, MutexGuard};

use super::{
    MICROFRAME, Nanos,
    config::SimConfig,
    device::Device,
    events::{Fault, Written},
    image::{self, StatusImage},
    interrupter::Interrupter,
    map::{self, Half, InterrupterRegister, Part, PortRegister, Register, high, low, merge},
    mmio::{Mmio, Width},
    port::{AttachError, Port},
    signal::{Delivery, Msi, Signals},
    slot::{EpState, Lag, Slot},
};
use crate::{
    iova::TestMemory,
    layout::{
        CommandCompletionEventTrb, CommandRingControlWrite, CompletionCode, Config, Doorbell,
        PortStatusChangeEventTrb, TransferEventTrb, Trb, TrbView, UsbCommand, UsbStatusClear,
    },
};

/// A rule software must keep that the simulator cannot enforce, broken (xHCI
/// says the behaviour is then undefined).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Violation {
    /// A register was accessed at an offset not aligned to the access.
    Misaligned {
        /// The offset into the BAR.
        offset: u64,
    },
    /// A register was written with a byte or a Word, where software is to read
    /// and modify a whole Dword (xHCI §5.5).
    Partial {
        /// The offset into the BAR.
        offset: u64,
    },
    /// A Qword was written to registers that are not one 64-bit register.
    QwordToDwords {
        /// The offset into the BAR.
        offset: u64,
    },
    /// A register other than USBSTS or a runtime register was written while
    /// the controller was not ready (xHCI Table 5-21, CNR).
    NotReady {
        /// The offset into the BAR.
        offset: u64,
    },
    /// An operational or runtime register was written during a host
    /// controller reset (xHCI Table 5-20, HCRST).
    DuringReset {
        /// The offset into the BAR.
        offset: u64,
    },
    /// Host controller reset was asserted while the controller ran (xHCI
    /// Table 5-20, HCRST).
    ResetWhileRunning,
    /// Run/Stop was set before the controller halted (xHCI Table 5-20, R/S).
    RunBeforeHalted,
    /// The number of device slots enabled was changed while the controller ran
    /// (xHCI Table 5-26, `MaxSlotsEn`).
    SlotsWhileRunning,
    /// A port register was written while the controller was halted (xHCI
    /// §5.4.8).
    PortWhileHalted {
        /// The port.
        port: u8,
    },
    /// ERSTBA of the Primary Interrupter was written while the controller ran
    /// (xHCI Table 5-41).
    TableWhileRunning,
    /// ERDP was written with the value it was written with before, unless the
    /// ring went from full to empty (xHCI §5.5.2.3.3).
    DequeueRepeated {
        /// The interrupter.
        interrupter: u16,
    },
    /// The Host Controller doorbell was rung after Command Stop or Command
    /// Abort and before the ring stopped (xHCI §5.4.5).
    DoorbellBeforeStopped,
    /// An endpoint that is not disabled was added without being dropped (xHCI
    /// §4.6.6).
    AddWithoutDrop {
        /// The slot.
        slot: u8,
        /// The Device Context Index.
        dci: u8,
    },
    /// A doorbell was rung for a slot or an endpoint that is disabled (xHCI
    /// §5.6).
    DoorbellDisabled {
        /// The doorbell.
        slot: u8,
        /// Its DB Target.
        target: u8,
    },
    /// The controller could not reach the memory software gave it: an Event
    /// Ring or its table. It sets HSE and halts (xHCI Table 5-21).
    Unreachable {
        /// The address of the access.
        at: u64,
    },
}

/// A doorbell, rung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ring {
    /// The doorbell's index: 0 for the command ring, a slot otherwise.
    pub(crate) index: u8,
    /// What was written to it.
    pub(crate) value: Doorbell,
}

/// How software asked the command ring to stop (xHCI §5.4.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StopRequest {
    /// Command Stop: after the command in progress.
    Stop,
    /// Command Abort: the command in progress is abandoned.
    Abort,
}

/// The controller's registers and run state.
pub(crate) struct SimHc {
    /// What the controller is like.
    config: Arc<SimConfig>,
    /// Everything that changes.
    state: Mutex<State>,
}

/// What the Command Ring Control Register holds (xHCI §5.4.5), and the
/// Command Ring the controller walks.
#[derive(Clone, Copy, Debug, Default)]
struct CommandRingRegister {
    /// RCS and the pointer, as software last wrote them.
    written: u64,
    /// Whether CRCR was written since the ring stopped, so that the ring
    /// restarts where it says (xHCI §4.6.1.1).
    dirty: bool,
    /// Whether the command ring runs.
    run: CommandRun,
    /// A stop or abort asked for and not yet carried out.
    stop: Option<StopRequest>,
    /// The Command Ring Dequeue Pointer: the TRB being executed, or the next
    /// to execute.
    dequeue: u64,
    /// The Consumer Cycle State for the TRB at the Dequeue Pointer.
    cycle: bool,
    /// The command in execution.
    executing: Option<command::Executing>,
}

/// Whether the Command Ring runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CommandRun {
    /// It is stopped: CRR reads 0.
    #[default]
    Stopped,
    /// It runs: CRR reads 1 (xHCI Table 5-24).
    Running,
    /// It ran when Run/Stop was cleared, and goes on executing the commands it
    /// has until it is empty or the controller halts (xHCI §5.4.1.1), though
    /// CRR reads 0 (Table 5-24).
    Draining,
}

/// A reset in progress.
#[derive(Clone, Copy, Debug)]
struct Resetting {
    /// Whether ports are reset too.
    full: bool,
    /// When it ends.
    ends: Nanos,
}

/// Run/Stop cleared, and the controller not halted yet: it completes the
/// commands and TDs it has, then halts (xHCI §5.4.1.1).
#[derive(Clone, Copy, Debug)]
struct Halting {
    /// The earliest it halts: once what is in its pipeline is done.
    earliest: Nanos,
    /// The latest it halts, whatever work it still has (xHCI §5.4.1).
    latest: Nanos,
}

/// A save or a restore of the controller's state in progress.
#[derive(Clone, Copy, Debug)]
struct Saving {
    /// Whether the state is being restored rather than saved.
    restoring: bool,
    /// When it ends.
    ends: Nanos,
}

/// The controller's changing state.
struct State {
    /// What the controller is like.
    config: Arc<SimConfig>,
    /// The virtual clock.
    now: Nanos,
    /// Time since the last microframe boundary while the controller ran.
    microframe_rest: Nanos,
    /// MFINDEX.
    microframe: u16,
    /// USBCMD, as software wrote it.
    command: UsbCommand,
    /// USBSTS.
    status: StatusImage,
    /// Run/Stop cleared and the controller not halted yet.
    halting: Option<Halting>,
    /// A host controller reset in progress.
    resetting: Option<Resetting>,
    /// A save or restore in progress.
    saving: Option<Saving>,
    /// When the controller is ready after power was applied.
    ready_at: Option<Nanos>,
    /// CONFIG.
    configuration: Config,
    /// DNCTRL.
    notification: u32,
    /// DCBAAP.
    context_base: u64,
    /// CRCR.
    command_ring: CommandRingRegister,
    /// Guest memory.
    memory: Arc<TestMemory>,
    /// The interrupters.
    interrupters: Vec<Interrupter>,
    /// How interrupts reach the host.
    signals: Signals,
    /// The root hub ports.
    ports: Vec<Port>,
    /// The Device Slots, numbered from 1 as the index plus one.
    slots: Vec<Slot>,
    /// The endpoints, as slot and Device Context Index, whose state changed
    /// without a command and has not reached the Output Endpoint Context yet,
    /// and when it is to (xHCI §4.8.3).
    lags: Vec<(u8, u8, Lag)>,
    /// The doorbells rung, in order, for a test to look at.
    rung: Vec<Ring>,
    /// Rules software broke.
    violations: Vec<Violation>,
    /// Whether the next forced Stop transfer event is withheld for a test.
    withhold_stop: bool,
    /// A Stop transfer event withheld while its command completed normally.
    withheld_stop: Option<(u16, Trb)>,
    /// The next command event with this code is withheld for a test.
    withhold_command: Option<CompletionCode>,
    /// A withheld command event whose hardware effects already happened.
    withheld_command: Option<(u16, Trb)>,
}

impl SimHc {
    /// A controller as power-on leaves it: halted, and not ready for
    /// [`SimConfig::power_on`], with nothing attached, reaching guest memory
    /// as `memory`.
    pub(crate) fn new(config: SimConfig, memory: Arc<TestMemory>) -> Self {
        let config = Arc::new(config);
        let state = State::new(Arc::clone(&config), memory);
        Self {
            config,
            state: Mutex::new(state),
        }
    }

    /// What the controller is like.
    pub(crate) fn config(&self) -> &SimConfig {
        &self.config
    }

    /// The virtual time.
    pub(crate) fn now(&self) -> Nanos {
        self.lock().now
    }

    /// Moves the clock forward to the next moment the controller does
    /// something, or by `limit` if that comes first, doing what falls due:
    /// one step of [`Self::advance`], after which a host can look at what the
    /// controller wrote before time goes on.
    pub(crate) fn step(&self, limit: Nanos) {
        let mut state = self.lock();
        let target = state.now + limit;
        let boundary = (state.now / MICROFRAME + 1) * MICROFRAME;
        let next = state
            .next_deadline()
            .map_or(boundary, |due| due.min(boundary));
        state.run_to(next.min(target));
    }

    /// Moves the clock forward by `nanos`, doing what falls due on the way and
    /// at the end.
    pub(crate) fn advance(&self, nanos: Nanos) {
        let mut state = self.lock();
        let target = state.now + nanos;
        loop {
            let boundary = (state.now / MICROFRAME + 1) * MICROFRAME;
            let next = state
                .next_deadline()
                .map_or(boundary, |due| due.min(boundary));
            state.run_to(next.min(target));
            if state.now >= target {
                return;
            }
        }
    }

    /// Attaches `device` to port `port`, numbered from 1.
    ///
    /// # Errors
    ///
    /// [`AttachError`] if the port is taken or does not carry the device's
    /// speed. A port that does not exist is [`AttachError::Speed`].
    pub(crate) fn attach(&self, port: u8, device: Box<dyn Device>) -> Result<(), AttachError> {
        self.with(|state| state.port(port).ok_or(AttachError::Speed)?.attach(device))
    }

    /// Detaches the device from port `port`, if there is one.
    pub(crate) fn detach(&self, port: u8) -> Option<Box<dyn Device>> {
        self.with(|state| state.port(port)?.detach())
    }

    /// The rules software has broken so far.
    pub(crate) fn violations(&self) -> Vec<Violation> {
        self.lock().violations.clone()
    }

    /// CRCR as software wrote it: the command ring pointer and RCS, which the
    /// register reads back as zero.
    pub(crate) fn written_command_ring(&self) -> u64 {
        self.lock().command_ring.written
    }

    /// DCBAAP as software wrote it.
    pub(crate) fn device_context_base(&self) -> u64 {
        self.lock().context_base
    }

    /// Takes the doorbells rung since this was last called.
    pub(crate) fn take_rung(&self) -> Vec<Ring> {
        core::mem::take(&mut self.lock().rung)
    }

    /// Withholds the next Stop transfer event while allowing its command
    /// completion through, modelling a delayed or missing event.
    pub(crate) fn withhold_next_stop_event(&self) {
        self.lock().withhold_stop = true;
    }

    /// Takes the withheld event and its target interrupter, so a test can
    /// post it later or leave it missing.
    pub(crate) fn take_withheld_stop_event(&self) -> Option<(u16, Trb)> {
        self.lock().withheld_stop.take()
    }

    /// Withholds the next command event with `code`, preserving its effects.
    pub(crate) fn withhold_next_command_completion(&self, code: CompletionCode) {
        self.lock().withhold_command = Some(code);
    }

    /// Takes a withheld command event so a test can delay or alter its report.
    pub(crate) fn take_withheld_command_completion(&self) -> Option<(u16, Trb)> {
        self.lock().withheld_command.take()
    }

    /// Fails the controller as a serious error would (xHCI Table 5-21, HSE):
    /// HSE is set and Run/Stop is cleared by the controller.
    pub(crate) fn inject_host_system_error(&self) {
        self.with(|state| {
            state.status.set_host_system_error(true);
            state.stop_running();
        });
    }

    /// Fails the controller as an internal error would (xHCI Table 5-21,
    /// HCE): HCE is set and the controller halts.
    pub(crate) fn inject_internal_error(&self) {
        self.with(|state| {
            state.status.set_host_controller_error(true);
            state.stop_running();
        });
    }

    /// Posts `event` to interrupter `interrupter`'s Event Ring as if the
    /// controller had a reason to; `interrupts` if it is a Non-blocking Event.
    pub(crate) fn inject_event(&self, interrupter: u16, event: Trb, interrupts: bool) {
        self.with(|state| state.post(interrupter, event, interrupts));
    }

    /// Signals an earlier Non-blocking Event after its DMA write has already
    /// been consumed, modelling an interrupt delayed behind the event ring.
    pub(crate) fn inject_delayed_interrupt(&self, interrupter: u16) {
        self.with(|state| {
            if let Some(interrupter) = state.interrupters.get_mut(usize::from(interrupter)) {
                interrupter.written(&Written {
                    interrupts: true,
                    ..Written::default()
                });
            }
        });
    }

    /// Events posted to interrupter `interrupter` that wait for room on its
    /// ring or for the controller to run.
    pub(crate) fn events_waiting(&self, interrupter: u16) -> usize {
        self.lock()
            .interrupters
            .get(usize::from(interrupter))
            .map_or(0, |interrupter| interrupter.ring_ref().queued())
    }

    /// Whether interrupter `interrupter`'s Event Ring was full and the
    /// controller waits for room, with the Transfer and Command Rings stopped.
    pub(crate) fn event_ring_full(&self, interrupter: u16) -> bool {
        self.lock()
            .interrupters
            .get(usize::from(interrupter))
            .is_some_and(|interrupter| interrupter.ring_ref().waiting_for_room())
    }

    /// Enables the `INTx` pin and no message mechanism, as a function starts.
    pub(crate) fn use_pin(&self) {
        self.with(|state| state.signals.use_pin());
    }

    /// Enables MSI as `msi` says.
    pub(crate) fn use_msi(&self, msi: Msi) {
        self.with(|state| state.signals.use_msi(msi));
    }

    /// Enables MSI-X, whose entries are masked as a reset leaves them.
    pub(crate) fn use_msix(&self) {
        self.with(|state| state.signals.use_msix());
    }

    /// Writes the message address and data of MSI-X table entry `index`.
    pub(crate) fn set_msix_entry(&self, index: u16, address: u64, data: u32) {
        self.with(|state| state.signals.set_entry(index, address, data));
    }

    /// Writes the Mask Bit of MSI-X table entry `index`.
    pub(crate) fn mask_msix_entry(&self, index: u16, masked: bool) {
        self.with(|state| state.signals.mask_entry(index, masked));
    }

    /// Writes the MSI-X Function Mask.
    pub(crate) fn mask_msix_function(&self, masked: bool) {
        self.with(|state| state.signals.mask_function(masked));
    }

    /// Writes the Mask Bit of MSI vector `vector`.
    pub(crate) fn mask_msi_vector(&self, vector: u16, masked: bool) {
        self.with(|state| state.signals.mask_vector(vector, masked));
    }

    /// Whether vector `vector` has its Pending Bit set: a message was held
    /// back.
    pub(crate) fn vector_pending(&self, vector: u16) -> bool {
        self.lock().signals.is_pending(vector)
    }

    /// Takes what reached the host since this was last called.
    pub(crate) fn take_deliveries(&self) -> Vec<Delivery> {
        self.lock().signals.take()
    }

    /// Forces the state of slot `slot`'s endpoint `dci`, as an error the
    /// controller found on the bus would.
    pub(crate) fn inject_endpoint_state(&self, slot: u8, dci: u8, state: EpState) {
        self.with(|controller| {
            if let Some(endpoint) = controller
                .slot_mut(slot)
                .and_then(|slot| slot.endpoint(dci))
            {
                endpoint.state = state;
            }
            if let Err(Fault(at)) = controller.write_endpoint_state(slot, dci) {
                controller.fail(at);
            }
        });
    }

    /// Runs `change` on the state, and lets the controller react to it.
    fn with<R>(&self, change: impl FnOnce(&mut State) -> R) -> R {
        let mut state = self.lock();
        let result = change(&mut state);
        state.react();
        result
    }

    /// Locks the state.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("the simulated controller's lock")
    }
}

impl Mmio for SimHc {
    fn read(&self, offset: u64, width: Width) -> u64 {
        self.lock().read(offset, width)
    }

    fn write(&self, offset: u64, width: Width, value: u64) {
        self.with(|state| state.write(offset, width, value));
    }
}

impl State {
    /// A controller as power-on leaves it.
    fn new(config: Arc<SimConfig>, memory: Arc<TestMemory>) -> Self {
        let ports = (1..=config.ports())
            .map(|port| Port::new(config.protocol(port).expect("a port the config has")))
            .collect();
        let interrupters = (0..config.max_interrupters)
            .map(|_| Interrupter::new())
            .collect();
        let signals = Signals::new(config.max_interrupters);
        let ready_at = (config.power_on > 0).then_some(config.power_on);
        Self {
            now: 0,
            microframe_rest: 0,
            microframe: 0,
            command: UsbCommand::new(),
            status: StatusImage::new()
                .with_halted(true)
                .with_not_ready(ready_at.is_some()),
            halting: None,
            resetting: None,
            saving: None,
            ready_at,
            configuration: Config::new(),
            notification: 0,
            context_base: 0,
            command_ring: CommandRingRegister::default(),
            slots: (0..config.max_slots).map(|_| Slot::new()).collect(),
            lags: Vec::new(),
            memory,
            interrupters,
            signals,
            ports,
            rung: Vec::new(),
            violations: Vec::new(),
            withhold_stop: false,
            withheld_stop: None,
            withhold_command: None,
            withheld_command: None,
            config,
        }
    }

    /// Port `number`, numbered from 1.
    fn port(&mut self, number: u8) -> Option<&mut Port> {
        let index = usize::from(number.checked_sub(1)?);
        self.ports.get_mut(index)
    }

    /// Records that software broke a rule.
    fn violate(&mut self, violation: Violation) {
        self.violations.push(violation);
    }

    /// When the next thing the controller does is due.
    fn next_deadline(&self) -> Option<Nanos> {
        [
            self.halting.map(|halting| halting.earliest),
            self.halting.map(|halting| halting.latest),
            self.next_lag(),
            self.resetting.map(|resetting| resetting.ends),
            self.saving.map(|saving| saving.ends),
            self.ready_at,
            self.command_ring.executing.map(|executing| executing.ends),
            self.next_service(),
        ]
        .into_iter()
        .chain(self.ports.iter().map(Port::next_deadline))
        .chain(
            self.interrupters
                .iter()
                .map(|interrupter| interrupter.deadline(self.now)),
        )
        .flatten()
        .filter(|due| *due > self.now)
        .min()
    }

    /// Moves the clock to `to`, counting microframes while the controller runs,
    /// and does what is due.
    fn run_to(&mut self, to: Nanos) {
        let elapsed = to - self.now;
        self.now = to;
        if self.command.run_stop() {
            let total = self.microframe_rest + elapsed;
            self.microframe_rest = total % MICROFRAME;
            // MFINDEX is 14 bits wide and wraps (xHCI Table 5-36).
            let frames = (u64::from(self.microframe) + total / MICROFRAME) % MICROFRAME_COUNT;
            self.microframe = u16::try_from(frames).expect("below 2^14");
        }
        self.settle();
    }

    /// Does what is due at `self.now`.
    fn settle(&mut self) {
        let now = self.now;
        if self.ready_at.is_some_and(|ready| ready <= now) {
            self.ready_at = None;
            self.status.set_not_ready(false);
        }
        if self
            .resetting
            .is_some_and(|resetting| resetting.ends <= now)
        {
            self.resetting = None;
            self.status.set_not_ready(false);
        }
        if let Some(saving) = self.saving.filter(|saving| saving.ends <= now) {
            self.saving = None;
            if saving.restoring {
                self.status.set_restore_state_status(false);
            } else {
                self.status.set_save_state_status(false);
            }
        }
        for port in &mut self.ports {
            port.advance(now);
        }
        self.react();
    }

    /// Does what follows from the state as it is, after anything that may have
    /// changed it: reports the ports' changes, writes the events that wait, and
    /// asserts the interrupts that are due.
    fn react(&mut self) {
        self.report_ports();
        self.step_commands();
        self.step_endpoints();
        self.write_events();
        self.write_lags();
        self.finish_halting();
        // Writing events may have halted the controller.
        self.report_ports();
        self.interrupt();
    }

    /// Sets PCD for a port change, and posts the Port Status Change Event a
    /// port is due (xHCI §4.19.2) on the Primary Event Ring.
    fn report_ports(&mut self) {
        let halted = self.status.halted();
        for (index, port) in self.ports.iter_mut().enumerate() {
            if port.take_changed() {
                self.status.set_port_change_detect(true);
            }
            port.refresh(halted);
            if port.take_event_due() {
                let number = u8::try_from(index + 1).expect("a port number");
                let event = PortStatusChangeEventTrb::typed()
                    .with_port_id(number)
                    .with_completion_code(CompletionCode::Success.into());
                if let Some(primary) = self.interrupters.first_mut() {
                    primary.ring().post(event.into_trb(), true, None);
                }
            }
        }
    }

    /// Posts `event` to interrupter `interrupter`'s Event Ring; `interrupts`
    /// if it is a Non-blocking Event.
    fn post(&mut self, interrupter: u16, event: Trb, interrupts: bool) {
        self.post_explaining(interrupter, event, interrupts, None);
    }

    /// Posts `event` as [`Self::post`] does, as the event that explains the
    /// change of state of endpoint `explains`, as slot and Device Context
    /// Index, if one is named.
    fn post_explaining(
        &mut self,
        interrupter: u16,
        event: Trb,
        interrupts: bool,
        explains: Option<(u8, u8)>,
    ) {
        if self.withhold_command.is_some_and(|code| {
            event
                .view::<CommandCompletionEventTrb>()
                .is_some_and(|event| event.completion_code().known() == Some(code))
        }) {
            self.withhold_command = None;
            self.withheld_command = Some((interrupter, event));
            return;
        }
        if self.withhold_stop
            && event.view::<TransferEventTrb>().is_some_and(|event| {
                matches!(
                    event.completion_code().known(),
                    Some(
                        CompletionCode::Stopped
                            | CompletionCode::StoppedLengthInvalid
                            | CompletionCode::StoppedShortPacket
                    )
                )
            })
        {
            self.withhold_stop = false;
            self.withheld_stop = Some((interrupter, event));
            return;
        }
        if let Some(interrupter) = self.interrupters.get_mut(usize::from(interrupter)) {
            interrupter.ring().post(event, interrupts, explains);
        }
    }

    /// Writes the events that wait on each Event Ring, as long as the
    /// controller is not halted (xHCI §4.9.4, Figure 4-12).
    fn write_events(&mut self) {
        if self.status.halted() {
            return;
        }
        let memory = Arc::clone(&self.memory);
        let mut explained = Vec::new();
        for interrupter in &mut self.interrupters {
            if interrupter.ring_ref().queued() == 0 {
                continue;
            }
            let (size, dequeue) = (interrupter.segments(), interrupter.dequeue_pointer());
            match interrupter.ring().run(&*memory, size, dequeue) {
                Ok(written) => {
                    interrupter.written(&written);
                    explained.extend(written.explained);
                }
                Err(Fault(at)) => {
                    self.fail(at);
                    return;
                }
            }
        }
        self.explained(&explained);
    }

    /// Halts the controller once Run/Stop has been clear long enough and it
    /// has finished its work, or at the latest it may (xHCI §5.4.1.1).
    fn finish_halting(&mut self) {
        let Some(halting) = self.halting else {
            return;
        };
        if halting.earliest <= self.now && (halting.latest <= self.now || self.drained()) {
            self.halting = None;
            self.command_ring.run = CommandRun::Stopped;
            self.status.set_halted(true);
        }
    }

    /// Whether the controller has done the work it had when Run/Stop was
    /// cleared: no command executes or waits on the Command Ring, and every
    /// running endpoint is idle (xHCI §5.4.1.1).
    fn drained(&self) -> bool {
        self.command_ring.run != CommandRun::Draining
            && self.command_ring.executing.is_none()
            && self
                .slots
                .iter()
                .flat_map(|slot| slot.endpoints.iter())
                .all(|endpoint| !self.busy(endpoint))
    }

    /// Asserts the interrupt of each interrupter that is due to, and writes the
    /// messages that a mask held back and no longer does (xHCI §4.17.2).
    fn interrupt(&mut self) {
        let now = self.now;
        if self.command.interrupter_enable() {
            for (index, interrupter) in self.interrupters.iter_mut().enumerate() {
                let index = u16::try_from(index).expect("an interrupter");
                // Only Interrupter 0 may use the pin (xHCI §4.17.4).
                if (self.signals.is_pin() && index != 0) || !interrupter.asserts(now) {
                    continue;
                }
                if interrupter.assert(now) {
                    self.status.set_event_interrupt(true);
                }
                if self.signals.raise(index, now) {
                    interrupter.clear_pending();
                }
            }
        }
        for index in self.signals.release(now) {
            if let Some(interrupter) = self.interrupters.get_mut(usize::from(index)) {
                interrupter.clear_pending();
            }
        }
        let level = self.interrupters.first().is_some_and(Interrupter::pending);
        self.signals.follow_pin(level, now);
    }

    /// Fails the controller because the memory at `at` cannot be reached: HSE
    /// is set and it halts (xHCI Table 5-21).
    fn fail(&mut self, at: u64) {
        self.violate(Violation::Unreachable { at });
        self.status.set_host_system_error(true);
        self.stop_running();
    }

    /// Clears Run/Stop and halts at once: the controller itself stopped.
    fn stop_running(&mut self) {
        self.command.set_run_stop(false);
        self.command_ring.run = CommandRun::Stopped;
        self.halting = None;
        self.status.set_halted(true);
    }

    /// Reads `width` bytes at `offset`.
    fn read(&mut self, offset: u64, width: Width) -> u64 {
        if !offset.is_multiple_of(width.bytes()) {
            self.violate(Violation::Misaligned { offset });
            return 0;
        }
        let dword = offset - offset % 4;
        let first = u64::from(self.read_dword(dword));
        let value = match width {
            Width::Qword => first + u64::from(self.read_dword(dword + 4)) * 0x1_0000_0000,
            _ => first / 0x100_u64.pow(u32::try_from(offset % 4).unwrap_or(0)),
        };
        value & width.mask()
    }

    /// The Dword at the aligned `offset`.
    fn read_dword(&self, offset: u64) -> u32 {
        match map::decode(&self.config, offset) {
            Register::ReadOnly(offset) => self.read_only(offset),
            Register::UsbCommand => self.read_usbcmd(),
            Register::UsbStatus => self.status.into_bits(),
            Register::PageSize => 1,
            Register::DeviceNotification => self.notification,
            Register::CommandRing(Half::Low) => {
                u32::from(self.command_ring.run == CommandRun::Running) * CRR
            }
            Register::DeviceContextBase(half) => self.half_of(self.context_base, half),
            Register::Config => self.configuration.into_bits(),
            Register::Port(port, PortRegister::Status) => usize::from(port)
                .checked_sub(1)
                .and_then(|index| self.ports.get(index))
                .map_or(0, Port::read),
            Register::MicroframeIndex => u32::from(self.microframe),
            Register::Interrupter(index, register) => self.read_interrupter(index, register),
            Register::CommandRing(Half::High)
            | Register::Port(_, PortRegister::Other)
            | Register::Doorbell(_)
            | Register::Reserved => 0,
        }
    }

    /// The capability or extended capability Dword at `offset`.
    fn read_only(&self, offset: u64) -> u32 {
        let extended = u64::from(self.config.extended_offset());
        let (registers, base) = if offset < extended {
            (image::capabilities(&self.config).to_vec(), 0)
        } else {
            let capabilities = image::extended_capabilities(&self.config);
            (capabilities.as_flattened().to_vec(), extended)
        };
        usize::try_from((offset - base) / 4)
            .ok()
            .and_then(|index| registers.get(index).copied())
            .unwrap_or(0)
    }

    /// USBCMD: what software wrote, with the bits that read as progress.
    fn read_usbcmd(&self) -> u32 {
        self.command
            .with_host_controller_reset(self.resetting.is_some_and(|resetting| resetting.full))
            .with_light_host_controller_reset(
                self.resetting.is_some_and(|resetting| !resetting.full),
            )
            .with_controller_save_state(false)
            .with_controller_restore_state(false)
            .into_bits()
    }

    /// A Dword of an interrupter's register set; zero for an interrupter the
    /// controller does not have.
    fn read_interrupter(&self, index: u16, register: InterrupterRegister) -> u32 {
        let Some(interrupter) = self.interrupters.get(usize::from(index)) else {
            return 0;
        };
        match register {
            InterrupterRegister::Management => interrupter.management(),
            InterrupterRegister::Moderation => interrupter.moderation(self.now),
            InterrupterRegister::TableSize => interrupter.table_size(),
            InterrupterRegister::TableBase(half) => self.half_of(interrupter.table_base(), half),
            InterrupterRegister::Dequeue(half) => self.half_of(interrupter.dequeue(), half),
        }
    }

    /// A half of a 64-bit register; the high half of a controller that
    /// addresses 32 bits reads as zero (xHCI §5.1.1).
    fn half_of(&self, register: u64, half: Half) -> u32 {
        match half {
            Half::Low => low(register),
            Half::High if self.config.addressing_64 => high(register),
            Half::High => 0,
        }
    }

    /// Writes the low `width` bytes of `value` at `offset`.
    fn write(&mut self, offset: u64, width: Width, value: u64) {
        if !offset.is_multiple_of(width.bytes()) {
            self.violate(Violation::Misaligned { offset });
            return;
        }
        let register = map::decode(&self.config, offset - offset % 4);
        let part = register.half().map_or(Part::Whole, Part::Half);
        match width {
            Width::Byte | Width::Word => self.violate(Violation::Partial { offset }),
            Width::Dword => self.write_register(register, u64::from(low(value)), part, offset),
            Width::Qword if register.half() == Some(Half::Low) => {
                self.write_register(register, value, Part::Whole, offset);
            }
            Width::Qword => {
                self.violate(Violation::QwordToDwords { offset });
                self.write_register(register, u64::from(low(value)), part, offset);
                let next = map::decode(&self.config, offset + 4);
                let part = next.half().map_or(Part::Whole, Part::Half);
                self.write_register(next, u64::from(high(value)), part, offset + 4);
            }
        }
    }

    /// Writes `value` to `part` of `register`, which is at `offset`.
    fn write_register(&mut self, register: Register, value: u64, part: Part, offset: u64) {
        if !self.accepts(offset, register) {
            return;
        }
        let dword = low(value);
        let addressing_64 = self.config.addressing_64;
        match register {
            Register::UsbCommand => self.write_usbcmd(dword),
            Register::UsbStatus => self.write_usbsts(dword),
            Register::DeviceNotification => self.notification = dword,
            Register::CommandRing(_) => self.write_command_ring(value, part),
            Register::DeviceContextBase(_) => {
                self.context_base = merge(self.context_base, value, part, addressing_64);
            }
            Register::Config => self.write_config(dword),
            Register::Port(number, PortRegister::Status) => self.write_port(number, dword),
            Register::Interrupter(index, register) => {
                self.write_interrupter(index, register, value, part);
            }
            Register::Doorbell(index) => self.ring(index, dword),
            Register::ReadOnly(_)
            | Register::PageSize
            | Register::MicroframeIndex
            | Register::Port(_, PortRegister::Other)
            | Register::Reserved => {}
        }
    }

    /// Whether a write to `register` is accepted at all: it is not, with a
    /// violation noted, during a host controller reset, or while the
    /// controller is not ready unless it is USBSTS or a runtime register.
    fn accepts(&mut self, offset: u64, register: Register) -> bool {
        let writable = !matches!(register, Register::ReadOnly(_) | Register::Reserved);
        let runtime = matches!(register, Register::Interrupter(..));
        if self.resetting.is_some() && writable && (register.is_operational() || runtime) {
            self.violate(Violation::DuringReset { offset });
            return false;
        }
        let gated = (register.is_operational() && register != Register::UsbStatus)
            || matches!(register, Register::Doorbell(_));
        if self.status.not_ready() && gated {
            self.violate(Violation::NotReady { offset });
            return false;
        }
        true
    }

    /// Applies a write of USBSTS: a `1` clears HSE, EINT, PCD and SRE (xHCI
    /// Table 5-21).
    fn write_usbsts(&mut self, value: u32) {
        let clear = UsbStatusClear::from_bits(value);
        if clear.host_system_error() {
            self.status.set_host_system_error(false);
        }
        if clear.event_interrupt() {
            self.status.set_event_interrupt(false);
        }
        if clear.port_change_detect() {
            self.status.set_port_change_detect(false);
        }
        if clear.save_restore_error() {
            self.status.set_save_restore_error(false);
        }
    }

    /// Applies a write of USBCMD (xHCI §5.4.1).
    fn write_usbcmd(&mut self, value: u32) {
        let written = UsbCommand::from_bits(value);
        if written.host_controller_reset() || written.light_host_controller_reset() {
            if !self.status.halted() {
                self.violate(Violation::ResetWhileRunning);
            }
            self.begin_reset(written.host_controller_reset());
            return;
        }
        let running = self.command.run_stop();
        if written.run_stop() && !running {
            if self.status.halted() {
                self.command.set_run_stop(true);
                self.status.set_halted(false);
            } else {
                self.violate(Violation::RunBeforeHalted);
            }
        } else if !written.run_stop() && running {
            self.command.set_run_stop(false);
            if self.command_ring.run == CommandRun::Running {
                self.command_ring.run = CommandRun::Draining;
            }
            self.halting = Some(Halting {
                earliest: self.now + self.config.halt,
                latest: self.now + HALT_LIMIT,
            });
        }
        self.command = written
            .with_run_stop(self.command.run_stop())
            .with_host_controller_reset(false)
            .with_light_host_controller_reset(false)
            .with_controller_save_state(false)
            .with_controller_restore_state(false);
        if self.status.halted() && written.controller_save_state() {
            self.begin_saving(false);
        }
        if self.status.halted() && !running && written.controller_restore_state() {
            self.begin_saving(true);
        }
    }

    /// Starts saving or restoring the controller's state (xHCI §4.23.2).
    fn begin_saving(&mut self, restoring: bool) {
        if restoring {
            self.status.set_restore_state_status(true);
        } else {
            self.status.set_save_state_status(true);
        }
        self.status.set_save_restore_error(false);
        self.saving = Some(Saving {
            restoring,
            ends: self.now + self.config.save_restore,
        });
    }

    /// Resets the controller (xHCI §5.4.1, HCRST and LHCRST): every
    /// operational and runtime register returns to its initial value, and so
    /// do the ports of a full reset.
    fn begin_reset(&mut self, full: bool) {
        let duration = if full {
            self.config.reset
        } else {
            self.config.light_reset
        };
        self.command = UsbCommand::new();
        self.status = StatusImage::new().with_halted(true).with_not_ready(true);
        self.halting = None;
        self.saving = None;
        self.configuration = Config::new();
        self.notification = 0;
        self.context_base = 0;
        self.command_ring = CommandRingRegister::default();
        self.microframe_rest = 0;
        self.interrupters.fill_with(Interrupter::new);
        self.signals.forget();
        self.slots.fill_with(Slot::new);
        self.lags.clear();
        self.rung.clear();
        if full {
            self.microframe = 0;
            for port in &mut self.ports {
                port.reinitialize();
            }
        }
        self.resetting = Some(Resetting {
            full,
            ends: self.now + duration,
        });
    }

    /// Applies a write of `part` of CRCR (xHCI §5.4.5). The pointer and RCS
    /// are ignored while the ring runs, and Command Stop and Command Abort
    /// while it does not; both together are an abort.
    fn write_command_ring(&mut self, value: u64, part: Part) {
        let running = self.command_ring.run == CommandRun::Running;
        let flags = !matches!(part, Part::Half(Half::High));
        let write = CommandRingControlWrite::from_bits(value);
        if flags && running {
            if write.command_abort() {
                self.command_ring.stop = Some(StopRequest::Abort);
            } else if write.command_stop() {
                self.command_ring.stop.get_or_insert(StopRequest::Stop);
            }
        }
        if !running {
            self.command_ring.dirty = true;
            let kept = if flags {
                write
                    .with_command_stop(false)
                    .with_command_abort(false)
                    .with_rsvdp(0)
                    .into_bits()
            } else {
                value
            };
            self.command_ring.written = merge(
                self.command_ring.written,
                kept,
                part,
                self.config.addressing_64,
            );
        }
    }

    /// Applies a write of CONFIG (xHCI §5.4.7).
    fn write_config(&mut self, value: u32) {
        let written = Config::from_bits(value);
        if self.command.run_stop()
            && written.max_device_slots_enabled() != self.configuration.max_device_slots_enabled()
        {
            self.violate(Violation::SlotsWhileRunning);
        }
        self.configuration = written;
    }

    /// Applies a write of a port's PORTSC (xHCI §5.4.8).
    fn write_port(&mut self, port: u8, value: u32) {
        if self.status.halted() {
            self.violate(Violation::PortWhileHalted { port });
        }
        let (now, duration) = (self.now, self.config.port_reset);
        if let Some(port) = self.port(port) {
            port.write(value, now, duration);
        }
    }

    /// Applies a write of `part` of an interrupter's register.
    fn write_interrupter(
        &mut self,
        index: u16,
        register: InterrupterRegister,
        value: u64,
        part: Part,
    ) {
        let (addressing_64, now) = (self.config.addressing_64, self.now);
        let running = !self.status.halted();
        let Some(interrupter) = self.interrupters.get_mut(usize::from(index)) else {
            return;
        };
        let violation = match register {
            InterrupterRegister::Management => {
                interrupter.write_management(low(value), now);
                None
            }
            InterrupterRegister::Moderation => {
                interrupter.write_moderation(low(value), now);
                None
            }
            InterrupterRegister::TableSize => {
                interrupter.write_table_size(low(value));
                None
            }
            InterrupterRegister::TableBase(_) => {
                interrupter.write_table_base(value, part, addressing_64);
                (index == 0 && running).then_some(Violation::TableWhileRunning)
            }
            InterrupterRegister::Dequeue(_) => interrupter
                .write_dequeue(value, part, addressing_64)
                .then_some(Violation::DequeueRepeated { interrupter: index }),
        };
        if let Some(violation) = violation {
            self.violate(violation);
        }
    }

    /// Records a doorbell rung (xHCI §5.6). Doorbell 0 starts the command
    /// ring if the controller runs.
    fn ring(&mut self, index: u8, value: u32) {
        let value = Doorbell::from_bits(value);
        self.rung.push(Ring { index, value });
        if index == 0 {
            if value.db_target() == 0 {
                self.ring_commands();
            }
        } else if self.command.run_stop() {
            self.ring_endpoint(index, value.db_target());
        }
    }
}

/// How long after Run/Stop is cleared the controller halts at the latest,
/// whatever work it still has (xHCI §5.4.1).
const HALT_LIMIT: Nanos = 16_000_000;

/// The values MFINDEX takes before it wraps (xHCI Table 5-36).
const MICROFRAME_COUNT: u64 = 0x4000;

/// CRR, the one bit of CRCR that reads as anything (xHCI Table 5-24).
const CRR: u32 = 0b1000;

#[cfg(test)]
mod tests {
    //! The registers as a driver reaches them, one rule of the specification
    //! each.

    use alloc::vec::Vec;
    use std::sync::{Arc, atomic::Ordering};

    use usb::Speed;

    use super::{SimHc, Violation};
    use crate::{
        Iova,
        iova::TestMemory,
        layout::{
            CapabilityLength, CapabilityParameters1, CommandCompletionEventTrb, CommandRingControl,
            CompletionCode, DoorbellOffset, InterrupterManagement, InterrupterModeration,
            RuntimeRegisterSpaceOffset, StructuralParameters1, UsbCommand, UsbStatus,
        },
        sim::{
            MICROFRAME, Mmio, SimConfig, Width,
            bench::{
                Bench, CONFIG, CRCR, CRS, CSC, CSS, DCBAAP, HCRST, LHCRST, PED, PR, PRC, RUN,
                USBCMD, USBSTS, stub,
            },
            guest,
            port::AttachError,
        },
    };

    #[test]
    fn the_capability_registers_describe_the_controller() {
        let bench = Bench::standard();
        let read = |offset| u32::try_from(bench.hc.read(offset, Width::Dword)).expect("a Dword");
        let length = CapabilityLength::from_bits(read(0x00));
        assert_eq!(length.capability_registers_length(), 0x20);
        assert_eq!(length.interface_version_number(), 0x0120);
        let structural = StructuralParameters1::from_bits(read(0x04));
        assert_eq!(
            (
                structural.max_device_slots(),
                structural.max_interrupters(),
                structural.max_ports()
            ),
            (16, 4, 6)
        );
        let parameters = CapabilityParameters1::from_bits(read(0x10));
        assert!(parameters.addressing_64() && parameters.stopped_short_packet());
        assert_eq!(
            u64::from(DoorbellOffset::from_bits(read(0x14)).doorbell_array_offset()) * 4,
            0x800
        );
        assert_eq!(
            u64::from(
                RuntimeRegisterSpaceOffset::from_bits(read(0x18)).runtime_register_space_offset()
            ) * 32,
            0x600
        );
    }

    #[test]
    fn the_extended_capabilities_say_which_ports_speak_which_protocol() {
        let bench = Bench::standard();
        let read = |offset| u32::try_from(bench.hc.read(offset, Width::Dword)).expect("a Dword");
        let mut at =
            u64::from(CapabilityParameters1::from_bits(read(0x10)).extended_capabilities_pointer())
                * 4;
        let mut found = Vec::new();
        loop {
            let header = read(at);
            // Capability ID 2, an xHCI Supported Protocol Capability.
            assert_eq!(header % 0x100, 2);
            let ports = read(at + 8);
            found.push((header / 0x100_0000, ports % 0x100, ports / 0x100 % 0x100));
            assert_eq!(read(at + 4), u32::from_le_bytes(*b"USB "));
            let next = header / 0x100 % 0x100;
            if next == 0 {
                break;
            }
            at += u64::from(next) * 4;
        }
        assert_eq!(found, [(2, 1, 4), (3, 5, 2)]);
        // The BAR ends with the last of them.
        assert_eq!(
            read(bench.hc.config().bar_bytes() - 12),
            u32::from_le_bytes(*b"USB ")
        );
    }

    #[test]
    fn the_controller_is_halted_and_not_ready_until_it_has_powered_up() {
        let hc = SimHc::new(SimConfig::default(), Arc::new(TestMemory::new()));
        let status = |hc: &SimHc| {
            UsbStatus::from_bits(u32::try_from(hc.read(0x24, Width::Dword)).expect("a Dword"))
        };
        assert!(status(&hc).hc_halted() && status(&hc).controller_not_ready());
        // A write other than to USBSTS is refused while the controller is not
        // ready.
        hc.write(0x58, Width::Dword, 4);
        assert_eq!(hc.violations(), [Violation::NotReady { offset: 0x58 }]);
        assert_eq!(hc.read(0x58, Width::Dword), 0);
        hc.advance(hc.config().power_on);
        assert!(status(&hc).hc_halted() && !status(&hc).controller_not_ready());
    }

    #[test]
    fn run_stop_runs_the_controller_and_halting_takes_time() {
        let bench = Bench::standard();
        bench.run();
        assert!(!bench.status().hc_halted());
        bench.set_op(USBCMD, 0);
        assert!(!bench.status().hc_halted());
        // Setting Run/Stop before the controller has halted is not allowed.
        bench.run();
        assert_eq!(bench.hc.violations(), [Violation::RunBeforeHalted]);
        bench.hc.advance(bench.hc.config().halt);
        assert!(bench.status().hc_halted());
        bench.run();
        assert!(!bench.status().hc_halted());
        assert!(UsbCommand::from_bits(bench.op(USBCMD)).run_stop());
    }

    #[test]
    fn clearing_run_stop_completes_the_queued_commands_before_the_controller_halts() {
        let bench = Bench::standard();
        bench.start();
        let config = bench.hc.config().clone();
        // Ten No-Ops take longer than the controller takes to halt.
        let commands: Vec<Iova> = (0..10).map(|_| bench.submit(guest::no_op())).collect();
        assert!(10 * config.command > config.halt);
        bench.set_op(USBCMD, 0);
        // CRR reads 0 as soon as Run/Stop is cleared (xHCI Table 5-24).
        let crcr = CommandRingControl::from_bits(u64::from(bench.op(CRCR)));
        assert!(!crcr.command_ring_running());
        bench.hc.advance(config.halt);
        assert!(!bench.status().hc_halted());
        bench.hc.advance(10 * config.command);
        assert!(bench.status().hc_halted());
        let completed: Vec<Iova> = bench
            .drain(0)
            .into_iter()
            .map(|event| {
                let event = event
                    .view::<CommandCompletionEventTrb>()
                    .expect("a completion");
                assert_eq!(
                    event.completion_code().known(),
                    Some(CompletionCode::Success)
                );
                event.command_trb_pointer().iova()
            })
            .collect();
        assert_eq!(completed, commands);
        assert!(bench.hc.violations().is_empty());
    }

    #[test]
    fn a_host_controller_reset_returns_the_registers_to_their_initial_values() {
        let bench = Bench::standard();
        bench.set_op(CONFIG, 8);
        bench.set_op(DCBAAP, 0x4000);
        bench.set_op(USBCMD, 4);
        bench.set_op(USBCMD, 4 | HCRST);
        let command = UsbCommand::from_bits(bench.op(USBCMD));
        assert!(command.host_controller_reset());
        assert!(bench.status().controller_not_ready() && bench.status().hc_halted());
        // Nothing may be written while the reset goes on.
        bench.set_op(CONFIG, 4);
        assert_eq!(
            bench.hc.violations(),
            [Violation::DuringReset {
                offset: 0x20 + CONFIG
            }]
        );
        bench.hc.advance(bench.hc.config().reset);
        assert!(!UsbCommand::from_bits(bench.op(USBCMD)).host_controller_reset());
        assert!(!bench.status().controller_not_ready());
        assert_eq!(
            (bench.op(CONFIG), bench.op(DCBAAP), bench.op(USBCMD)),
            (0, 0, 0)
        );
    }

    #[test]
    fn resetting_a_controller_that_runs_is_noted_but_done() {
        let bench = Bench::standard();
        bench.run();
        bench.set_op(USBCMD, HCRST);
        assert_eq!(bench.hc.violations(), [Violation::ResetWhileRunning]);
        assert!(bench.status().hc_halted());
    }

    #[test]
    fn a_light_reset_leaves_the_ports_alone() {
        let bench = Bench::standard();
        let (device, _) = stub(Speed::Full);
        bench.hc.attach(1, device).expect("a free USB 2 port");
        bench.set_op(CONFIG, 8);
        bench.set_op(USBCMD, LHCRST);
        assert!(UsbCommand::from_bits(bench.op(USBCMD)).light_host_controller_reset());
        bench.hc.advance(bench.hc.config().light_reset);
        assert_eq!(bench.op(CONFIG), 0);
        assert!(!UsbCommand::from_bits(bench.op(USBCMD)).light_host_controller_reset());
        assert!(
            bench.portsc(1).current_connect_status() && bench.portsc(1).connect_status_change()
        );
    }

    #[test]
    fn the_command_ring_pointer_is_written_and_never_read_back() {
        let bench = Bench::standard();
        bench
            .hc
            .write(bench.operational + CRCR, Width::Qword, 0x1_2345_6741);
        assert_eq!(bench.hc.read(bench.operational + CRCR, Width::Qword), 0);
        assert_eq!(bench.hc.written_command_ring(), 0x1_2345_6741);
        // The two Dwords of an address are written low first, and the
        // Command Stop and Command Abort bits are not kept.
        bench
            .hc
            .write(bench.operational + CRCR, Width::Dword, 0x2000_0007);
        bench
            .hc
            .write(bench.operational + CRCR + 4, Width::Dword, 0x7);
        assert_eq!(bench.hc.read(bench.operational + CRCR + 4, Width::Dword), 0);
        assert_eq!(bench.hc.written_command_ring(), 0x7_2000_0001);
        assert!(bench.hc.violations().is_empty());
    }

    #[test]
    fn the_command_ring_runs_from_the_first_doorbell_and_stops_when_asked() {
        let bench = Bench::standard();
        bench.prepare();
        let crr = |bench: &Bench| {
            CommandRingControl::from_bits(u64::from(bench.op(CRCR))).command_ring_running()
        };
        let doorbell = |bench: &Bench| bench.hc.write(bench.doorbells, Width::Dword, 0);
        let start = bench.commands.borrow().as_ref().expect("a ring").start().0;
        // Stop and Abort are ignored while the ring is stopped; the pointer is
        // kept.
        for flags in [0b10, 0b100] {
            bench.hc.write(
                bench.operational + CRCR,
                Width::Qword,
                start.as_u64() + 1 + flags,
            );
        }
        // A doorbell does not start the ring of a controller that is halted.
        doorbell(&bench);
        assert!(!crr(&bench));
        bench.run();
        assert_eq!(bench.hc.events_waiting(0), 0);
        doorbell(&bench);
        assert!(crr(&bench));
        // The pointer is ignored while the ring runs.
        let before = bench.hc.written_command_ring();
        bench
            .hc
            .write(bench.operational + CRCR, Width::Qword, 0x9000);
        assert_eq!(bench.hc.written_command_ring(), before);
        // Command Stop stops the idle ring at once, and says so with the
        // Dequeue Pointer.
        bench.set_op(CRCR, 0b10);
        assert!(!crr(&bench));
        let stopped = |bench: &Bench| {
            let events = bench.drain(0);
            let [event] = events.as_slice() else {
                panic!("one event, not {events:?}");
            };
            let event = event
                .view::<CommandCompletionEventTrb>()
                .expect("a completion");
            assert_eq!(
                event.completion_code().known(),
                Some(CompletionCode::CommandRingStopped)
            );
            event.command_trb_pointer().iova()
        };
        assert_eq!(stopped(&bench), start);
        // The doorbell restarts it, and Stop and Abort together are an abort.
        doorbell(&bench);
        assert!(crr(&bench));
        bench.set_op(CRCR, 0b110);
        assert!(!crr(&bench));
        assert_eq!(stopped(&bench), start);
        doorbell(&bench);
        assert!(crr(&bench));
        bench.set_op(USBCMD, 0);
        assert!(!crr(&bench));
        assert!(bench.hc.violations().is_empty());
    }

    #[test]
    fn a_32_bit_controller_has_the_low_dword_of_each_address_alone() {
        let bench = Bench::new(&SimConfig {
            addressing_64: false,
            ..SimConfig::default()
        });
        bench
            .hc
            .write(bench.operational + DCBAAP, Width::Qword, 0x1_0000_4000);
        assert_eq!(
            bench.hc.read(bench.operational + DCBAAP, Width::Qword),
            0x4000
        );
        assert_eq!(bench.hc.device_context_base(), 0x4000);
        bench
            .hc
            .write(bench.operational + DCBAAP + 4, Width::Dword, 0x5);
        assert_eq!(
            bench.hc.read(bench.operational + DCBAAP + 4, Width::Dword),
            0
        );
    }

    #[test]
    fn a_64_bit_controller_keeps_both_halves_of_an_address() {
        let bench = Bench::standard();
        bench
            .hc
            .write(bench.operational + DCBAAP, Width::Dword, 0x4000);
        bench
            .hc
            .write(bench.operational + DCBAAP + 4, Width::Dword, 0x3);
        assert_eq!(
            bench.hc.read(bench.operational + DCBAAP, Width::Qword),
            0x3_0000_4000
        );
        bench
            .hc
            .write(bench.operational + DCBAAP, Width::Qword, 0x1_0000_8000);
        assert_eq!(
            bench.hc.read(bench.operational + DCBAAP, Width::Qword),
            0x1_0000_8000
        );
    }

    #[test]
    fn accesses_the_specification_does_not_allow_are_noted_and_ignored() {
        let bench = Bench::standard();
        bench.set_op(CONFIG, 4);
        let at = bench.operational + CONFIG;
        bench.hc.write(at, Width::Byte, 9);
        bench.hc.write(at + 2, Width::Word, 9);
        bench.hc.write(at + 2, Width::Dword, 9);
        assert_eq!(bench.op(CONFIG), 4);
        // A Qword that spans CONFIG and the register after it is two Dwords.
        bench.hc.write(at, Width::Qword, 6);
        assert_eq!(
            bench.hc.violations(),
            [
                Violation::Partial { offset: at },
                Violation::Partial { offset: at + 2 },
                Violation::Misaligned { offset: at + 2 },
                Violation::QwordToDwords { offset: at },
            ]
        );
        assert_eq!(bench.hc.read(at + 1, Width::Dword), 0);
        // Bytes and Words may be read.
        assert_eq!(bench.hc.read(at, Width::Byte), 6);
    }

    #[test]
    fn the_slots_enabled_are_not_changed_while_the_controller_runs() {
        let bench = Bench::standard();
        bench.set_op(CONFIG, 8);
        bench.run();
        bench.set_op(CONFIG, 8);
        assert!(bench.hc.violations().is_empty());
        bench.set_op(CONFIG, 9);
        assert_eq!(bench.hc.violations(), [Violation::SlotsWhileRunning]);
    }

    #[test]
    fn the_microframe_index_counts_while_the_controller_runs_and_wraps() {
        let bench = Bench::standard();
        let index = || bench.rt(0) % 0x4000;
        bench.hc.advance(10 * MICROFRAME);
        assert_eq!(index(), 0);
        bench.run();
        bench.hc.advance(10 * MICROFRAME + 1);
        assert_eq!(index(), 10);
        bench.hc.advance(0x4000 * MICROFRAME);
        assert_eq!(index(), 10);
    }

    #[test]
    fn doorbells_are_recorded_in_the_order_they_are_rung() {
        let bench = Bench::standard();
        bench.run();
        let ring = |index: u64, value: u64| {
            bench
                .hc
                .write(bench.doorbells + index * 4, Width::Dword, value);
        };
        ring(3, 0x0002_0004);
        ring(0, 0);
        // A doorbell the controller does not have is not rung.
        ring(17, 1);
        let rings = bench.hc.take_rung();
        assert_eq!(
            rings
                .iter()
                .map(|ring| (
                    ring.index,
                    ring.value.db_target(),
                    ring.value.db_stream_id()
                ))
                .collect::<Vec<_>>(),
            [(3, 4, 2), (0, 0, 0)]
        );
        assert!(bench.hc.take_rung().is_empty());
        assert_eq!(bench.hc.read(bench.doorbells + 12, Width::Dword), 0);
    }

    #[test]
    fn a_usb_2_device_is_attached_disabled_and_enabled_by_a_port_reset() {
        let bench = Bench::with_events();
        let (device, resets) = stub(Speed::High);
        bench.run();
        bench.hc.attach(2, device).expect("a free USB 2 port");
        let port = bench.portsc(2);
        assert!(port.current_connect_status() && port.connect_status_change());
        // Disabled, and polling, with no speed until it is reset.
        assert!(!port.port_enabled() && port.port_link_state() == 7);
        assert_eq!(port.port_speed().into_bits(), 0);
        assert!(bench.status().port_change_detect());
        assert_eq!(bench.ports_reported(), [2]);
        assert!(bench.ports_reported().is_empty());
        // Acknowledging the change leaves the connection.
        bench.set_portsc(2, CSC);
        assert!(
            !bench.portsc(2).connect_status_change() && bench.portsc(2).current_connect_status()
        );
        bench.set_portsc(2, PR);
        assert!(bench.portsc(2).port_reset() && !bench.portsc(2).port_enabled());
        // A second request while the reset goes on changes nothing.
        bench.set_portsc(2, PR);
        bench.hc.advance(bench.hc.config().port_reset);
        let port = bench.portsc(2);
        assert!(!port.port_reset() && port.port_enabled() && port.port_reset_change());
        assert_eq!(
            (port.port_link_state(), port.port_speed().into_bits()),
            (0, 3)
        );
        assert_eq!(resets.load(Ordering::SeqCst), 1);
        assert_eq!(bench.ports_reported(), [2]);
        assert!(bench.hc.violations().is_empty());
        // Software disables the port: it must be reset to be enabled again.
        bench.set_portsc(2, PRC | PED);
        assert!(!bench.portsc(2).port_enabled() && !bench.portsc(2).port_reset_change());
        assert!(bench.portsc(2).current_connect_status());
    }

    #[test]
    fn a_usb_3_device_is_enabled_as_it_is_attached() {
        let bench = Bench::standard();
        let (device, resets) = stub(Speed::Super);
        bench.hc.attach(5, device).expect("a free USB 3 port");
        let port = bench.portsc(5);
        assert!(port.current_connect_status() && port.port_enabled());
        assert_eq!(
            (port.port_link_state(), port.port_speed().into_bits()),
            (0, 4)
        );
        assert_eq!(resets.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_port_takes_one_device_of_a_speed_it_carries() {
        let bench = Bench::standard();
        let attach = |port, speed| bench.hc.attach(port, stub(speed).0);
        assert_eq!(attach(1, Speed::Super), Err(AttachError::Speed));
        assert_eq!(attach(5, Speed::Full), Err(AttachError::Speed));
        assert_eq!(attach(7, Speed::Full), Err(AttachError::Speed));
        assert_eq!(attach(1, Speed::Low), Ok(()));
        assert_eq!(attach(1, Speed::Low), Err(AttachError::Occupied));
    }

    #[test]
    fn detaching_a_device_leaves_a_connect_change() {
        let bench = Bench::with_events();
        bench.run();
        bench
            .hc
            .attach(1, stub(Speed::Full).0)
            .expect("a free port");
        bench.set_portsc(1, CSC);
        assert_eq!(bench.ports_reported(), [1]);
        assert!(bench.hc.detach(1).is_some());
        let port = bench.portsc(1);
        assert!(!port.current_connect_status() && port.connect_status_change());
        assert_eq!(port.port_link_state(), 5);
        assert_eq!(bench.ports_reported(), [1]);
        assert!(bench.hc.detach(1).is_none());
    }

    #[test]
    fn a_port_change_is_reported_once_the_controller_runs() {
        let bench = Bench::with_events();
        bench
            .hc
            .attach(1, stub(Speed::Full).0)
            .expect("a free port");
        assert!(bench.status().port_change_detect());
        assert!(bench.ports_reported().is_empty());
        bench.run();
        bench.hc.advance(0);
        assert_eq!(bench.ports_reported(), [1]);
        // A port is written only while the controller runs.
        bench.set_op(USBCMD, 0);
        bench.hc.advance(bench.hc.config().halt);
        bench.set_portsc(1, CSC);
        assert_eq!(
            bench.hc.violations(),
            [Violation::PortWhileHalted { port: 1 }]
        );
    }

    #[test]
    fn the_status_change_bits_are_cleared_by_writing_ones() {
        let bench = Bench::standard();
        bench
            .hc
            .attach(1, stub(Speed::Full).0)
            .expect("a free port");
        assert!(bench.status().port_change_detect());
        bench.set_op(USBSTS, 0b1_0000);
        assert!(!bench.status().port_change_detect());
        // Event Interrupt and Host System Error are cleared the same way.
        bench.hc.inject_host_system_error();
        assert!(bench.status().host_system_error() && bench.status().hc_halted());
        bench.set_op(USBSTS, 0b100);
        assert!(!bench.status().host_system_error());
        bench.hc.inject_internal_error();
        assert!(bench.status().host_controller_error());
    }

    #[test]
    fn saving_and_restoring_the_state_takes_time_and_needs_a_halted_controller() {
        let bench = Bench::standard();
        bench.set_op(USBCMD, CSS);
        assert!(bench.status().save_state_status());
        bench.hc.advance(bench.hc.config().save_restore);
        assert!(!bench.status().save_state_status());
        bench.set_op(USBCMD, CRS);
        assert!(bench.status().restore_state_status());
        bench.hc.advance(bench.hc.config().save_restore);
        assert!(!bench.status().restore_state_status());
        bench.run();
        bench.set_op(USBCMD, RUN | CSS);
        assert!(!bench.status().save_state_status());
    }

    #[test]
    fn an_interrupter_has_the_register_set_the_specification_gives_it() {
        let bench = Bench::standard();
        let write = |offset: u64, value: u64, width| {
            bench.hc.write(bench.runtime + 0x20 + offset, width, value);
        };
        // IMODI is 4000 after a reset.
        let moderation = InterrupterModeration::from_bits(bench.rt(0x24));
        assert_eq!(moderation.interrupt_moderation_interval(), 4000);
        // IE is writable; IP is cleared by a 1 and never set by software.
        write(0x00, 0b11, Width::Dword);
        let management = InterrupterManagement::from_bits(bench.rt(0x20));
        assert!(management.interrupt_enable() && !management.interrupt_pending());
        write(0x08, 3, Width::Dword);
        assert_eq!(bench.rt(0x28), 3);
        write(0x10, 0x1000, Width::Qword);
        assert_eq!(bench.hc.read(bench.runtime + 0x30, Width::Qword), 0x1000);
        // The dequeue pointer is whole when its halves are written apart.
        write(0x18, 0x2000, Width::Dword);
        write(0x1C, 0x1, Width::Dword);
        assert_eq!(
            bench.hc.read(bench.runtime + 0x38, Width::Qword),
            0x1_0000_2000
        );
        // An interrupter the controller lacks reads as zero.
        assert_eq!(bench.rt(0x20 + 4 * 0x20), 0);
        assert!(bench.hc.violations().is_empty());
    }
    #[test]
    fn the_primary_table_is_not_written_while_the_controller_runs() {
        let bench = Bench::with_events();
        bench.ring_up(1, &[16]);
        bench.run();
        // A Secondary Interrupter may be set up at any time.
        bench.ring_up(2, &[16]);
        assert!(bench.hc.violations().is_empty());
        bench.ring_up(0, &[16]);
        assert_eq!(bench.hc.violations(), [Violation::TableWhileRunning]);
    }

    #[test]
    fn the_dequeue_pointer_is_not_written_twice_with_the_same_value() {
        let bench = Bench::with_events();
        bench.run();
        bench
            .hc
            .inject_event(0, crate::sim::bench::port_event(1), false);
        bench
            .hc
            .inject_event(0, crate::sim::bench::port_event(2), false);
        assert_eq!(bench.read(0, 1).len(), 1);
        bench.acknowledge(0);
        assert!(bench.hc.violations().is_empty());
        bench.acknowledge(0);
        assert_eq!(
            bench.hc.violations(),
            [Violation::DequeueRepeated { interrupter: 0 }]
        );
    }

    #[test]
    fn memory_the_controller_cannot_reach_fails_it() {
        let bench = Bench::standard();
        // A table where there is no memory.
        bench.set_rt(0, 0x08, 1);
        bench.set_rt64(0, 0x18, 0x4000_0000);
        bench.set_rt64(0, 0x10, 0x4000_0000);
        bench.run();
        bench
            .hc
            .inject_event(0, crate::sim::bench::port_event(1), false);
        assert_eq!(
            bench.hc.violations(),
            [Violation::Unreachable { at: 0x4000_0000 }]
        );
        assert!(bench.status().host_system_error() && bench.status().hc_halted());
        assert_eq!(bench.hc.events_waiting(0), 1);
    }
}
