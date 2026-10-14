//! When two recordings observed the same, and the deviations of the shadow
//! layer from a bare controller that loosen what "the same" means.
//!
//! 1. Events: per Event Ring, in order, every field.
//! 2. Output Device Contexts: per slot and context, as the event sequence
//!    implies or lagging behind it (xHCI §4.8.3), as [`contexts`] states.
//! 3. Registers read, in order.
//! 4. Buffers read, in order.
//! 5. Interrupts: interrupter, time and the events taken before each, in order;
//!    and within each run, no message sooner after its interrupter's last one
//!    than the moderation interval allows (xHCI §4.17.2).

use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    vec::Vec,
};
use core::fmt::Write as _;

use zerocopy::FromBytes;

use super::{
    DEFAULT_INTERVAL, INTERRUPTER_BYTES, INTERRUPTER_SETS, INTERRUPTERS, Interrupt, Mark,
    Moderation, Read, Recording,
};
use crate::{
    layout::{
        CommandCompletionEventTrb, CompletionCode, EndpointContext, EndpointState,
        InterrupterManagement, PortStatusChangeEventTrb, ResidualLength, TransferEventTrb, Trb,
        TrbView, UsbStatus,
    },
    sim::Nanos,
};

/// The ways the shadow layer may differ from a bare controller, each named for
/// the difference it allows.
///
/// A *timing* deviation changes when things happen, not what: under one,
/// events of independent sources (the commands, each endpoint, each port) may
/// interleave differently on a ring, registers are compared one by one as the
/// values each went through, buffers address by address, and interrupts are
/// not compared across the runs, though each run still keeps its moderation
/// intervals. Some deviations need nothing of the comparison: the reference
/// device is scripted to behave as the emulation does, or only the device can
/// tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Relaxation {
    /// Event Ring Full pauses the controller later than bare metal, so data
    /// moves while the guest's ring is full. Timing.
    EventRingFullPause,
    /// Synthetic reports come on a 1 ms grid. Timing.
    SyntheticReportGrid,
    /// Hidden events load the moderation counter, so that an interrupt may
    /// come up to IMODI later. Timing.
    HiddenEventModeration,
    /// Spurious interrupts. An interrupt after which the driver took no event
    /// of its interrupter before the next, and the register reads that
    /// answered only such interrupts, are not compared.
    SpuriousInterrupts,
    /// Output contexts are updated at event boundaries. Rule 2 lets a context
    /// lag as xHCI §4.8.3 does, which is all this needs.
    ContextAtEventBoundary,
    /// Guest commands wait behind hidden ones. Timing.
    CommandsWaitBehindHidden,
    /// Physical errors with no guest TD are charged to the next TD or absorbed
    /// by a Soft Retry. Timing.
    ErrorsWithoutTd,
    /// An emulated Stop event follows the controller's observed style: Stopped
    /// and Stopped - Length Invalid compare equal, lengths and all.
    EmulatedStopStyle,
    /// A zero-length packet follows a report that is an exact multiple of the
    /// packet size. The reference device sends it too.
    ExactMultipleZlp,
    /// `GET_REPORT(Input)` returns the device's true state. The reference
    /// device answers the same.
    GetReportState,
    /// Save and restore are not supported. SSS, RSS and SRE are not compared,
    /// and the runs are compared only up to the first read of USBSTS in the
    /// second run with SRE set where the first run's read has it clear.
    SaveRestore,
    /// An inconsistency the layer detects shows as HCE. The runs are compared
    /// only up to the first read of USBSTS in the second run with HCE set where
    /// the first run's read has it clear.
    LayerInconsistency,
    /// Emulated commands complete when their placeholder does. Timing.
    EmulatedCommandTiming,
    /// A capped shadow event ring pauses the controller earlier. Timing.
    CappedShadowRing,
    /// An endpoint with no guest TD is still polled, which only the device
    /// sees.
    PollingWithoutTd,
}

impl Relaxation {
    /// Every deviation.
    pub(crate) const ALL: [Self; 15] = [
        Self::EventRingFullPause,
        Self::SyntheticReportGrid,
        Self::HiddenEventModeration,
        Self::SpuriousInterrupts,
        Self::ContextAtEventBoundary,
        Self::CommandsWaitBehindHidden,
        Self::ErrorsWithoutTd,
        Self::EmulatedStopStyle,
        Self::ExactMultipleZlp,
        Self::GetReportState,
        Self::SaveRestore,
        Self::LayerInconsistency,
        Self::EmulatedCommandTiming,
        Self::CappedShadowRing,
        Self::PollingWithoutTd,
    ];

    /// Whether the deviation changes only when things happen.
    pub(crate) const fn is_timing(self) -> bool {
        matches!(
            self,
            Self::EventRingFullPause
                | Self::SyntheticReportGrid
                | Self::HiddenEventModeration
                | Self::CommandsWaitBehindHidden
                | Self::ErrorsWithoutTd
                | Self::EmulatedCommandTiming
                | Self::CappedShadowRing
        )
    }
}

/// The rules an equivalence is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rule {
    /// The events of a ring.
    Events,
    /// The Output Device Contexts.
    Contexts,
    /// The registers read.
    Registers,
    /// The buffers read.
    Buffers,
    /// The interrupts delivered.
    Interrupts,
}

/// The first thing two recordings disagree on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Difference {
    /// The rule it breaks.
    pub(crate) rule: Rule,
    /// What the rule compared there: a ring, a context, a register.
    pub(crate) place: String,
    /// Where in the sequence compared.
    pub(crate) index: usize,
    /// What the first run observed.
    pub(crate) first: String,
    /// What the second run observed.
    pub(crate) second: String,
}

/// Describes `difference` for a failed assertion.
pub(crate) fn describe(difference: &Difference) -> String {
    let mut text = String::new();
    write!(
        text,
        "{:?} differs at {} {}: {} against {}",
        difference.rule, difference.place, difference.index, difference.first, difference.second
    )
    .expect("a string");
    text
}

/// Compares `first` and `second` rule by rule, as loosened by the
/// `relaxations`, and returns the first difference.
pub(crate) fn equivalent(
    first: &Recording,
    second: &Recording,
    relaxations: &[Relaxation],
) -> Result<(), Difference> {
    let allows = |relaxation| relaxations.contains(&relaxation);
    let timing = relaxations.iter().any(|relaxation| relaxation.is_timing());
    let save_restore = allows(Relaxation::SaveRestore);
    let spurious = allows(Relaxation::SpuriousInterrupts);
    let (first, second) = cut(
        first,
        second,
        save_restore,
        allows(Relaxation::LayerInconsistency),
    );
    events(
        &first,
        &second,
        timing,
        allows(Relaxation::EmulatedStopStyle),
    )?;
    contexts(&first, &second)?;
    let masks = Masks {
        timing,
        save_restore,
    };
    registers(&first, &second, masks, spurious)?;
    buffers(&first, &second, timing)?;
    interrupts(&first, &second, timing, spurious)
}

/// Finds the first place `a` and `b` differ, in what `place` names.
fn compare<T: PartialEq + core::fmt::Debug>(
    rule: Rule,
    place: &str,
    a: &[T],
    b: &[T],
) -> Result<(), Difference> {
    let shown =
        |item: Option<&T>| item.map_or_else(|| String::from("nothing"), |item| format!("{item:?}"));
    for index in 0..a.len().max(b.len()) {
        if a.get(index) != b.get(index) {
            return Err(Difference {
                rule,
                place: String::from(place),
                index,
                first: shown(a.get(index)),
                second: shown(b.get(index)),
            });
        }
    }
    Ok(())
}

/// `values` with each run of equal values made one.
fn dedup<T: PartialEq>(values: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut kept: Vec<T> = Vec::new();
    for value in values {
        if kept.last() != Some(&value) {
            kept.push(value);
        }
    }
    kept
}

/// Offset of USBSTS in the operational registers.
const USBSTS: u64 = 0x04;

/// Nanoseconds in a moderation interval (xHCI Table 5-39).
const MODERATION_TICK: Nanos = 250;

/// The position in `recording`'s order of its `index`th observation of
/// `kind`, or the end of the order if it has fewer.
fn mark_of(recording: &Recording, kind: Mark, index: usize) -> usize {
    recording
        .order
        .iter()
        .enumerate()
        .filter(|(_, mark)| **mark == kind)
        .nth(index)
        .map_or(recording.order.len(), |(position, _)| position)
}

/// USBSTS, if `read` is a read of it in `recording`.
fn status_of(recording: &Recording, read: &Read) -> Option<UsbStatus> {
    let usbsts = recording.layout.operational + USBSTS;
    (read.offset == usbsts && read.bytes == 4)
        .then(|| UsbStatus::from_bits(u32::try_from(read.value).unwrap_or(0)))
}

/// The two runs up to where the second shows a status the first does not,
/// when a deviation lets the layer end a run so: SRE for
/// [`Relaxation::SaveRestore`], HCE for [`Relaxation::LayerInconsistency`].
fn cut(
    first: &Recording,
    second: &Recording,
    save_restore: bool,
    inconsistency: bool,
) -> (Recording, Recording) {
    let flagged = |recording: &Recording, index: usize| {
        recording
            .registers
            .get(index)
            .and_then(|read| status_of(recording, read))
            .is_some_and(|status| {
                (save_restore && status.save_restore_error())
                    || (inconsistency && status.host_controller_error())
            })
    };
    let found =
        (0..second.registers.len()).find(|&index| flagged(second, index) && !flagged(first, index));
    match found {
        Some(index) => (
            first.prefix(mark_of(first, Mark::Register, index)),
            second.prefix(mark_of(second, Mark::Register, index)),
        ),
        None => (first.clone(), second.clone()),
    }
}

/// What generated an event, for a ring whose sources may interleave
/// differently.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    /// The Command Ring.
    Commands,
    /// An endpoint, by slot and Device Context Index.
    Endpoint(u8, u8),
    /// A root hub port.
    Port(u8),
    /// Anything else, by TRB Type.
    Other(u8),
}

impl Source {
    /// What generated `event`.
    fn of(event: Trb) -> Self {
        if let Some(transfer) = event.view::<TransferEventTrb>() {
            Self::Endpoint(transfer.slot_id(), transfer.endpoint_id().get())
        } else if event.view::<CommandCompletionEventTrb>().is_some() {
            Self::Commands
        } else if let Some(port) = event.view::<PortStatusChangeEventTrb>() {
            Self::Port(port.port_id())
        } else {
            Self::Other(event.trb_type().get())
        }
    }
}

/// `event`, a Stopped or Stopped - Length Invalid Transfer Event made the same
/// whichever it is ([`Relaxation::EmulatedStopStyle`]).
fn stop_normalised(event: Trb) -> Trb {
    let Some(transfer) = event.view::<TransferEventTrb>() else {
        return event;
    };
    match transfer.completion_code().known() {
        Some(CompletionCode::Stopped | CompletionCode::StoppedLengthInvalid) => transfer
            .with_completion_code(CompletionCode::Stopped.into())
            .with_trb_transfer_length(ResidualLength::default())
            .into_trb(),
        _ => event,
    }
}

/// Rule 1.
fn events(
    first: &Recording,
    second: &Recording,
    timing: bool,
    stop_style: bool,
) -> Result<(), Difference> {
    let rings: BTreeSet<u16> = first
        .events
        .keys()
        .chain(second.events.keys())
        .copied()
        .collect();
    for ring in rings {
        let of = |recording: &Recording| -> Vec<Trb> {
            recording.events.get(&ring).map_or_else(Vec::new, |events| {
                events
                    .iter()
                    .map(|event| {
                        if stop_style {
                            stop_normalised(*event)
                        } else {
                            *event
                        }
                    })
                    .collect()
            })
        };
        let (a, b) = (of(first), of(second));
        if !timing {
            compare(Rule::Events, &format!("ring {ring}"), &a, &b)?;
            continue;
        }
        let sources: BTreeSet<Source> =
            a.iter().chain(&b).map(|event| Source::of(*event)).collect();
        for source in sources {
            let pick = |events: &[Trb]| -> Vec<Trb> {
                events
                    .iter()
                    .copied()
                    .filter(|event| Source::of(*event) == source)
                    .collect()
            };
            compare(
                Rule::Events,
                &format!("ring {ring} {source:?}"),
                &pick(&a),
                &pick(&b),
            )?;
        }
    }
    Ok(())
}

/// A value of one context, its TR Dequeue Pointer cleared unless it is
/// defined; `None` before the context was first seen.
type Value = Option<Vec<u8>>;

/// The EP State an Endpoint Context `value` shows; none for a Slot Context.
fn state_of(value: &Value, unit: usize) -> Option<EndpointState> {
    let bytes = value.as_ref().filter(|_| unit != 0)?;
    let (context, _) = EndpointContext::read_from_prefix(bytes).ok()?;
    context.dword0.endpoint_state().known()
}

/// Context `unit` of the Output Device Context `bytes`, its TR Dequeue
/// Pointer cleared unless the endpoint is Stopped or Halted: it is undefined
/// in any other state (xHCI Table 6-10).
fn unit_of(bytes: &[u8], unit: usize) -> Value {
    let stride = bytes.len() / 32;
    let mut value = bytes.get(unit * stride..(unit + 1) * stride)?.to_vec();
    let state = state_of(&Some(value.clone()), unit);
    if unit != 0 && !matches!(state, Some(EndpointState::Stopped | EndpointState::Halted)) {
        value[8..16].fill(0);
    }
    Some(value)
}

/// `value` in a few words: EP State and TR Dequeue Pointer for an Endpoint
/// Context, the first bytes of a Slot Context.
fn show(value: &Value, unit: usize) -> String {
    let Some(bytes) = value else {
        return String::from("none");
    };
    if unit == 0 {
        return format!("{:02x?}", &bytes[..16]);
    }
    let dequeue = bytes
        .get(8..16)
        .and_then(|bytes| <[u8; 8]>::try_from(bytes).ok())
        .map_or(0, u64::from_le_bytes);
    format!("{:?}@{dequeue:#x}", state_of(value, unit))
}

/// The EP State a Transfer Event's `code` implies (xHCI §4.8.3).
fn implied_by(code: CompletionCode) -> Option<EndpointState> {
    match code {
        CompletionCode::StallError
        | CompletionCode::UsbTransactionError
        | CompletionCode::BabbleDetectedError
        | CompletionCode::SplitTransactionError => Some(EndpointState::Halted),
        CompletionCode::TrbError => Some(EndpointState::Error),
        CompletionCode::Stopped
        | CompletionCode::StoppedLengthInvalid
        | CompletionCode::StoppedShortPacket => Some(EndpointState::Stopped),
        _ => None,
    }
}

/// One context of one slot through a run, by boundary: the number of events
/// the driver had taken.
struct History {
    /// Each value it took, from the boundary it was noted at.
    values: Vec<(usize, Value)>,
    /// The boundaries at which a command's completion settled it.
    settled: Vec<usize>,
    /// The EP States the events and doorbells imply, from the boundary they
    /// apply at.
    implied: Vec<(usize, EndpointState)>,
    /// Events taken in all.
    end: usize,
}

impl History {
    /// Context `unit` of slot `slot` through `recording`, whose events in the
    /// order taken are `taken`.
    fn of(recording: &Recording, taken: &[(u16, Trb)], slot: u8, unit: usize) -> Self {
        let mut values: Vec<(usize, Value)> = Vec::new();
        for snapshot in recording
            .contexts
            .iter()
            .filter(|snapshot| snapshot.slot == slot)
        {
            let value = unit_of(&snapshot.bytes, unit);
            if values.last().is_none_or(|(_, last)| *last != value) {
                values.push((snapshot.after, value));
            }
        }
        let settled = recording
            .settled
            .iter()
            .filter(|settled| settled.slot == slot && settled.units[unit])
            .map(|settled| settled.after)
            .collect();
        let mut implied: Vec<(usize, EndpointState)> = Vec::new();
        if unit != 0 {
            implied.extend(taken.iter().enumerate().filter_map(|(index, (_, event))| {
                let transfer = event.view::<TransferEventTrb>()?;
                let ours =
                    transfer.slot_id() == slot && usize::from(transfer.endpoint_id().get()) == unit;
                let state = implied_by(transfer.completion_code().known()?)?;
                ours.then_some((index + 1, state))
            }));
            // A doorbell restarts a Stopped endpoint once it is rung.
            implied.extend(
                recording
                    .doorbells
                    .iter()
                    .filter(|doorbell| {
                        doorbell.slot == slot && usize::from(doorbell.target) == unit
                    })
                    .map(|doorbell| (doorbell.after + 1, EndpointState::Running)),
            );
        }
        Self {
            values,
            settled,
            implied,
            end: taken.len(),
        }
    }

    /// The value at boundary `at`.
    fn at(&self, at: usize) -> Value {
        self.values
            .iter()
            .rev()
            .find(|(after, _)| *after <= at)
            .and_then(|(_, value)| value.clone())
    }

    /// The boundaries window `window` runs from, exclusive, and to.
    fn window(&self, window: usize) -> (usize, usize) {
        let start = window
            .checked_sub(1)
            .and_then(|previous| self.settled.get(previous))
            .copied()
            .unwrap_or(0);
        let end = self.settled.get(window).copied().unwrap_or(self.end);
        (start, end)
    }

    /// The values of the window from `start` to `end`: the one it opens with,
    /// then each it took.
    fn values_in(&self, start: usize, end: usize) -> Vec<Value> {
        dedup(
            core::iter::once(self.at(start)).chain(
                self.values
                    .iter()
                    .filter(|(after, _)| start < *after && *after <= end)
                    .map(|(_, value)| value.clone()),
            ),
        )
    }

    /// The states implied in the window from `start` to `end`.
    fn implied_in(&self, start: usize, end: usize) -> impl Iterator<Item = EndpointState> + '_ {
        self.implied
            .iter()
            .filter(move |(at, _)| start < *at && *at <= end)
            .map(|(_, state)| *state)
    }

    /// Rule 2 for this context against `other`'s.
    fn compare(&self, other: &Self, slot: u8, unit: usize) -> Result<(), Difference> {
        let place = format!("slot {slot} context {unit}");
        let differ = |index: usize, first: String, second: String| Difference {
            rule: Rule::Contexts,
            place: place.clone(),
            index,
            first,
            second,
        };
        let shown = |values: &[Value]| -> String {
            let words: Vec<String> = values.iter().map(|value| show(value, unit)).collect();
            words.join(", ")
        };
        if self.settled.len() != other.settled.len() {
            return Err(differ(
                self.end,
                format!("settled {} times", self.settled.len()),
                format!("settled {} times", other.settled.len()),
            ));
        }
        let windows = self.settled.len() + 1;
        for window in 0..windows {
            let (a_start, a_end) = self.window(window);
            let (b_start, b_end) = other.window(window);
            // The completion that opens the window settled the context.
            let (a_settled, b_settled) = (self.at(a_start), other.at(b_start));
            if window > 0 && a_settled != b_settled {
                return Err(differ(
                    a_start,
                    show(&a_settled, unit),
                    show(&b_settled, unit),
                ));
            }
            let mut implied: Vec<EndpointState> = Vec::new();
            for state in self
                .implied_in(a_start, a_end)
                .chain(other.implied_in(b_start, b_end))
            {
                if !implied.contains(&state) {
                    implied.push(state);
                }
            }
            let (a, b) = (
                self.values_in(a_start, a_end),
                other.values_in(b_start, b_end),
            );
            let free =
                |value: &Value| state_of(value, unit).is_some_and(|state| implied.contains(&state));
            let reduce =
                |values: &[Value]| dedup(values.iter().filter(|value| !free(value)).cloned());
            let (left, right) = (reduce(&a), reduce(&b));
            let last = window + 1 == windows;
            let agree =
                left == right || (last && (left.starts_with(&right) || right.starts_with(&left)));
            if !agree {
                return Err(differ(a_start, shown(&a), shown(&b)));
            }
            // A state either run may skip shows the same context where both
            // show it.
            for state in &implied {
                let with = |values: &[Value]| -> BTreeSet<Vec<u8>> {
                    values
                        .iter()
                        .filter(|value| state_of(value, unit) == Some(*state))
                        .filter_map(Clone::clone)
                        .collect()
                };
                let (left, right) = (with(&a), with(&b));
                if !left.is_empty() && !right.is_empty() && left != right {
                    return Err(differ(a_start, shown(&a), shown(&b)));
                }
            }
        }
        Ok(())
    }
}

/// Rule 2, for each context of each slot: the Slot Context, and the Endpoint
/// Context of each DCI.
///
/// A context is compared as the values it went through, its TR Dequeue
/// Pointer looked at only while its EP State is Stopped or Halted (xHCI Table
/// 6-10). Where a Command Completion Event's command wrote a context, both
/// runs show it current once they took that event: those events split each
/// context's values into windows, and at each of them the two runs show the
/// same value. Within a window the two runs went through the same values,
/// however far behind the events either was, but for the EP States the
/// window's events and doorbells imply (§4.8.3: Halted for a Stall, Babble,
/// USB Transaction or Split Transaction Error, Error for a TRB Error, Stopped
/// for a Stopped event, Running for a doorbell): a run may show such a state
/// or skip it, and where both show it they show the same context. In the last
/// window, which no command closes, one run may not have caught up yet: its
/// values are the start of the other's.
fn contexts(first: &Recording, second: &Recording) -> Result<(), Difference> {
    let slots: BTreeSet<u8> = first
        .contexts
        .iter()
        .chain(&second.contexts)
        .map(|snapshot| snapshot.slot)
        .collect();
    let (a, b) = (first.taken(), second.taken());
    for slot in slots {
        for unit in 0..32 {
            let other = History::of(second, &b, slot, unit);
            History::of(first, &a, slot, unit).compare(&other, slot, unit)?;
        }
    }
    Ok(())
}

/// What a timing deviation and [`Relaxation::SaveRestore`] leave out of the
/// registers read.
#[derive(Clone, Copy, Debug)]
struct Masks {
    /// A timing deviation: USBSTS's EINT and IMAN's IP, which follow the
    /// interrupts.
    timing: bool,
    /// Save and restore: USBSTS's SSS, RSS and SRE.
    save_restore: bool,
}

/// A register read as rule 3 compares it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    /// USBSTS, by its bits; a bit left out of the comparison is `None`.
    Status {
        /// HCH.
        halted: bool,
        /// HSE.
        system_error: bool,
        /// EINT.
        interrupt: Option<bool>,
        /// PCD.
        port_change: bool,
        /// SSS.
        saving: Option<bool>,
        /// RSS.
        restoring: Option<bool>,
        /// SRE.
        save_restore_error: Option<bool>,
        /// CNR.
        not_ready: bool,
        /// HCE.
        controller_error: bool,
    },
    /// An interrupter's IMAN, by its bits; IP is `None` where it is left out.
    Management {
        /// IP.
        pending: Option<bool>,
        /// IE.
        enable: bool,
    },
    /// Any other register, by its value.
    Value(u64),
}

/// The registers `recording` read, as rule 3 compares them: offset, bytes and
/// what was seen.
fn reads(recording: &Recording, masks: Masks, spurious: bool) -> Vec<(u64, u64, Seen)> {
    let answered = if spurious {
        Spurious::of(recording).reads
    } else {
        BTreeSet::new()
    };
    let interrupters = recording.layout.runtime + INTERRUPTERS;
    let unless = |masked: bool, bit: bool| (!masked).then_some(bit);
    recording
        .registers
        .iter()
        .enumerate()
        .filter(|(index, _)| !answered.contains(index))
        .map(|(_, read)| {
            let iman = read
                .offset
                .checked_sub(interrupters)
                .is_some_and(|relative| {
                    relative % INTERRUPTER_BYTES == 0
                        && relative < INTERRUPTER_SETS * INTERRUPTER_BYTES
                });
            let seen = if let Some(status) = status_of(recording, read) {
                Seen::Status {
                    halted: status.hc_halted(),
                    system_error: status.host_system_error(),
                    interrupt: unless(masks.timing, status.event_interrupt()),
                    port_change: status.port_change_detect(),
                    saving: unless(masks.save_restore, status.save_state_status()),
                    restoring: unless(masks.save_restore, status.restore_state_status()),
                    save_restore_error: unless(masks.save_restore, status.save_restore_error()),
                    not_ready: status.controller_not_ready(),
                    controller_error: status.host_controller_error(),
                }
            } else if iman && read.bytes == 4 {
                let management =
                    InterrupterManagement::from_bits(u32::try_from(read.value).unwrap_or(0));
                Seen::Management {
                    pending: unless(masks.timing, management.interrupt_pending()),
                    enable: management.interrupt_enable(),
                }
            } else {
                Seen::Value(read.value)
            };
            (read.offset, read.bytes, seen)
        })
        .collect()
}

/// Rule 3.
fn registers(
    first: &Recording,
    second: &Recording,
    masks: Masks,
    spurious: bool,
) -> Result<(), Difference> {
    let (a, b) = (
        reads(first, masks, spurious),
        reads(second, masks, spurious),
    );
    if !masks.timing {
        return compare(Rule::Registers, "in order", &a, &b);
    }
    let places: BTreeSet<(u64, u64)> = a
        .iter()
        .chain(&b)
        .map(|(offset, bytes, _)| (*offset, *bytes))
        .collect();
    for place in places {
        let seen = |reads: &[(u64, u64, Seen)]| {
            dedup(
                reads
                    .iter()
                    .filter(|(offset, bytes, _)| (*offset, *bytes) == place)
                    .map(|(_, _, seen)| *seen),
            )
        };
        compare(
            Rule::Registers,
            &format!("offset {:#x}", place.0),
            &seen(&a),
            &seen(&b),
        )?;
    }
    Ok(())
}

/// Rule 4.
fn buffers(first: &Recording, second: &Recording, timing: bool) -> Result<(), Difference> {
    if !timing {
        return compare(Rule::Buffers, "in order", &first.buffers, &second.buffers);
    }
    let addresses: BTreeSet<u64> = first
        .buffers
        .iter()
        .chain(&second.buffers)
        .map(|(at, _)| *at)
        .collect();
    for address in addresses {
        let of = |recording: &Recording| -> Vec<Vec<u8>> {
            recording
                .buffers
                .iter()
                .filter(|(at, _)| *at == address)
                .map(|(_, bytes)| bytes.clone())
                .collect()
        };
        compare(
            Rule::Buffers,
            &format!("buffer {address:#x}"),
            &of(first),
            &of(second),
        )?;
    }
    Ok(())
}

/// The interrupts of a run after which the driver took no event of their
/// interrupter before its next interrupt, and the register reads that
/// answered only such interrupts: those right after them, before anything
/// else was observed ([`Relaxation::SpuriousInterrupts`]).
struct Spurious {
    /// The interrupts, by index.
    interrupts: BTreeSet<usize>,
    /// The register reads, by index.
    reads: BTreeSet<usize>,
}

impl Spurious {
    /// Those of `recording`.
    fn of(recording: &Recording) -> Self {
        // Each observation, with its index among those of its kind.
        let mut counts: BTreeMap<u8, usize> = BTreeMap::new();
        let marks: Vec<(Mark, usize)> = recording
            .order
            .iter()
            .map(|mark| {
                let kind = match mark {
                    Mark::Interrupt => 0,
                    Mark::Register => 1,
                    _ => 2,
                };
                let count = counts.entry(kind).or_default();
                let index = *count;
                *count += 1;
                (*mark, index)
            })
            .collect();
        let interrupter = |index: usize| {
            recording
                .interrupts
                .get(index)
                .map(|interrupt| interrupt.interrupter)
        };
        let mut interrupts = BTreeSet::new();
        for (position, (mark, index)) in marks.iter().enumerate() {
            let Some(own) = interrupter(*index).filter(|_| *mark == Mark::Interrupt) else {
                continue;
            };
            let answered = marks[position + 1..]
                .iter()
                .take_while(|(mark, index)| {
                    !(*mark == Mark::Interrupt && interrupter(*index) == Some(own))
                })
                .any(|(mark, _)| *mark == Mark::Event(own));
            if !answered {
                interrupts.insert(*index);
            }
        }
        let mut reads = BTreeSet::new();
        let mut position = 0;
        while position < marks.len() {
            if marks[position].0 != Mark::Interrupt {
                position += 1;
                continue;
            }
            let start = position;
            while marks
                .get(position)
                .is_some_and(|(mark, _)| *mark == Mark::Interrupt)
            {
                position += 1;
            }
            let empty = marks[start..position]
                .iter()
                .all(|(_, index)| interrupts.contains(index));
            while let Some((Mark::Register, index)) = marks.get(position) {
                if empty {
                    reads.insert(*index);
                }
                position += 1;
            }
        }
        Self { interrupts, reads }
    }
}

/// Rule 5's bound within a run: a message of an interrupter comes no sooner
/// after its last one than IMODI allows (xHCI §4.17.2, Figure 4-22), unless a
/// write of its IMAN or IMOD, or a reset, came in between. `which` names the
/// run.
fn moderated(recording: &Recording, which: &str) -> Result<(), Difference> {
    let mut previous_of: BTreeMap<u16, Nanos> = BTreeMap::new();
    for (index, interrupt) in recording.interrupts.iter().enumerate() {
        if !interrupt.message {
            continue;
        }
        let own = interrupt.interrupter;
        if let Some(&previous) = previous_of.get(&own) {
            let concerns =
                |write: &&Moderation| write.interrupter.is_none_or(|written| written == own);
            let rewritten = recording
                .moderation
                .iter()
                .filter(concerns)
                .any(|write| previous <= write.at && write.at <= interrupt.at);
            let interval = recording
                .moderation
                .iter()
                .filter(concerns)
                .rev()
                .find(|write| write.at < previous)
                .map_or(DEFAULT_INTERVAL, |write| write.interval);
            let least = Nanos::from(interval) * MODERATION_TICK;
            let apart = interrupt.at - previous;
            if !rewritten && apart < least {
                return Err(Difference {
                    rule: Rule::Interrupts,
                    place: format!("interrupter {own} of the {which} run"),
                    index,
                    first: format!("{least} ns after the last at least"),
                    second: format!("{apart} ns after"),
                });
            }
        }
        previous_of.insert(own, interrupt.at);
    }
    Ok(())
}

/// Rule 5.
fn interrupts(
    first: &Recording,
    second: &Recording,
    timing: bool,
    spurious: bool,
) -> Result<(), Difference> {
    moderated(first, "first")?;
    moderated(second, "second")?;
    if timing {
        return Ok(());
    }
    let kept = |recording: &Recording| -> Vec<Interrupt> {
        let dropped = if spurious {
            Spurious::of(recording).interrupts
        } else {
            BTreeSet::new()
        };
        recording
            .interrupts
            .iter()
            .enumerate()
            .filter(|(index, _)| !dropped.contains(index))
            .map(|(_, interrupt)| *interrupt)
            .collect()
    };
    compare(Rule::Interrupts, "in order", &kept(first), &kept(second))
}
