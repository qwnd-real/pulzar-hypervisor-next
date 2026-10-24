//! The mice of one controller: their interrupt IN endpoints taken over from
//! the guest, and what the guest's accesses and the controller's events do
//! to them.
//!
//! An endpoint is taken over once the device's report descriptor (or its
//! boot protocol) shows a mouse and the endpoint runs: a Stop Endpoint
//! Command of the layer's own stops it, and if it stopped between TDs a Set
//! TR Dequeue Pointer Command points it at a private ring; if not, it is
//! started again and the takeover tried after its next completion. From
//! then on the guest's ring of the endpoint is the layer's to complete, and
//! the guest's commands for the endpoint are answered by the layer, each in
//! the place of a No Op that keeps its order among the controller's.
//!
//! # Invariants
//!
//! - While an endpoint is being taken over, its doorbell is the layer's and the
//!   guest's commands for its slot wait in the guest's ring.
//! - At most one command of the layer's own is in flight for an endpoint.
//! - The guest's context of an endpoint the layer emulates shows the endpoint
//!   as the guest sees it, never the private ring.

use alloc::{boxed::Box, sync::Arc};

use heapless::Vec;
use usb::hid::{FieldPlan, MouseSpec, Movement, ReportDescriptor};
use zerocopy::{FromBytes, IntoBytes};

use super::{
    Cx, Nanos, Phase, State,
    commands::{GuestCommand, Tag, translated, unit},
    describe::Handling,
    events::{COMMAND_EVENTS, Fate},
};
use crate::{
    DmaSpace, Iova,
    arena::{Class, CommandId, Quiescence},
    backend::Arena,
    device::Seen,
    layout::{
        CommandCompletionEventTrb, CompletionCode, Doorbell, EndpointContext, EndpointId,
        EndpointState, EndpointType, InterrupterTarget, Ptr16, ResetEndpointCommandTrb,
        SetTrDequeuePointerCommandTrb, SlotContext, StopEndpointCommandTrb, TrDequeuePointer,
        TransferEventTrb, TransferLength, Trb, TrbType, TrbView,
    },
    mmio::Commit,
    mouse::{
        complete::{Event, Source, Td},
        emulate::{Emulated, REPORT_BYTES, Report, ReportStorage, Side, StopStyle, Virtual},
        physical::{PHYSICAL_TDS, Physical, Run, Step, Taken},
        registry::Registry,
        takeover::{Stopped, classify},
        target::{MouseTarget, Owner, TargetId},
    },
    ring::{Before, Cursor, PrivateRing, RingMemory},
};

/// Endpoints of one controller the layer takes over at most.
pub(crate) const ENDPOINTS: usize = 8;

/// Mice one endpoint carries at most.
const ENDPOINT_TARGETS: usize = 4;

/// Times the layer tries to take an endpoint over before it leaves it to the
/// guest for as long as it is configured.
const ATTEMPTS: u8 = 8;

/// How long a completed stop may wait for its Transfer Event before recovery.
/// Half a second allows delayed event-ring service without holding the guest's
/// command ring until its multi-second command timeout.
const STOP_EVENT_GRACE: Nanos = 500_000_000;

/// Bytes of a private ring: a page.
const RING_BYTES: u64 = 4096;

/// Bytes of the buffers of a private ring: a page, shared by its TDs.
const BUFFER_BYTES: u64 = 4096;

/// Nanoseconds in the unit of an endpoint's Interval: 125 µs (xHCI Table
/// 6-12).
const INTERVAL_UNIT: u64 = 125_000;

/// The largest Interval an endpoint has: 2^15 units (xHCI Table 6-12).
const MAX_INTERVAL: u8 = 15;

/// Bytes into an Endpoint Context of its TR Dequeue Pointer (xHCI Figure
/// 6-3).
const TR_DEQUEUE_OFFSET: u64 = 8;

/// The registry a controller's mice are kept in, and the number the
/// controller is known by there.
#[derive(Clone)]
pub(crate) struct Herd {
    /// The registry.
    pub(crate) registry: Arc<Registry>,
    /// The controller's number.
    pub(crate) controller: u16,
}

impl core::fmt::Debug for Herd {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("Herd")
            .field("controller", &self.controller)
            .finish_non_exhaustive()
    }
}

/// A command of the layer's own for a mouse's endpoint.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hidden {
    /// The slot.
    slot: u8,
    /// The endpoint's Device Context Index.
    dci: u8,
    /// What it is for.
    purpose: Purpose,
    /// Its number, for the memory its completion frees.
    number: u64,
}

/// What a command of the layer's own for an endpoint is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    /// Stopping it to take it over.
    Quiesce,
    /// Pointing it at the private ring.
    Rehome,
    /// A step of the device's side: a stop, a reset, a Set TR Dequeue.
    Step,
}

/// Where taking an endpoint over is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    /// A Stop Endpoint Command of the layer's is in flight.
    Quiescing,
    /// A Set TR Dequeue Pointer Command of the layer's is in flight,
    /// pointing it at the private ring.
    Rehoming,
    /// The layer emulates it.
    Emulated,
    /// The guest's again, after a stop inside a TD: tried again after its
    /// next completion.
    Waiting,
    /// The guest's for as long as it is configured: it could not be taken
    /// over in as many tries as the layer makes.
    Refused,
}

/// An endpoint the layer emulates: the guest's view of it, the device's
/// side, and the mice it carries.
struct Mouse<M> {
    /// The endpoint as the guest sees it.
    emulated: Emulated,
    /// The device's side.
    physical: Physical<M>,
    /// The mice whose reports it carries.
    targets: Vec<TargetId, ENDPOINT_TARGETS>,
    /// The mouse whose report goes next.
    next: usize,
}

/// An endpoint the layer takes over, or tried to.
struct Owned<M> {
    /// The slot.
    slot: u8,
    /// The interface the endpoint belongs to.
    interface: u8,
    /// The endpoint's Device Context Index.
    dci: u8,
    /// Where taking it over is.
    hold: Hold,
    /// Tries so far.
    attempts: u8,
    /// Whether it completed a TD since it was given back: it may be tried
    /// again.
    retry: bool,
    /// Whether the guest rang its doorbell while it was taken over.
    doorbells: bool,
    /// The completion of the layer's Stop Endpoint Command.
    stopped_command: Option<CompletionCode>,
    /// The Transfer Event the stop generated.
    stopped_event: Option<TransferEventTrb>,
    /// When the stop's completion came, if it has.
    stopped_at: Option<Nanos>,
    /// The endpoint, once the layer has taken it over.
    mouse: Option<Mouse<M>>,
}

impl<M: RingMemory> Owned<M> {
    /// Whether the transfer is internal to this takeover or private ring.
    fn hides(&self, event: TransferEventTrb) -> bool {
        match self.hold {
            Hold::Quiescing => matches!(
                event.completion_code().known(),
                Some(
                    CompletionCode::Stopped
                        | CompletionCode::StoppedLengthInvalid
                        | CompletionCode::StoppedShortPacket
                )
            ),
            Hold::Rehoming | Hold::Emulated => self
                .mouse
                .as_ref()
                .is_some_and(|mouse| mouse.physical.owns(event)),
            Hold::Waiting | Hold::Refused => false,
        }
    }
}

/// The mice of one controller.
pub(crate) struct Mice<M> {
    /// The endpoints taken over, or tried.
    owned: Vec<Owned<M>, ENDPOINTS>,
    /// Report storage reserved during controller setup, one per endpoint.
    /// Taking or retiring an endpoint never allocates this backing storage.
    reports: Vec<Box<ReportStorage>, ENDPOINTS>,
    /// How the controller reports a stop at a TD it fetched and moved
    /// nothing of.
    style: StopStyle,
    /// Whether an endpoint may be ready to be taken over.
    looking: bool,
    /// Hidden work could not be resolved. Takeover stays disabled across
    /// guest resets until the hypervisor reboots.
    disabled: bool,
}

impl<M> Mice<M> {
    /// No mice.
    pub(crate) fn new() -> Self {
        Self {
            owned: Vec::new(),
            reports: (0..ENDPOINTS).map(|_| Box::default()).collect(),
            style: StopStyle::LengthInvalid,
            looking: false,
            disabled: false,
        }
    }

    /// An endpoint may be ready to be taken over: the layer looks at the
    /// next opportunity.
    pub(crate) const fn look(&mut self) {
        self.looking = true;
    }

    /// Disables future takeovers for this controller, including after guest
    /// resets. Existing DMA memory remains owned until controller recovery.
    pub(super) const fn disable(&mut self) {
        self.disabled = true;
        self.looking = false;
    }

    /// The place of endpoint `dci` of slot `slot`, if the layer takes it
    /// over or tried to.
    fn find(&self, slot: u8, dci: u8) -> Option<usize> {
        self.owned
            .iter()
            .position(|owned| owned.slot == slot && owned.dci == dci)
    }

    /// What becomes of a guest command for endpoint `dci` of slot `slot`.
    pub(crate) fn claim(&self, slot: u8, dci: u8) -> Claim {
        match self.find(slot, dci).map(|index| self.owned[index].hold) {
            Some(Hold::Quiescing | Hold::Rehoming) => Claim::Wait,
            Some(Hold::Emulated) => Claim::Answer,
            Some(Hold::Waiting | Hold::Refused) | None => Claim::Guest,
        }
    }

    /// What the layer does with endpoint `dci` of slot `slot`, and the state
    /// the guest sees of it where the layer emulates it.
    pub(crate) fn handling(&self, slot: u8, dci: u8) -> (Handling, Option<Virtual>) {
        let Some(owned) = self.find(slot, dci).map(|index| &self.owned[index]) else {
            return (Handling::Guest, None);
        };
        match owned.hold {
            Hold::Emulated => (
                Handling::Emulated,
                owned.mouse.as_ref().map(|mouse| mouse.emulated.state()),
            ),
            Hold::Waiting | Hold::Quiescing | Hold::Rehoming => (Handling::Taking, None),
            Hold::Refused => (Handling::Refused, None),
        }
    }

    /// How many endpoints the layer emulates.
    pub(crate) fn emulated(&self) -> u8 {
        u8::try_from(
            self.owned
                .iter()
                .filter(|owned| owned.hold == Hold::Emulated)
                .count(),
        )
        .unwrap_or(u8::MAX)
    }

    /// Whether an endpoint of slot `slot` is being taken over: commands for
    /// the slot wait.
    pub(crate) fn busy(&self, slot: u8) -> bool {
        self.owned.iter().any(|owned| {
            owned.slot == slot && matches!(owned.hold, Hold::Quiescing | Hold::Rehoming)
        })
    }

    /// When the layer next has to look at a takeover: the grace for the
    /// Transfer Event of a stop that completed, while one is still in it.
    pub(crate) fn deadline(&self) -> Option<Nanos> {
        if self.disabled {
            return None;
        }
        self.owned
            .iter()
            .filter(|owned| {
                owned.hold == Hold::Quiescing
                    && owned.stopped_command == Some(CompletionCode::Success)
                    && owned.stopped_event.is_none()
            })
            .filter_map(|owned| owned.stopped_at.map(|at| at + STOP_EVENT_GRACE))
            .min()
    }
}

impl<M: RingMemory> Mice<M> {
    /// Places a Stop Endpoint Command of the layer's own before the guest
    /// command being copied for each endpoint of slot `slot` that `units`
    /// names, the layer emulates and the controller runs: the guest's command
    /// releases them, and finds them as the guest left them, not busy (xHCI
    /// §4.6.4, §4.6.6, §4.6.11). The commands are numbered from `numbers` on.
    /// Returns whether all of them fit; if not, the guest command is to wait.
    pub(crate) fn stop_before(
        &mut self,
        slot: u8,
        units: u32,
        before: &mut Before<'_, Tag>,
        numbers: &mut u64,
    ) -> bool {
        for owned in &mut self.owned {
            let running = owned
                .mouse
                .as_ref()
                .is_some_and(|mouse| mouse.physical.run() == Run::Running);
            if owned.slot != slot || units & unit(owned.dci) == 0 || !running {
                continue;
            }
            let (Some(endpoint), Some(mouse)) = (EndpointId::new(owned.dci), &mut owned.mouse)
            else {
                continue;
            };
            let stop = StopEndpointCommandTrb::typed()
                .with_slot_id(slot)
                .with_endpoint_id(endpoint)
                .into_trb();
            let hidden = Hidden {
                slot,
                dci: owned.dci,
                purpose: Purpose::Step,
                number: *numbers,
            };
            if before.push(stop, Tag::Mouse(hidden)).is_err() {
                return false;
            }
            *numbers += 1;
            // The stop just placed is the step this asks for.
            let _ = mouse.physical.want(false);
        }
        true
    }
}

/// What becomes of a guest command for an endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Claim {
    /// It is the controller's to execute.
    Guest,
    /// It waits in the guest's ring until the takeover is over.
    Wait,
    /// The layer answers it.
    Answer,
}

/// The rest of the layer as an emulated endpoint sees it while it is served.
struct Through<'a, 'c, A: Arena, G> {
    /// The shadow state.
    state: &'a mut State<A>,
    /// The entry into the layer.
    cx: &'a Cx<'c, G>,
    /// The mice of the endpoint.
    targets: &'a [TargetId],
    /// The mouse whose report goes next.
    next: &'a mut usize,
}

impl<A: Arena, G: DmaSpace> Side for Through<'_, '_, A, G> {
    fn room(&self, events: &[Event]) -> bool {
        self.state.can_make(events.len())
    }

    fn event(&mut self, event: Event) {
        let slot = usize::from(event.interrupter.get());
        self.state.make_event(self.cx, slot, event.event.into_trb());
    }

    fn report(&mut self) -> Option<Report> {
        let herd = self.cx.shared.herd.get()?;
        let count = self.targets.len();
        for _ in 0..count {
            let id = *self.targets.get(*self.next % count)?;
            *self.next = (*self.next + 1) % count;
            let now = self.cx.now;
            if let Some(Some(encoded)) = herd.registry.with(id, |target| target.emit(now)) {
                return Report::from_slice(&encoded.report).ok();
            }
        }
        None
    }
}

impl<A: Arena> State<A> {
    /// The guest rang the doorbell of endpoint `dci` of slot `slot`: what
    /// becomes of it, if the endpoint is the layer's.
    pub(super) fn mouse_doorbell<G: DmaSpace>(
        &mut self,
        cx: &Cx<'_, G>,
        slot: u8,
        dci: u8,
    ) -> Option<Commit> {
        let index = self.mice.find(slot, dci)?;
        let owned = &mut self.mice.owned[index];
        match owned.hold {
            Hold::Quiescing | Hold::Rehoming => {
                // Kept for once the endpoint has an owner again.
                owned.doorbells = true;
                Some(Commit::Done)
            }
            Hold::Emulated => {
                let restarted = owned
                    .mouse
                    .as_mut()
                    .is_some_and(|mouse| mouse.emulated.doorbell());
                if restarted {
                    // Running before any of its events (xHCI §4.8.3).
                    self.publish(cx, slot, unit(dci));
                }
                self.drive(cx, index);
                self.serve(cx, index);
                Some(Commit::Done)
            }
            Hold::Waiting | Hold::Refused => None,
        }
    }

    /// Whether `event` is consumed internally, without a forwarded event.
    pub(super) fn hides_mouse_event(&self, event: TransferEventTrb) -> bool {
        self.mice
            .find(event.slot_id(), event.endpoint_id().get())
            .is_some_and(|index| self.mice.owned[index].hides(event))
    }

    /// `event`, a Transfer Event, passes the pump: what becomes of it, if it
    /// is one of an endpoint the layer takes over.
    pub(super) fn mouse_event<G: DmaSpace>(
        &mut self,
        cx: &Cx<'_, G>,
        event: TransferEventTrb,
    ) -> Option<Fate> {
        let (slot, dci) = (event.slot_id(), event.endpoint_id().get());
        let Some(index) = self.mice.find(slot, dci) else {
            // An endpoint that completes runs: one of a mouse may be taken
            // over now.
            self.mice.looking |= self.carries_mice(slot, dci);
            return None;
        };
        let owned = &mut self.mice.owned[index];
        match owned.hold {
            Hold::Quiescing if owned.hides(event) => {
                owned.stopped_event = Some(event);
                self.join(cx, index);
                if matches!(self.mice.owned[index].hold, Hold::Waiting | Hold::Refused) {
                    self.pump_commands(cx);
                }
                Some(Fate::Hide)
            }
            Hold::Rehoming | Hold::Emulated if owned.hides(event) => {
                self.device_event(cx, index, event);
                Some(Fate::Hide)
            }
            Hold::Waiting => {
                owned.retry = true;
                self.mice.looking = true;
                None
            }
            // Older guest TDs can complete on another interrupter after
            // takeover (xHCI section 4.17); only private-ring events hide.
            Hold::Quiescing | Hold::Rehoming | Hold::Emulated | Hold::Refused => None,
        }
    }

    /// A command of the layer's own for a mouse's endpoint completed as
    /// `completion` says.
    pub(super) fn mouse_completed<G: DmaSpace>(
        &mut self,
        cx: &Cx<'_, G>,
        hidden: Hidden,
        completion: CommandCompletionEventTrb,
    ) {
        let code = completion
            .completion_code()
            .known()
            .unwrap_or(CompletionCode::Invalid);
        let Some(index) = self.mice.find(hidden.slot, hidden.dci) else {
            return;
        };
        match hidden.purpose {
            Purpose::Quiesce => {
                let owned = &mut self.mice.owned[index];
                owned.stopped_command = Some(code);
                owned.stopped_at = Some(cx.now);
                self.join(cx, index);
            }
            Purpose::Rehome if code == CompletionCode::Success => self.rehomed(cx, index),
            Purpose::Rehome => {
                // The command had no effect: the endpoint is where the stop
                // left it, on the guest's ring.
                let until = Quiescence::Completed(CommandId::new(hidden.number));
                if let Some(mouse) = self.mice.owned[index].mouse.take() {
                    self.retire_mouse(mouse, until);
                }
                self.arena.reclaim(until);
                self.failed(cx, index, true);
            }
            Purpose::Step => {
                let step = self.mice.owned[index]
                    .mouse
                    .as_mut()
                    .map(|mouse| mouse.physical.completed(code));
                match step {
                    Some(Ok(Some(step))) => self.enact(cx, index, step),
                    Some(Ok(None)) => self.drive(cx, index),
                    Some(Err(_)) => self.fail_stop(cx),
                    None => {}
                }
            }
        }
    }

    /// The No Op holding the place of `command`, a guest command for an
    /// endpoint the layer emulates, completed as `completion` says, the
    /// command being at `at` in the guest's ring: the layer answers it, with
    /// the events it generates first.
    pub(super) fn answer<G: DmaSpace>(
        &mut self,
        cx: &Cx<'_, G>,
        command: GuestCommand,
        at: Iova,
        completion: CommandCompletionEventTrb,
    ) -> Fate {
        if completion.completion_code().known() == Some(CompletionCode::CommandAborted) {
            // Aborted at the guest's request, the command had no effect.
            return translated(completion, at);
        }
        let (slot, dci) = (command.slot, command.endpoint);
        let fallback = self.slot_interrupter(slot);
        let style = self.mice.style;
        let Some(index) = self
            .mice
            .find(slot, dci)
            .filter(|&index| self.mice.owned[index].hold == Hold::Emulated)
        else {
            // A command is answered by the layer only for an endpoint it
            // emulates, and stays so until a later command completes.
            self.fail_stop(cx);
            return Fate::Hide;
        };
        let Some(mouse) = self.mice.owned[index].mouse.as_mut() else {
            self.fail_stop(cx);
            return Fate::Hide;
        };
        let (code, event) = match command.kind {
            Some(TrbType::StopEndpointCommand) => {
                let Ok(answer) = mouse.emulated.stop(cx.guest, style, fallback) else {
                    self.fail_stop(cx);
                    return Fate::Hide;
                };
                answer
            }
            Some(TrbType::SetTrDequeuePointerCommand) => {
                let (pointer, dcs) = command.dequeue.unwrap_or((Ptr16::NULL, false));
                (
                    mouse.emulated.set_dequeue(pointer, dcs, command.stream),
                    None,
                )
            }
            Some(TrbType::ResetEndpointCommand) => (mouse.emulated.reset(), None),
            _ => (CompletionCode::TrbError, None),
        };
        if !self.can_make(COMMAND_EVENTS) {
            self.fail_stop(cx);
            return Fate::Hide;
        }
        if let Some(event) = event {
            self.make_event(
                cx,
                usize::from(event.interrupter.get()),
                event.event.into_trb(),
            );
        }
        if code == CompletionCode::Success {
            self.publish(cx, slot, unit(dci));
        }
        self.drive(cx, index);
        let Some(pointer) = Ptr16::new(at) else {
            self.fail_stop(cx);
            return Fate::Hide;
        };
        let answer = completion
            .with_command_trb_pointer(pointer)
            .with_completion_code(code.into())
            .with_slot_id(slot);
        self.make_event(cx, 0, answer.into_trb());
        Fate::Hide
    }

    /// What the guest's context of endpoint `dci` of slot `slot` shows, if
    /// the layer takes it over: its EP State, and its TR Dequeue Pointer
    /// unless the controller's is the guest's still.
    pub(super) fn mouse_view(&self, slot: u8, dci: u8) -> Option<(EndpointState, Option<Cursor>)> {
        let owned = &self.mice.owned[self.mice.find(slot, dci)?];
        match (owned.hold, &owned.mouse) {
            // Stopped by the layer, Running to the guest; the pointer the
            // controller stored is on the guest's ring.
            (Hold::Quiescing, _) => Some((EndpointState::Running, None)),
            (Hold::Rehoming | Hold::Emulated, Some(mouse)) => Some((
                mouse.emulated.state().state(),
                Some(mouse.emulated.cursor()),
            )),
            _ => None,
        }
    }

    /// Makes the device's side of every endpoint the layer emulates follow
    /// the guest's endpoint and the controller: the controller stopping or
    /// starting changes whether it runs.
    pub(super) fn drive_mice<G: DmaSpace>(&mut self, cx: &Cx<'_, G>) {
        for index in 0..self.mice.owned.len() {
            if self.mice.owned[index].hold == Hold::Emulated {
                self.drive(cx, index);
            }
        }
    }

    /// Serves every endpoint the layer emulates: the reports there are
    /// complete the guest's TDs.
    pub(super) fn serve_mice<G: DmaSpace>(&mut self, cx: &Cx<'_, G>) {
        for index in 0..self.mice.owned.len() {
            if self.mice.owned[index].hold == Hold::Emulated {
                self.serve(cx, index);
            }
        }
    }

    /// The first moment an endpoint the layer emulates has a report for a TD
    /// of the guest's.
    pub(super) fn mice_moment(&self, herd: Option<&Herd>) -> Option<Nanos> {
        let herd = herd?;
        self.mice
            .owned
            .iter()
            .filter_map(|owned| {
                owned
                    .mouse
                    .as_ref()
                    .filter(|_| owned.hold == Hold::Emulated)
            })
            .filter(|mouse| mouse.emulated.ready())
            .filter_map(|mouse| {
                if mouse.emulated.holds_reports() {
                    return Some(0);
                }
                mouse
                    .targets
                    .iter()
                    .filter_map(|id| herd.registry.with(*id, |target| target.next_report()))
                    .flatten()
                    .min()
            })
            .min()
    }

    /// Takes over the endpoints of mice that are ready to be, if any may be.
    pub(super) fn look_for_mice<G: DmaSpace>(&mut self, cx: &Cx<'_, G>) {
        if self.mice.disabled
            || !self.mice.looking
            || self.phase != Phase::Running
            || self.commands.is_none()
            || cx.shared.herd.get().is_none()
        {
            return;
        }
        self.mice.looking = false;
        for index in 0..self.slots.len() {
            let Ok(slot) = u8::try_from(index + 1) else {
                continue;
            };
            let record = &self.slots[index];
            if record.output.is_none() {
                continue;
            }
            let mut endpoints: Vec<(u8, u8), ENDPOINTS> = Vec::new();
            for interface in record.device.interfaces() {
                if let Some(dci) = record.device.interrupt_in(interface) {
                    let _ = endpoints.push((interface, dci));
                }
            }
            for (interface, dci) in endpoints {
                self.try_takeover(cx, slot, interface, dci);
            }
        }
    }

    /// The device of slot `slot` showed `seen` of its mice: the layer speaks
    /// for those its report descriptor describes, or for its boot mouse once
    /// the guest uses the boot protocol, and follows how the guest set them.
    pub(super) fn seen<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, slot: u8, seen: Seen) {
        let Some(herd) = cx.shared.herd.get().cloned() else {
            return;
        };
        match seen {
            Seen::Nothing => {}
            Seen::Report(interface) => {
                let known = self
                    .slot_mut(slot)
                    .is_some_and(|record| record.device.targets(interface).next().is_some());
                if !known {
                    self.adopt_reported(&herd, slot, interface);
                }
                self.track(&herd, slot, interface);
            }
            Seen::Class(interface) => {
                let Some(record) = self.slot_mut(slot) else {
                    return;
                };
                let boot = record.device.boot_mouse(interface)
                    && record.device.evidence().protocol(interface) == Some(usb::Protocol::Boot);
                if record.device.targets(interface).next().is_none() && boot {
                    let owner = Owner {
                        controller: herd.controller,
                        slot,
                        interface,
                    };
                    if let Some(id) = herd
                        .registry
                        .create(|id| MouseTarget::new(id, owner, None, true))
                        && !record.device.adopt(interface, id)
                    {
                        herd.registry.remove(id);
                    }
                    self.mice.looking = true;
                }
                self.track(&herd, slot, interface);
            }
            Seen::Configured => self.forget_targets(&herd, slot),
        }
    }

    /// Lets go of every endpoint of slot `slot` whose Device Context Index
    /// `units` names, a command that dropped or reset them having completed;
    /// the memory of each is free once `until` has happened.
    pub(super) fn release_mice<G: DmaSpace>(
        &mut self,
        cx: &Cx<'_, G>,
        slot: u8,
        units: u32,
        until: Quiescence,
    ) {
        let mut index = 0;
        while index < self.mice.owned.len() {
            let owned = &self.mice.owned[index];
            if owned.slot != slot || units & unit(owned.dci) == 0 {
                index += 1;
                continue;
            }
            let owned = self.mice.owned.swap_remove(index);
            cx.shared.watch(slot, owned.dci, false);
            if let Some(mouse) = owned.mouse {
                // The controller left the private ring's address in the
                // context it disabled, which the guest's copy is to show as
                // the guest's own ring: where the guest's endpoint was.
                self.scrub(slot, owned.dci, mouse.emulated.cursor());
                Self::detach(cx, &mouse);
                self.retire_mouse(mouse, until);
            }
        }
        self.arena.reclaim(until);
        self.mice.looking = true;
    }

    /// Slot `slot`'s device is no longer what it was: the layer speaks for
    /// none of its mice.
    pub(super) fn forget_mice<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, slot: u8) {
        if let Some(herd) = cx.shared.herd.get().cloned() {
            self.forget_targets(&herd, slot);
        }
    }

    /// Lets go of every mouse of the controller, whose memory is free once
    /// `until` has happened.
    pub(super) fn tear_down_mice<G>(&mut self, cx: &Cx<'_, G>, until: Quiescence) {
        for owned in core::mem::take(&mut self.mice.owned) {
            if let Some(mouse) = owned.mouse {
                self.retire_mouse(mouse, until);
            }
        }
        if let Some(herd) = cx.shared.herd.get().cloned() {
            for index in 0..self.slots.len() {
                for (_, id) in self.slots[index].device.abandon() {
                    herd.registry.remove(id);
                }
            }
        }
        self.mice.looking = false;
    }

    /// Whether endpoint `dci` of slot `slot` is the interrupt IN endpoint of
    /// an interface whose mice the layer speaks for.
    fn carries_mice(&mut self, slot: u8, dci: u8) -> bool {
        self.slot_mut(slot).is_some_and(|record| {
            record
                .device
                .interfaces()
                .any(|interface| record.device.interrupt_in(interface) == Some(dci))
        })
    }

    /// Makes targets of the mice that interface `interface` of slot
    /// `slot`'s device reports, as its report descriptor, in the scratch
    /// descriptor, describes them.
    fn adopt_reported(&mut self, herd: &Herd, slot: u8, interface: u8) {
        let Self { slots, scratch, .. } = self;
        let Some(record) = slots.get_mut(usize::from(slot).wrapping_sub(1)) else {
            return;
        };
        let owner = Owner {
            controller: herd.controller,
            slot,
            interface,
        };
        let descriptor: &ReportDescriptor = scratch;
        let mice = descriptor
            .mice()
            .filter(|mouse: &MouseSpec| mouse.movement == Movement::Relative);
        let mut primary = true;
        for mouse in mice {
            let Ok(plan) = FieldPlan::new(descriptor, mouse) else {
                continue;
            };
            let first = primary;
            let Some(id) = herd
                .registry
                .create(|id| MouseTarget::new(id, owner, Some(plan), first))
            else {
                break;
            };
            if !record.device.adopt(interface, id) {
                herd.registry.remove(id);
                break;
            }
            primary = false;
        }
        self.mice.looking = true;
    }

    /// Makes the mice of interface `interface` of slot `slot` follow what the
    /// guest set the interface to.
    fn track(&mut self, herd: &Herd, slot: u8, interface: u8) {
        let Some(record) = self.slot_mut(slot) else {
            return;
        };
        for id in record.device.targets(interface) {
            herd.registry
                .with(id, |target| target.track(record.device.evidence()));
        }
    }

    /// The layer speaks for none of slot `slot`'s mice any more.
    fn forget_targets(&mut self, herd: &Herd, slot: u8) {
        if let Some(record) = self.slot_mut(slot) {
            for (_, id) in record.device.abandon() {
                herd.registry.remove(id);
            }
        }
    }

    /// Starts taking endpoint `dci` of slot `slot`, interface `interface`'s
    /// interrupt IN endpoint, over, if it is ready to be: Running, with no
    /// command for its slot in flight.
    fn try_takeover<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, slot: u8, interface: u8, dci: u8) {
        let existing = self.mice.find(slot, dci);
        if let Some(index) = existing {
            let owned = &self.mice.owned[index];
            if owned.hold != Hold::Waiting || !owned.retry {
                return;
            }
        } else if self.mice.owned.is_full() {
            return;
        }
        let ready = self.endpoint_context(slot, dci).is_some_and(|context| {
            context.dword0.endpoint_state().known() == Some(EndpointState::Running)
                && context.dword1.endpoint_type() == EndpointType::InterruptIn
        });
        if !ready {
            return;
        }
        let pending = self.commands.as_ref().is_some_and(|commands| {
            commands.ring.pending().any(|tag| match tag {
                Tag::Guest(command) => command.slot == slot,
                Tag::Mouse(hidden) => hidden.slot == slot,
                #[cfg(test)]
                Tag::Probe => false,
            })
        });
        if pending {
            // Tried again once the commands complete.
            self.mice.looking = true;
            return;
        }
        let Some(endpoint) = EndpointId::new(dci) else {
            return;
        };
        let stop = StopEndpointCommandTrb::typed()
            .with_slot_id(slot)
            .with_endpoint_id(endpoint)
            .into_trb();
        let owned = Owned {
            slot,
            interface,
            dci,
            hold: Hold::Quiescing,
            attempts: existing.map_or(0, |index| self.mice.owned[index].attempts),
            retry: false,
            doorbells: false,
            stopped_command: None,
            stopped_event: None,
            stopped_at: None,
            mouse: None,
        };
        let index = if let Some(index) = existing {
            self.mice.owned[index] = owned;
            index
        } else {
            if self.mice.owned.push(owned).is_err() {
                return;
            }
            self.mice.owned.len() - 1
        };
        cx.shared.watch(slot, dci, true);
        self.queue_hidden(cx, index, Purpose::Quiesce, stop);
    }

    /// The stop of a takeover completed: the takeover goes on where the stop
    /// left the endpoint, once the Transfer Event the stop generated proves
    /// that none of a guest TD's data has moved (xHCI §4.6.9, Table 4-2).
    fn join<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, index: usize) {
        let owned = &self.mice.owned[index];
        let (slot, dci) = (owned.slot, owned.dci);
        match (owned.stopped_command, owned.stopped_event) {
            (Some(CompletionCode::Success), Some(event)) => {
                let Some(dequeue) = self.endpoint_context(slot, dci).map(|context| {
                    Cursor::new(
                        context.tr_dequeue.tr_dequeue_pointer(),
                        context.tr_dequeue.dequeue_cycle_state(),
                    )
                }) else {
                    self.failed(cx, index, true);
                    return;
                };
                match classify(cx.guest, Some(event), dequeue) {
                    Stopped::Between { at, style } => {
                        if let Some(style) = style {
                            self.mice.style = style;
                        }
                        self.rehome(cx, index, at);
                    }
                    Stopped::Inside => self.failed(cx, index, true),
                }
            }
            // The endpoint did not stop: it had halted or stopped meanwhile,
            // and the guest sees to it. Where the stop's event came anyway,
            // the endpoint did stop and the layer rings it back to life before
            // it leaves, so a guest that does not ring it is not left with a
            // stopped endpoint it believes to run.
            (Some(code), event) if code != CompletionCode::Success => {
                self.failed(cx, index, event.is_some());
            }
            _ => {}
        }
    }

    /// Recovers once when a completed stop lost its Transfer Event. Without
    /// it, neither rehoming nor restarting can identify a later Stop event
    /// as the layer's instead of the guest's, so the guest must reset the
    /// controller before using it again.
    pub(super) fn time_mice<G: DmaSpace>(&mut self, cx: &Cx<'_, G>) {
        if self
            .mice
            .deadline()
            .is_none_or(|deadline| deadline > cx.now)
        {
            return;
        }
        // Give every ring its bounded pump budget before deciding that the
        // event is missing. A full guest ring still cannot authorize takeover.
        self.pump_all(cx);
        if self.shadowing() && self.held_back_by_guest() {
            // The event may lie behind events the guest has not made room
            // for: the grace starts again once it reads its rings.
            for owned in &mut self.mice.owned {
                if owned.stopped_at.is_some() {
                    owned.stopped_at = Some(cx.now);
                }
            }
            return;
        }
        if self.shadowing()
            && self
                .mice
                .deadline()
                .is_some_and(|deadline| deadline <= cx.now)
        {
            self.mice.disable();
            log::warn!(
                "xhci: a Stop transfer event is missing; mouse takeover disabled until reboot"
            );
            self.fail_stop(cx);
        }
    }

    /// A try at taking endpoint `index` over came to nothing: it is the
    /// guest's again, the doorbell rung if `restart` undoes a stop of the
    /// layer's own, and the takeover is tried again after its next
    /// completion — never after [`ATTEMPTS`] tries.
    fn failed<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, index: usize, restart: bool) {
        self.give_back(cx, index, restart);
        let owned = &mut self.mice.owned[index];
        owned.attempts += 1;
        if owned.attempts >= ATTEMPTS {
            owned.hold = Hold::Refused;
        }
    }

    /// Gives endpoint `index` back to the guest, its doorbell rung if
    /// `restart` or if the guest rang it meanwhile.
    fn give_back<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, index: usize, restart: bool) {
        let owned = &mut self.mice.owned[index];
        let (slot, dci) = (owned.slot, owned.dci);
        if restart || owned.doorbells {
            let _ = cx.hc.ring(slot, Doorbell::new().with_db_target(dci));
        }
        owned.hold = Hold::Waiting;
        owned.retry = false;
        owned.doorbells = false;
        owned.stopped_command = None;
        owned.stopped_event = None;
        owned.stopped_at = None;
        cx.shared.watch(slot, dci, false);
    }

    /// The stop left endpoint `index` between TDs, the guest's next at `at`:
    /// it is given a private ring, which a Set TR Dequeue Pointer Command
    /// points it at.
    fn rehome<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, index: usize, at: Cursor) {
        let Some(mouse) = self.build_mouse(cx, index, at) else {
            self.failed(cx, index, true);
            return;
        };
        let owned = &self.mice.owned[index];
        let (slot, dci) = (owned.slot, owned.dci);
        let Some(endpoint) = EndpointId::new(dci) else {
            return;
        };
        let command = SetTrDequeuePointerCommandTrb::typed()
            .with_slot_id(slot)
            .with_endpoint_id(endpoint)
            .with_new_tr_dequeue_pointer(mouse.physical.start())
            .with_dequeue_cycle_state(true)
            .into_trb();
        let owned = &mut self.mice.owned[index];
        owned.mouse = Some(mouse);
        owned.hold = Hold::Rehoming;
        self.queue_hidden(cx, index, Purpose::Rehome, command);
    }

    /// A private ring and the guest's view for endpoint `index`, the guest's
    /// next TD at `at`; `None` if the memory or the endpoint's contexts are
    /// not there.
    fn build_mouse<G: DmaSpace>(
        &mut self,
        cx: &Cx<'_, G>,
        index: usize,
        at: Cursor,
    ) -> Option<Mouse<A::Memory>> {
        let owned = &self.mice.owned[index];
        let (slot, dci, interface) = (owned.slot, owned.dci, owned.interface);
        let context = self.endpoint_context(slot, dci)?;
        let max_packet = context.dword1.max_packet_size();
        let behind_tt = self
            .slot_context(slot)
            .is_some_and(|context| context.dword2.parent_hub_slot_id() != 0);
        let herd = cx.shared.herd.get()?;
        let targets: Vec<TargetId, ENDPOINT_TARGETS> = self
            .slot_mut(slot)?
            .device
            .targets(interface)
            .take(ENDPOINT_TARGETS)
            .collect();
        // TDs like the guest's own, or until it has one, as long as the
        // longest report rounded up to whole packets.
        let (length, interrupter) = if let Ok(Some(td)) = Td::read(cx.guest, at) {
            let interrupter = td.first().map(|(_, target)| target);
            (td.length(), interrupter.unwrap_or_default())
        } else {
            let longest = targets
                .iter()
                .filter_map(|id| {
                    herd.registry
                        .with(*id, |target| target.plan().map(FieldPlan::length))
                        .flatten()
                })
                .max()
                .unwrap_or(usize::from(max_packet));
            let packet = usize::from(max_packet.max(1));
            let length =
                u32::try_from(longest.next_multiple_of(packet)).unwrap_or(u32::from(REPORT_BYTES));
            (length, InterrupterTarget::default())
        };
        let length = TransferLength::new(length.clamp(1, u32::from(REPORT_BYTES)))?;
        let ring = self.arena.alloc(Class::PrivateRing, RING_BYTES).ok()?;
        let Ok(buffers) = self.arena.alloc(Class::PrivateRing, BUFFER_BYTES) else {
            self.discard(ring);
            return None;
        };
        let Ok(ring) = PrivateRing::new(ring, buffers, PHYSICAL_TDS, length, interrupter) else {
            return None;
        };
        let source = Source {
            slot,
            dci: EndpointId::new(dci)?,
        };
        let parse_all = cx.hc.capabilities().parameters1.parse_all_event_data();
        let Some(storage) = self.mice.reports.pop() else {
            let (ring, buffers) = ring.into_memory();
            self.discard(ring);
            self.discard(buffers);
            return None;
        };
        Some(Mouse {
            emulated: Emulated::new(source, at, max_packet, parse_all, storage),
            physical: Physical::new(ring, behind_tt),
            targets,
            next: 0,
        })
    }

    /// The private ring of endpoint `index` is the endpoint's: the layer
    /// emulates it from here on.
    fn rehomed<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, index: usize) {
        let (slot, dci) = (self.mice.owned[index].slot, self.mice.owned[index].dci);
        // 2^Interval units of 125 µs (xHCI Table 6-12).
        let interval = self.endpoint_context(slot, dci).map(|context| {
            INTERVAL_UNIT * 2_u64.pow(u32::from(context.dword0.interval().min(MAX_INTERVAL)))
        });
        let owned = &mut self.mice.owned[index];
        owned.hold = Hold::Emulated;
        if let (Some(herd), Some(mouse)) = (cx.shared.herd.get(), &owned.mouse) {
            for id in &mouse.targets {
                herd.registry.with(*id, |target| target.attach(interval));
            }
        }
        self.publish(cx, slot, unit(dci));
        self.drive(cx, index);
        self.serve(cx, index);
    }

    /// Endpoint `index`'s device took `event`.
    fn device_event<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, index: usize, event: TransferEventTrb) {
        let mut report = [0; REPORT_BYTES as usize];
        let Some(mouse) = self.mice.owned[index].mouse.as_mut() else {
            return;
        };
        let Ok(taken) = mouse.physical.take(event, &mut report) else {
            self.fail_stop(cx);
            return;
        };
        match taken {
            Taken::Report(bytes) => {
                mouse.emulated.recovered();
                if let Some(report) = report.get(..bytes) {
                    deliver(cx, mouse, report);
                }
                self.serve(cx, index);
            }
            Taken::Stopped => {}
            Taken::Error(code) => {
                let queued = mouse.emulated.has_td(cx.guest);
                let retry = if queued {
                    None
                } else {
                    mouse.physical.retry(code)
                };
                if let Some(step) = retry {
                    self.enact(cx, index, step);
                } else {
                    if let Some(mouse) = self.mice.owned[index].mouse.as_mut() {
                        mouse.emulated.charge(code);
                    }
                    self.serve(cx, index);
                }
            }
        }
    }

    /// Serves endpoint `index`: the reports there are complete the guest's
    /// TDs, and its context follows if it stopped.
    fn serve<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, index: usize) {
        let Some(mut mouse) = self.mice.owned[index].mouse.take() else {
            return;
        };
        let served = {
            let mut side = Through {
                state: self,
                cx,
                targets: &mouse.targets,
                next: &mut mouse.next,
            };
            mouse.emulated.serve(cx.guest, &mut side)
        };
        let (slot, dci) = (self.mice.owned[index].slot, self.mice.owned[index].dci);
        self.mice.owned[index].mouse = Some(mouse);
        match served {
            Ok(served) if served.stopped => {
                self.publish(cx, slot, unit(dci));
                self.drive(cx, index);
            }
            Ok(_) => {
                if let Some(mouse) = self.mice.owned[index].mouse.as_mut()
                    && self.phase == Phase::Running
                    && mouse.emulated.wants_device()
                    && room_for_reports(cx, mouse)
                {
                    // Servicing the guest may make room after all private
                    // TDs drained, leaving no device event to refill them.
                    match mouse.physical.refill() {
                        Ok(true) => {
                            let _ = cx.hc.ring(slot, Doorbell::new().with_db_target(dci));
                        }
                        Ok(false) => {}
                        Err(_) => self.fail_stop(cx),
                    }
                }
            }
            Err(error) => {
                log::warn!("xhci: a mouse's ring cannot be read: {error}");
                self.fail_stop(cx);
            }
        }
    }

    /// Makes the device's side of endpoint `index` run if the guest's does,
    /// with no error waiting for a TD, and the controller runs; or be still
    /// otherwise.
    fn drive<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, index: usize) {
        let running = self.phase == Phase::Running;
        let Some(mouse) = self.mice.owned[index].mouse.as_mut() else {
            return;
        };
        let wanted = running && mouse.emulated.wants_device();
        match mouse.physical.want(wanted) {
            Ok(Some(step)) => self.enact(cx, index, step),
            Ok(None) => {}
            Err(_) => self.fail_stop(cx),
        }
    }

    /// Takes `step` for endpoint `index`'s device side.
    fn enact<G: DmaSpace>(&mut self, cx: &Cx<'_, G>, index: usize, step: Step) {
        let owned = &self.mice.owned[index];
        let (slot, dci) = (owned.slot, owned.dci);
        let Some(endpoint) = EndpointId::new(dci) else {
            return;
        };
        let command: Trb = match step {
            Step::Doorbell => {
                let _ = cx.hc.ring(slot, Doorbell::new().with_db_target(dci));
                return;
            }
            Step::Stop => StopEndpointCommandTrb::typed()
                .with_slot_id(slot)
                .with_endpoint_id(endpoint)
                .into_trb(),
            Step::Reset => ResetEndpointCommandTrb::typed()
                .with_slot_id(slot)
                .with_endpoint_id(endpoint)
                .into_trb(),
            Step::Dequeue { start } => SetTrDequeuePointerCommandTrb::typed()
                .with_slot_id(slot)
                .with_endpoint_id(endpoint)
                .with_new_tr_dequeue_pointer(start)
                .with_dequeue_cycle_state(true)
                .into_trb(),
        };
        self.queue_hidden(cx, index, Purpose::Step, command);
    }

    /// Queues `command`, a command of the layer's own for endpoint `index`
    /// for `purpose`, and places it.
    fn queue_hidden<G: DmaSpace>(
        &mut self,
        cx: &Cx<'_, G>,
        index: usize,
        purpose: Purpose,
        command: Trb,
    ) {
        let owned = &self.mice.owned[index];
        let hidden = Hidden {
            slot: owned.slot,
            dci: owned.dci,
            purpose,
            number: self.next_command,
        };
        self.next_command += 1;
        let queued = self
            .commands
            .as_mut()
            .is_some_and(|commands| commands.ring.queue(command, Tag::Mouse(hidden)).is_ok());
        if !queued {
            // One command at most is in flight for each endpoint, fewer than
            // the ring queues.
            self.fail_stop(cx);
            return;
        }
        self.pump_commands(cx);
    }

    /// The mice of `mouse` no longer have an endpoint serving them.
    fn detach<G>(cx: &Cx<'_, G>, mouse: &Mouse<A::Memory>) {
        if let Some(herd) = cx.shared.herd.get() {
            for id in &mouse.targets {
                herd.registry.with(*id, |target| target.attach(None));
            }
        }
    }

    /// Retires the memory of `mouse`'s private ring, to be handed out again
    /// once `until` has happened.
    fn retire_mouse(&mut self, mouse: Mouse<A::Memory>, until: Quiescence) {
        let _ = self.mice.reports.push(mouse.emulated.into_storage());
        let (ring, buffers) = mouse.physical.into_memory();
        self.arena.retire(ring, until);
        self.arena.retire(buffers, until);
    }

    /// Hands `memory`, which the controller was never given, back at once.
    pub(super) fn discard(&mut self, memory: A::Memory) {
        let until = Quiescence::Completed(CommandId::new(self.next_command));
        self.next_command += 1;
        self.arena.retire(memory, until);
        self.arena.reclaim(until);
    }

    /// The Endpoint Context of endpoint `dci` of slot `slot` as the
    /// controller wrote it.
    fn endpoint_context(&mut self, slot: u8, dci: u8) -> Option<EndpointContext> {
        let stride = self.geometry.context_stride.bytes();
        let output = self.slot_mut(slot)?.output.as_ref()?;
        let at = output.shadow.iova().checked_add(u64::from(dci) * stride)?;
        let mut bytes = [0; 32];
        output.shadow.read(at, &mut bytes).ok()?;
        EndpointContext::read_from_bytes(&bytes).ok()
    }

    /// Writes `cursor` as the TR Dequeue Pointer of endpoint `dci` of slot
    /// `slot` in the output context the controller writes, which it no
    /// longer does for that endpoint: it was disabled, and is written anew
    /// only when the endpoint is added again.
    fn scrub(&mut self, slot: u8, dci: u8, cursor: Cursor) {
        let stride = self.geometry.context_stride.bytes();
        let Some(output) = self
            .slot_mut(slot)
            .and_then(|record| record.output.as_ref())
        else {
            return;
        };
        let Some(at) = output
            .shadow
            .iova()
            .checked_add(u64::from(dci) * stride + TR_DEQUEUE_OFFSET)
        else {
            return;
        };
        let dequeue = TrDequeuePointer::new()
            .with_tr_dequeue_pointer(Ptr16::containing(cursor.at()))
            .with_dequeue_cycle_state(cursor.ccs());
        let _ = output.shadow.write(at, dequeue.as_bytes());
    }

    /// The Slot Context of slot `slot` as the controller wrote it.
    fn slot_context(&mut self, slot: u8) -> Option<SlotContext> {
        let output = self.slot_mut(slot)?.output.as_ref()?;
        let mut bytes = [0; 32];
        output.shadow.read(output.shadow.iova(), &mut bytes).ok()?;
        SlotContext::read_from_bytes(&bytes).ok()
    }

    /// The interrupter the events of slot `slot` that no TRB names go to.
    fn slot_interrupter(&mut self, slot: u8) -> InterrupterTarget {
        self.slot_context(slot)
            .map_or(InterrupterTarget::default(), |context| {
                context.dword2.interrupter_target()
            })
    }
}

/// Hands `report`, one the device sent, to the mouse of `mouse` it belongs
/// to, or keeps it for the guest as it is if it is none of theirs.
fn deliver<M, G>(cx: &Cx<'_, G>, mouse: &mut Mouse<M>, report: &[u8]) {
    if report.is_empty() {
        return;
    }
    let herd = cx.shared.herd.get();
    let owner = mouse.targets.iter().copied().find(|id| {
        herd.and_then(|herd| herd.registry.with(*id, |target| target.owns(report)))
            .unwrap_or(false)
    });
    match (owner, herd) {
        (Some(id), Some(herd)) => {
            // Room was kept for the change the report may bring.
            let _ = herd.registry.with(id, |target| target.ingest(report));
        }
        _ => {
            let _ = mouse.emulated.forward(report);
        }
    }
}

/// Whether `mouse` has room for whatever the device's TDs in flight may
/// bring: if not, no TD is queued, and the device keeps its data as it would
/// with none queued.
fn room_for_reports<M, G>(cx: &Cx<'_, G>, mouse: &Mouse<M>) -> bool {
    let tds = usize::from(PHYSICAL_TDS);
    let herd = cx.shared.herd.get();
    mouse.emulated.room() >= tds
        && mouse.targets.iter().all(|id| {
            herd.and_then(|herd| herd.registry.with(*id, |target| target.room() >= tds))
                .unwrap_or(true)
        })
}
