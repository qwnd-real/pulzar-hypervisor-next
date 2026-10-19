//! The command shadow: the command ring the controller runs in place of the
//! guest's (xHCI §4.6.1).
//!
//! The guest's commands are copied, in its order, into a ring of the layer's
//! own, among which the layer places commands of its own the guest never
//! sees; [`CommandRing`] keeps the two in step. What the guest sees of its
//! ring — Command Ring Running, the completions with their pointers, the
//! Command Ring Stopped event — is what its own ring would show. A command's
//! completion is where the layer learns what the command did: the contexts it
//! wrote are copied to the guest's before the guest sees the completion.

use zerocopy::FromBytes;

use super::{
    Census, Cx, Nanos, Phase, State, Virtual,
    events::Fate,
    journal::Kind,
    mice::{Claim, Hidden, Mice},
};
use crate::{
    DmaSpace, Iova,
    arena::{Class, CommandId, Quiescence},
    backend::Arena,
    device::Slot,
    hc::Geometry,
    layout::{
        AddressDeviceCommandTrb, CommandCompletionEventTrb, CommandRingControlWrite,
        CompletionCode, ConfigureEndpointCommandTrb, DisableSlotCommandTrb, Doorbell, EndpointId,
        EvaluateContextCommandTrb, InputContext, InputControlContext, Ptr16, ResetDeviceCommandTrb,
        ResetEndpointCommandTrb, SetTrDequeuePointerCommandTrb, StopEndpointCommandTrb,
        TrDequeuePointer, Trb, TrbType, TrbView,
    },
    mmio::{Half, low},
    ring::{
        Before, CommandError, CommandRing, Completion, Cursor, Placement, StopAction, StopKind,
    },
};

/// How long hidden command work may remain unresolved before controller
/// recovery, below the guest's command timeout (xHCI §4.6.1.2).
const HIDDEN_TIMEOUT: Nanos = 1_000_000_000;

/// Bytes of the command ring: a page, 255 commands and a Link TRB.
const RING_BYTES: u64 = 4096;

/// CRCR's Command Ring Running bit, the only one that reads other than 0
/// (xHCI Table 5-24).
const CRR: u64 = 0b1000;

/// Every context of a slot: the Slot Context and 31 Endpoint Contexts.
pub(crate) const ALL_UNITS: u32 = u32::MAX;

/// The Slot Context and the Default Control Endpoint's.
pub(crate) const SLOT_AND_EP0: u32 = 0b11;

/// The bit of `units` standing for Device Context Index `dci`.
pub(crate) fn unit(dci: u8) -> u32 {
    1_u32.checked_shl(u32::from(dci)).unwrap_or(0)
}

/// What the layer knows of a guest command it copied.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GuestCommand {
    /// Its type.
    pub(super) kind: Option<TrbType>,
    /// The slot it names.
    pub(super) slot: u8,
    /// The endpoint it names, for the commands that name one.
    pub(super) endpoint: u8,
    /// The contexts it writes, one bit per Device Context Index.
    units: u32,
    /// For Address Device, where the Default Control Endpoint's ring is to
    /// begin; for Set TR Dequeue Pointer, the endpoint's new dequeue pointer.
    pub(super) dequeue: Option<(Ptr16, bool)>,
    /// For Set TR Dequeue Pointer, the stream it names.
    pub(super) stream: u16,
    /// Its number among the commands the layer placed.
    number: u64,
}

/// What a command the layer placed is.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Tag {
    /// One of the guest's.
    Guest(GuestCommand),
    /// One of the layer's own, for a mouse's endpoint.
    Mouse(Hidden),
    /// A No Op of the layer's own that does nothing, which tests place to
    /// show that the layer's commands stay out of sight.
    #[cfg(test)]
    Probe,
}

/// The command ring the controller runs, and the timing of the layer's own
/// commands.
pub(crate) struct CommandShadow<M> {
    /// The ring.
    pub(crate) ring: CommandRing<M, Tag>,
    /// A guest stop waiting for space to retain its possible immediate reply.
    pending_stop: Option<StopKind>,
    /// Since when a command of the layer's own is the oldest not completed.
    hidden_since: Option<Nanos>,
    /// Since when a ring stop has waited on hidden work. This survives the
    /// hidden completion until the controller acknowledges the ring stop.
    stopping_since: Option<Nanos>,
}

impl<A: Arena> State<A> {
    /// CRCR as the guest reads it: 0 but for Command Ring Running.
    pub(super) fn read_crcr(&self) -> u64 {
        let running = self
            .commands
            .as_ref()
            .is_some_and(|commands| commands.ring.guest_running());
        if running { CRR } else { 0 }
    }

    /// The guest writes `value` to `half` of CRCR.
    pub(super) fn write_crcr<G: DmaSpace>(
        &mut self,
        cx: &Cx<'_, G>,
        half: Option<Half>,
        value: u64,
    ) {
        self.check_config(cx);
        let old = self.virt.crcr;
        let written = self
            .virt
            .crcr_pair
            .write(old, half, value, self.geometry.addressing_64);
        // Stop and Abort take effect with the low Dword alone. Retain it in
        // the pair so its companion high Dword cannot become a pointer
        // write: a control request ignores the pointer (xHCI §5.4.5).
        let control = if half == Some(Half::High) {
            written.unwrap_or(0)
        } else {
            value
        };
        let flags = CommandRingControlWrite::from_bits(u64::from(low(control)));
        let kind = if flags.command_abort() {
            Some(StopKind::Abort)
        } else if flags.command_stop() {
            Some(StopKind::Stop)
        } else {
            None
        };
        if let Some(kind) = kind {
            if half != Some(Half::High) {
                self.guest_stop(cx, kind);
            }
            return;
        }
        let Some(written) = written else {
            return;
        };
        self.virt.crcr = written;
        let written = CommandRingControlWrite::from_bits(written);
        let (pointer, rcs) = (written.command_ring_pointer(), written.ring_cycle_state());
        if let Some(commands) = &mut self.commands {
            if !commands.ring.guest_running() {
                commands.ring.guest_pointer(pointer, rcs);
                self.virt.crcr_written = true;
            }
            return;
        }
        let Ok(memory) = self.arena.alloc(Class::CommandRing, RING_BYTES) else {
            self.fail_stop(cx);
            return;
        };
        let Ok(ring) = CommandRing::new(memory, Cursor::new(pointer, rcs)) else {
            self.fail_stop(cx);
            return;
        };
        // The controller's ring stops before the guest may write this, so the
        // controller takes its pointer (xHCI Table 5-24).
        cx.hc.set_crcr(
            CommandRingControlWrite::new()
                .with_command_ring_pointer(ring.pointer())
                .with_ring_cycle_state(true),
        );
        self.commands = Some(CommandShadow {
            ring,
            pending_stop: None,
            hidden_since: None,
            stopping_since: None,
        });
        self.virt.crcr_written = true;
    }

    /// The guest writes Command Stop or Command Abort.
    fn guest_stop<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, kind: StopKind) {
        let room = self.can_publish_event(cx, 0);
        let Some(commands) = &mut self.commands else {
            return;
        };
        let kind = if commands.pending_stop.take() == Some(StopKind::Abort) {
            StopKind::Abort
        } else {
            kind
        };
        if !commands.ring.guest_running() {
            return;
        }
        if !room {
            // Keep CRR and the cursor until a reply can be retained. Guest
            // copies pause, but hidden commands may still retire.
            commands.pending_stop = Some(kind);
            return;
        }
        match commands.ring.guest_stop(cx.guest, kind) {
            Ok(StopAction::None) => {}
            Ok(StopAction::Write(kind)) => {
                cx.hc.set_crcr(
                    CommandRingControlWrite::from_read(cx.hc.crcr())
                        .with_command_stop(kind == StopKind::Stop)
                        .with_command_abort(kind == StopKind::Abort),
                );
            }
            Ok(StopAction::Report(at)) => self.report_stopped(cx, at),
            Err(_) => self.fail_stop(cx),
        }
        self.time_command_head(cx.now);
    }

    /// Retries a guest stop after older events have been published or retained.
    pub(super) fn retry_guest_stop<G: DmaSpace>(&mut self, cx: &Cx<'_, G>) {
        if let Some(kind) = self
            .commands
            .as_ref()
            .and_then(|commands| commands.pending_stop)
            && self.can_publish_event(cx, 0)
        {
            self.guest_stop(cx, kind);
        }
    }

    /// Shows the guest a Command Ring Stopped event pointing at `at`, slot 0
    /// (xHCI §4.6.1.1).
    fn report_stopped<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, at: Iova) {
        let Some(pointer) = Ptr16::new(at) else {
            self.fail_stop(cx);
            return;
        };
        let event = CommandCompletionEventTrb::typed()
            .with_command_trb_pointer(pointer)
            .with_completion_code(CompletionCode::CommandRingStopped.into());
        self.make_event(cx, 0, event.into_trb());
    }

    /// The guest rings the Host Controller doorbell: its ring runs, unless the
    /// controller is halted (xHCI Table 5-24), and its commands are copied.
    pub(super) fn ring_commands<G: DmaSpace>(&mut self, cx: &Cx<'_, G>) {
        self.check_config(cx);
        if !self.shadowing() {
            return;
        }
        if let Some(commands) = &mut self.commands {
            commands.ring.guest_doorbell();
        }
        self.pump_commands(cx);
    }

    /// Copies the guest's commands, and the layer's own, into the
    /// controller's ring, and rings the controller's doorbell if there is
    /// something for it.
    pub(crate) fn pump_commands<G: DmaSpace>(&mut self, cx: &Cx<'_, G>) {
        if !self.shadowing() {
            return;
        }
        let Self {
            commands,
            slots,
            arena,
            dcbaa,
            virt,
            geometry,
            next_command,
            mice,
            ..
        } = self;
        let Some(shadow) = commands else {
            return;
        };
        let stopping = shadow.pending_stop.is_some();
        let mut lost = false;
        let pumped = shadow.ring.pump(cx.guest, |_, command, before| {
            if stopping {
                return Placement::Hold;
            }
            let mut parts = Parts {
                slots: &mut slots[..],
                arena: &mut *arena,
                dcbaa: &*dcbaa,
                virt: &*virt,
                geometry: &*geometry,
                mice: &mut **mice,
            };
            if let Some(placement) = copy(cx, &mut parts, command, before, &mut *next_command) {
                if !matches!(placement, Placement::Hold) {
                    Census::count(&cx.shared.census().commands);
                    cx.shared.note(
                        cx.now,
                        Kind::Command,
                        u32::from(command.trb_type().get()),
                        command.parameter(),
                    );
                }
                placement
            } else {
                lost = true;
                Placement::Hold
            }
        });
        match pumped {
            _ if lost => self.fail_stop(cx),
            Ok(true) => {
                let _ = cx.hc.ring(0, Doorbell::new());
            }
            Ok(false) => {}
            Err(_) => self.fail_stop(cx),
        }
        self.time_command_head(cx.now);
    }

    /// What `event`, a Command Completion Event the controller wrote, comes
    /// to.
    pub(super) fn complete_command<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, event: Trb) -> Fate {
        let completion = CommandCompletionEventTrb::from_trb(event);
        let Some(commands) = &mut self.commands else {
            self.fail_stop(cx);
            return Fate::Hide;
        };
        let completed = commands.ring.complete(cx.guest, completion);
        if !commands.ring.guest_running() {
            commands.pending_stop = None;
        }
        if !matches!(&completed, Ok(Completion::Stopped { .. })) {
            commands.hidden_since = None;
        }
        let fate = match completed {
            Ok(Completion::Placeholder {
                at,
                tag: Tag::Guest(command),
            }) => self.answer(cx, command, at, completion),
            Ok(Completion::Guest { at, tag } | Completion::Placeholder { at, tag }) => {
                if let Tag::Guest(command) = tag {
                    self.completed(cx, command, completion);
                }
                translated(completion, at)
            }
            Ok(Completion::Hidden(Tag::Mouse(hidden))) => {
                if completion.completion_code().known() == Some(CompletionCode::CommandAborted) {
                    // The command may have changed an endpoint's DMA pointer.
                    // Keep its memory until reset proves the controller no
                    // longer reaches it, rather than guessing its outcome.
                    self.mice.disable();
                    self.fail_stop(cx);
                    return Fate::Hide;
                }
                self.mouse_completed(cx, hidden, completion);
                Fate::Hide
            }
            Ok(Completion::Hidden(_) | Completion::Void(_)) => Fate::Hide,
            Ok(Completion::Stopped { report }) => {
                report.map_or(Fate::Hide, |at| translated(completion, at))
            }
            Err(error) => {
                if matches!(error, CommandError::UnrequestedAbort { .. }) {
                    self.mice.disable();
                }
                self.fail_stop(cx);
                return Fate::Hide;
            }
        };
        self.pump_commands(cx);
        fate
    }

    /// The guest command `command` completed as `completion` says: what it
    /// wrote reaches the guest's contexts, and what it changed the layer's
    /// view of the slot.
    fn completed<G: DmaSpace>(
        &mut self,
        cx: &Cx<'_, G>,
        command: GuestCommand,
        completion: CommandCompletionEventTrb,
    ) {
        let success = completion.completion_code().known() == Some(CompletionCode::Success);
        let slot = command.slot;
        match command.kind {
            Some(TrbType::EnableSlotCommand) if success => {
                self.controls.forget(completion.slot_id());
                if let Some(record) = self.slot_mut(completion.slot_id()) {
                    *record = Slot::new();
                }
            }
            Some(TrbType::DisableSlotCommand) => {
                self.publish(cx, slot, unit(0));
                if success {
                    self.release_slot(cx, slot, command.number);
                }
            }
            Some(TrbType::AddressDeviceCommand) => {
                self.publish(cx, slot, SLOT_AND_EP0);
                if success && let Some((at, dcs)) = command.dequeue {
                    self.re_seat(cx, slot, at, dcs);
                }
            }
            Some(TrbType::ConfigureEndpointCommand) => {
                if success {
                    // The endpoints it dropped or added are the guest's anew.
                    let until = Quiescence::Completed(CommandId::new(command.number));
                    self.release_mice(cx, slot, command.units - unit(0), until);
                }
                self.publish(cx, slot, command.units);
            }
            Some(TrbType::EvaluateContextCommand) => self.publish(cx, slot, SLOT_AND_EP0),
            Some(TrbType::StopEndpointCommand | TrbType::ResetEndpointCommand) => {
                self.publish(cx, slot, unit(command.endpoint));
                if command.endpoint == 1 {
                    self.re_seat_from_shadow(cx, slot);
                }
            }
            Some(TrbType::SetTrDequeuePointerCommand) => {
                self.publish(cx, slot, unit(command.endpoint));
                if command.endpoint == 1
                    && success
                    && let Some((at, dcs)) = command.dequeue
                {
                    self.re_seat(cx, slot, at, dcs);
                }
            }
            Some(TrbType::ResetDeviceCommand) => {
                if success {
                    // Every endpoint but the Default Control Endpoint is
                    // disabled, and the device is no longer configured
                    // (xHCI §4.6.11).
                    let until = Quiescence::Completed(CommandId::new(command.number));
                    self.release_mice(cx, slot, ALL_UNITS - SLOT_AND_EP0, until);
                    self.forget_mice(cx, slot);
                }
                self.publish(cx, slot, ALL_UNITS);
                if success {
                    self.re_seat_from_shadow(cx, slot);
                }
            }
            _ => {}
        }
    }

    /// The controller halted: its ring and the guest's stop, and every copy
    /// of a guest command not executed is abandoned (xHCI §5.4.1).
    pub(super) fn halted<G: DmaSpace>(&mut self, cx: &Cx<'_, G>) {
        // Events written before the halt are the guest's still.
        self.pump_all(cx);
        if !self.shadowing() {
            return;
        }
        let owes_stop = self.commands.as_ref().is_some_and(|commands| {
            commands.pending_stop.is_some() || commands.ring.guest_stop_pending()
        });
        if owes_stop && !self.can_publish_event(cx, 0) {
            // Halting with full event storage cannot preserve another stop
            // reply. Require reset rather than silently losing that reply.
            self.fail_stop(cx);
            return;
        }
        if let Some(commands) = &mut self.commands {
            match commands.ring.halted(cx.guest) {
                Ok(Some(at)) => self.report_stopped(cx, at),
                Ok(None) => {}
                Err(_) => {
                    self.fail_stop(cx);
                    return;
                }
            }
        }
        if !self.shadowing() {
            return;
        }
        self.arena.reclaim(crate::arena::Quiescence::Halted);
        self.set_phase(cx, Phase::Halted);
    }

    /// Tracks the current hidden head and any stop waiting on hidden work.
    /// Placement and retirement call this; no timer tick is needed to arm it.
    pub(super) fn time_command_head(&mut self, now: Nanos) {
        let active = matches!(self.phase, Phase::Running | Phase::Halting);
        let Some(commands) = &mut self.commands else {
            return;
        };
        if active && commands.ring.executing_hidden() {
            commands.hidden_since.get_or_insert(now);
        } else {
            commands.hidden_since = None;
        }
        if active && commands.ring.waiting_for_stop() {
            if commands.hidden_since.is_some() {
                commands.stopping_since.get_or_insert(now);
            }
        } else {
            commands.stopping_since = None;
        }
    }

    /// Recovers the controller when hidden command work remains unresolved.
    /// The observed head is the oldest unretired completion, so aborting it
    /// could instead abort a guest command hardware has already started.
    pub(super) fn time_commands<G: DmaSpace>(&mut self, cx: &Cx<'_, G>) {
        if self.command_deadline().is_none_or(|at| at > cx.now) {
            return;
        }
        // A halt or completion may already have happened without an arrival
        // being serviced. Give the rings one bounded chance to prove progress.
        self.observe_halt(cx);
        self.pump_all(cx);
        if self.command_deadline().is_some_and(|at| at <= cx.now) && self.held_back_by_guest() {
            // The completion may lie behind events the guest has not made
            // room for: the work waits on the guest, not on the controller.
            if let Some(commands) = &mut self.commands {
                commands.hidden_since = commands.hidden_since.map(|_| cx.now);
                commands.stopping_since = commands.stopping_since.map(|_| cx.now);
            }
            return;
        }
        if self.command_deadline().is_some_and(|at| at <= cx.now) {
            Census::count(&cx.shared.census().timeouts);
            self.mice.disable();
            log::warn!("xhci: hidden command work timed out; mouse takeover disabled until reboot");
            self.fail_stop(cx);
        }
    }

    /// When a command of the layer's own times out, if one is in flight.
    pub(super) fn command_deadline(&self) -> Option<Nanos> {
        if !matches!(self.phase, Phase::Running | Phase::Halting) {
            return None;
        }
        self.commands
            .as_ref()
            .and_then(|commands| {
                commands
                    .hidden_since
                    .into_iter()
                    .chain(commands.stopping_since)
                    .min()
            })
            .map(|since| since.saturating_add(HIDDEN_TIMEOUT))
    }

    /// The slot `id`, numbered from 1.
    pub(crate) fn slot_mut(&mut self, id: u8) -> Option<&mut Slot<A::Memory>> {
        self.slots.get_mut(usize::from(id).checked_sub(1)?)
    }

    /// Test hook: places `probes` No Ops of the layer's own.
    #[cfg(test)]
    pub(super) fn inject<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, probes: usize) {
        use crate::layout::NoOpCommandTrb;

        let Some(commands) = &mut self.commands else {
            return;
        };
        for _ in 0..probes {
            if commands
                .ring
                .queue(NoOpCommandTrb::typed().into_trb(), Tag::Probe)
                .is_err()
            {
                break;
            }
        }
        self.pump_commands(cx);
    }
}

/// The completion `completion` with its command pointer translated to `at`,
/// the guest's address of the command, for the guest to see.
pub(super) fn translated(completion: CommandCompletionEventTrb, at: Iova) -> Fate {
    match Ptr16::new(at) {
        Some(pointer) => Fate::Forward(completion.with_command_trb_pointer(pointer).into_trb()),
        None => Fate::Hide,
    }
}

/// The parts of the shadow state copying a command touches besides the ring.
struct Parts<'a, A: Arena> {
    /// The slots.
    slots: &'a mut [Slot<A::Memory>],
    /// The arena.
    arena: &'a mut A,
    /// The controller's Device Context Base Address Array.
    dcbaa: &'a Option<A::Memory>,
    /// The virtual registers.
    virt: &'a Virtual,
    /// The controller's geometry.
    geometry: &'a Geometry,
    /// The mice.
    mice: &'a mut Mice<A::Memory>,
}

/// How the guest command `command` is placed in the controller's ring, with
/// the commands of the layer's own it needs before it, the layer's commands
/// being numbered from `numbers` on; `None` if the state that needs could not
/// be set up.
fn copy<A: Arena, G: DmaSpace>(
    cx: &Cx<'_, G>,
    parts: &mut Parts<'_, A>,
    command: Trb,
    before: &mut Before<'_, Tag>,
    numbers: &mut u64,
) -> Option<Placement<Tag>> {
    let number = *numbers;
    *numbers += 1;
    let kind = command.trb_type().known();
    let mut guest = GuestCommand {
        kind,
        slot: 0,
        endpoint: 0,
        units: 0,
        dequeue: None,
        stream: 0,
        number,
    };
    match kind {
        Some(TrbType::AddressDeviceCommand) => {
            let address = AddressDeviceCommandTrb::from_trb(command);
            guest.slot = address.slot_id();
            let input = InputContext::new(
                address.input_context_pointer().iova(),
                parts.geometry.context_stride,
            )?;
            guest.dequeue = control_dequeue(cx.guest, input);
            parts.manage(cx, guest.slot)?;
        }
        Some(TrbType::ConfigureEndpointCommand) => {
            let configure = ConfigureEndpointCommandTrb::from_trb(command);
            guest.slot = configure.slot_id();
            guest.units = if configure.deconfigure() {
                ALL_UNITS
            } else {
                configured_units(cx.guest, configure.input_context_pointer().iova())
            };
        }
        Some(TrbType::StopEndpointCommand) => {
            let stop = StopEndpointCommandTrb::from_trb(command);
            (guest.slot, guest.endpoint) = (stop.slot_id(), stop.endpoint_id().get());
        }
        Some(TrbType::ResetEndpointCommand) => {
            let reset = ResetEndpointCommandTrb::from_trb(command);
            (guest.slot, guest.endpoint) = (reset.slot_id(), reset.endpoint_id().get());
        }
        Some(TrbType::SetTrDequeuePointerCommand) => {
            let set = SetTrDequeuePointerCommandTrb::from_trb(command);
            (guest.slot, guest.endpoint) = (set.slot_id(), set.endpoint_id().get());
            guest.dequeue = Some((set.new_tr_dequeue_pointer(), set.dequeue_cycle_state()));
            guest.stream = set.stream_id();
        }
        Some(TrbType::DisableSlotCommand) => {
            guest.slot = DisableSlotCommandTrb::from_trb(command).slot_id();
        }
        Some(TrbType::EvaluateContextCommand) => {
            guest.slot = EvaluateContextCommandTrb::from_trb(command).slot_id();
        }
        Some(TrbType::ResetDeviceCommand) => {
            guest.slot = ResetDeviceCommandTrb::from_trb(command).slot_id();
        }
        _ => {}
    }
    let endpoint_command = matches!(
        kind,
        Some(
            TrbType::StopEndpointCommand
                | TrbType::ResetEndpointCommand
                | TrbType::SetTrDequeuePointerCommand
        )
    );
    let slot_command = matches!(
        kind,
        Some(
            TrbType::ConfigureEndpointCommand
                | TrbType::DisableSlotCommand
                | TrbType::ResetDeviceCommand
                | TrbType::EvaluateContextCommand
        )
    );
    // A command for an endpoint the layer is taking over waits until the
    // takeover is over; one for an endpoint it emulates, the layer answers.
    // The endpoints a command releases are stopped first if they run: the
    // command finds them as the guest left them.
    let released = match kind {
        Some(TrbType::ConfigureEndpointCommand) => guest.units - unit(0),
        Some(TrbType::DisableSlotCommand) => ALL_UNITS,
        Some(TrbType::ResetDeviceCommand) => ALL_UNITS - SLOT_AND_EP0,
        _ => 0,
    };
    let claim = if endpoint_command {
        parts.mice.claim(guest.slot, guest.endpoint)
    } else if (slot_command && parts.mice.busy(guest.slot))
        || !parts
            .mice
            .stop_before(guest.slot, released, before, numbers)
    {
        Claim::Wait
    } else {
        Claim::Guest
    };

    Some(match claim {
        Claim::Guest => Placement::Command(command, Tag::Guest(guest)),
        Claim::Wait => Placement::Hold,
        Claim::Answer => Placement::Placeholder(Tag::Guest(guest)),
    })
}

impl<A: Arena> Parts<'_, A> {
    /// Makes slot `id` a managed one at its first Address Device: the
    /// controller writes an output Device Context of the layer's own, which
    /// the guest's named in its Device Context Base Address Array follows.
    fn manage<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, id: u8) -> Option<()> {
        let slot = self.slots.get_mut(usize::from(id).checked_sub(1)?)?;
        if slot.output.is_some() {
            return Some(());
        }
        let dcbaa = self.dcbaa.as_ref()?;
        slot.manage(
            cx.guest,
            &mut *self.arena,
            dcbaa,
            self.virt.dcbaap,
            self.geometry.context_stride,
            id,
        )
    }
}

/// Where the Default Control Endpoint's ring of the Input Context `input`
/// begins, with its cycle state: what Address Device gives the endpoint
/// (xHCI §4.6.5).
fn control_dequeue(guest: &impl DmaSpace, input: InputContext) -> Option<(Ptr16, bool)> {
    let first = EndpointId::new(1)?;
    let at = input.endpoint(first).checked_add(8)?;
    let mut bytes = [0; 8];
    guest.read(at, &mut bytes).ok()?;
    let dequeue = TrDequeuePointer::read_from_bytes(&bytes).ok()?;
    Some((dequeue.tr_dequeue_pointer(), dequeue.dequeue_cycle_state()))
}

/// The contexts a Configure Endpoint Command with the Input Context at
/// `input` writes: the Slot Context, and each added or dropped (xHCI §4.6.6).
fn configured_units(guest: &impl DmaSpace, input: Iova) -> u32 {
    let mut bytes = [0; 32];
    if guest.read(input, &mut bytes).is_err() {
        return ALL_UNITS;
    }
    let Ok(control) = InputControlContext::read_from_bytes(&bytes) else {
        return ALL_UNITS;
    };
    (1..32_u8)
        .filter(|&dci| {
            EndpointId::new(dci).is_some_and(|id| {
                control.dword0.drop_context_flags().contains(id)
                    || control.dword1.add_context_flags().contains(id)
            })
        })
        .fold(unit(0), |units, dci| units | unit(dci))
}
