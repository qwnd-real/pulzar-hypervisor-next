//! A mouse the layer speaks for: one input report of a Mouse or Pointer
//! collection of a device's interface, as its report descriptor lays it out,
//! or the interface's boot report.
//!
//! A target turns the device's reports into movement and button changes,
//! takes injected events, and builds the reports that stand in for the
//! device's from both. It keeps the device's last report as the template of
//! the next, so that what the layer does not model reads as the device sent
//! it.
//!
//! # Invariants
//!
//! - The queue holds movement only along the axes the target's report has, and
//!   button changes only of the buttons it can report.
//! - A report built is laid out as the device's own reports of the protocol the
//!   guest set are.

use heapless::Vec;
use thiserror::Error;
use usb::{
    DeviceEvidence, IdleRate, Protocol,
    hid::{
        Axis, Buttons, Encoded, FieldPlan, Motion, MouseState, Multiplier, SYNTHESIZED_BYTES,
        decode, encode,
    },
};

use super::queue::{MotionQueue, QueueFull};
use crate::controller::Nanos;

/// Nanoseconds in a millisecond.
const MILLISECOND: Nanos = 1_000_000;

/// The bytes of a boot report that its layout defines: buttons, X and Y
/// (HID 1.11 Appendix B.2). A device that sends more has a wheel in the
/// next.
const BOOT_REPORT_BYTES: usize = 3;

/// A target's name among the layer's: stable for as long as the target
/// lives, never given to another while its generation is the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TargetId {
    /// Its place in the registry.
    pub index: u16,
    /// How many targets that place has held, this one included: never 0.
    pub generation: u32,
}

/// Where a target's reports come from: a device's interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owner {
    /// The controller, by the number it was bound with.
    pub controller: u16,
    /// The device's slot.
    pub slot: u8,
    /// The interface's number.
    pub interface: u8,
}

/// An event injected into a mouse: movement and buttons pressed or let go,
/// not a state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Injection {
    /// Movement along X and Y in the mouse's own counts, and of the wheels
    /// in detents unless `raw`.
    pub motion: Motion,
    /// Buttons pressed.
    pub press: Buttons,
    /// Buttons let go.
    pub release: Buttons,
    /// Whether the wheels' movement is in the mouse's own counts already.
    pub raw: bool,
}

/// Why an event could not be injected.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum InjectError {
    /// The target has no report to carry it in the protocol the guest set.
    #[error("the mouse has no report in the protocol it is in")]
    NotInjectable,
    /// The target's queue has no room for another change of buttons.
    #[error(transparent)]
    QueueFull(#[from] QueueFull),
}

/// A mouse the layer speaks for.
#[derive(Debug)]
pub struct MouseTarget {
    /// Its name.
    id: TargetId,
    /// Where its reports come from.
    owner: Owner,
    /// The layout of its report in the report protocol, if its report
    /// descriptor was seen.
    report: Option<FieldPlan>,
    /// The layout of its report in the boot protocol.
    boot: FieldPlan,
    /// Whether it is the interface's first target: boot reports, which carry
    /// no report ID, are its.
    primary: bool,
    /// The protocol the guest set the interface to.
    protocol: Protocol,
    /// The device's last report, the template of the next one built.
    template: Vec<u8, SYNTHESIZED_BYTES>,
    /// What it has yet to report.
    queue: MotionQueue,
    /// The buttons the device's last report said were held.
    physical: Buttons,
    /// How long the device waits before it repeats an unchanged report, if
    /// it ever does.
    idle: Option<Nanos>,
    /// How often the guest's controller polls the device.
    interval: Nanos,
    /// The Resolution Multipliers of the Wheel and of AC Pan.
    multipliers: [Multiplier; 2],
    /// When the last report was built.
    sent: Option<Nanos>,
    /// Whether an emulated endpoint serves the target.
    attached: bool,
}

impl MouseTarget {
    /// A target named `id` of `owner`'s, whose report the report protocol
    /// lays out as `report` says, or that has only the boot protocol if its
    /// report descriptor is unknown; `primary` if it is its interface's first.
    #[must_use]
    pub fn new(id: TargetId, owner: Owner, report: Option<FieldPlan>, primary: bool) -> Self {
        let protocol = if report.is_some() {
            Protocol::Report
        } else {
            Protocol::Boot
        };
        Self {
            id,
            owner,
            report,
            boot: FieldPlan::boot(BOOT_REPORT_BYTES),
            primary,
            protocol,
            template: Vec::new(),
            queue: MotionQueue::new(Buttons::empty()),
            physical: Buttons::empty(),
            idle: None,
            interval: MILLISECOND,
            multipliers: [Multiplier::ONE; 2],
            sent: None,
            attached: false,
        }
    }

    /// Its name.
    #[must_use]
    pub const fn id(&self) -> TargetId {
        self.id
    }

    /// Where its reports come from.
    #[must_use]
    pub const fn owner(&self) -> Owner {
        self.owner
    }

    /// The protocol the guest set its interface to.
    #[must_use]
    pub const fn protocol(&self) -> Protocol {
        self.protocol
    }

    /// The layout of its report in the protocol the guest set, if it has a
    /// report in it: in the boot protocol only the interface's first target
    /// has one.
    #[must_use]
    pub fn plan(&self) -> Option<&FieldPlan> {
        select(
            self.protocol,
            self.report.as_ref(),
            &self.boot,
            self.primary,
        )
    }

    /// Whether `report`, one the device sent, is this target's.
    #[must_use]
    pub fn owns(&self, report: &[u8]) -> bool {
        self.plan().is_some_and(|plan| plan.matches(report))
    }

    /// Whether an emulated endpoint serves the target.
    #[must_use]
    pub const fn attached(&self) -> bool {
        self.attached
    }

    /// An emulated endpoint that the guest's controller polls every
    /// `interval` serves the target from now on, or none does.
    pub const fn attach(&mut self, interval: Option<Nanos>) {
        if let Some(interval) = interval {
            self.interval = interval;
        }
        self.attached = interval.is_some();
    }

    /// The guest set the interface to `protocol` (HID 1.11 §7.2.6): reports
    /// are laid out as that protocol has them from now on, and the device's
    /// last report, of the other layout, is no template for them.
    pub fn set_protocol(&mut self, protocol: Protocol) {
        if protocol != self.protocol {
            self.protocol = protocol;
            self.template.clear();
        }
    }

    /// The guest set the target's idle rate to `rate` (HID 1.11 §7.2.4).
    pub fn set_idle(&mut self, rate: Option<IdleRate>) {
        self.idle = rate
            .and_then(IdleRate::millis)
            .map(|millis| Nanos::from(millis) * MILLISECOND);
    }

    /// The Resolution Multipliers the device's feature reports set now: of
    /// the Wheel and of AC Pan.
    pub const fn set_multipliers(&mut self, wheel: Multiplier, pan: Multiplier) {
        self.multipliers = [wheel, pan];
    }

    /// Follows what the guest set the target's interface to, as `evidence`,
    /// what the device's control transfers showed, has it: its protocol, the
    /// target's idle rate, and the Resolution Multipliers its feature reports
    /// set, each 1 until the guest has seen one (HID 1.11 §7.2, HUT 1.7
    /// §4.3.1).
    pub fn track(&mut self, evidence: &DeviceEvidence) {
        let interface = self.owner.interface;
        self.set_protocol(evidence.protocol(interface).unwrap_or(Protocol::Report));
        let report_id = self.plan().and_then(FieldPlan::report_id).unwrap_or(0);
        self.set_idle(evidence.idle_rate(interface, report_id));
        let multiplier = |axis| {
            self.report
                .as_ref()?
                .resolutions()
                .iter()
                .find(|resolution| resolution.applies_to(axis))
                .and_then(|resolution| {
                    let feature =
                        evidence.feature_report(interface, resolution.report_id().unwrap_or(0))?;
                    resolution.effective(feature)
                })
        };
        let wheel = multiplier(Axis::Wheel).unwrap_or(Multiplier::ONE);
        let pan = multiplier(Axis::Pan).unwrap_or(Multiplier::ONE);
        self.set_multipliers(wheel, pan);
    }

    /// The Resolution Multipliers of the Wheel and of AC Pan the device's
    /// feature reports set.
    #[must_use]
    pub const fn multipliers(&self) -> [Multiplier; 2] {
        self.multipliers
    }

    /// How many more changes of buttons the target's queue takes for
    /// certain.
    #[must_use]
    pub fn room(&self) -> usize {
        self.queue.room()
    }

    /// Takes `report`, one the device sent that [`Self::owns`]: what it says
    /// is queued, and it becomes the template of the reports built.
    ///
    /// # Errors
    ///
    /// [`QueueFull`] if the report changes the buttons and the queue has no
    /// room for the change; the movement is queued all the same.
    pub fn ingest(&mut self, report: &[u8]) -> Result<(), QueueFull> {
        let wheel = report.len() > BOOT_REPORT_BYTES;
        if self.protocol == Protocol::Boot && self.boot.axis(Axis::Wheel).is_some() != wheel {
            self.boot = FieldPlan::boot(report.len());
        }
        let Some(plan) = self.plan() else {
            return Ok(());
        };
        let observed = decode(plan, report);
        let held = observed.buttons_after(self.physical);
        let pressed = held.difference(self.physical);
        let released = self.physical.difference(held);
        self.physical = held;
        let buttons = self.queue.held().difference(released).union(pressed);
        let take = report.len().min(SYNTHESIZED_BYTES);
        self.template.clear();
        let _ = self.template.extend_from_slice(&report[..take]);
        self.queue.push(observed.motion, buttons)
    }

    /// Injects `injection`: its movement, with the wheels' detents in the
    /// counts the Resolution Multipliers make of them, and then its buttons.
    ///
    /// # Errors
    ///
    /// [`InjectError::NotInjectable`] if the target has no report in the
    /// protocol the guest set, or [`InjectError::QueueFull`] if the buttons
    /// change and the queue has no room for the change.
    pub fn inject(&mut self, injection: &Injection) -> Result<(), InjectError> {
        let plan = self.plan().ok_or(InjectError::NotInjectable)?;
        let mut motion = Motion::NONE;
        for axis in Axis::ALL {
            if plan.axis(axis).is_none() {
                continue;
            }
            let wanted = injection.motion.get(axis);
            let counts = match axis {
                Axis::Wheel if !injection.raw => counts(self.multipliers[0], wanted),
                Axis::Pan if !injection.raw => counts(self.multipliers[1], wanted),
                _ => wanted,
            };
            motion.set(axis, counts);
        }
        let reportable = plan.buttons();
        let buttons = self
            .queue
            .held()
            .difference(injection.release.intersection(reportable))
            .union(injection.press.intersection(reportable));
        Ok(self.queue.push(motion, buttons)?)
    }

    /// Builds the report the target sends at `now`, if it sends one: the
    /// next of what it has yet to report, or, once its idle period has gone
    /// by since the last, that report again without its movement.
    pub fn emit(&mut self, now: Nanos) -> Option<Encoded> {
        let repeat = self.repeat_at().is_some_and(|at| at <= now);
        let Self {
            report,
            boot,
            primary,
            protocol,
            template,
            queue,
            ..
        } = self;
        let plan = select(*protocol, report.as_ref(), boot, *primary)?;
        let built = match queue.report(plan, template) {
            Ok(Some(report)) => Some(report),
            Ok(None) if repeat => {
                let state = MouseState {
                    motion: Motion::NONE,
                    buttons: queue.reported(),
                };
                encode(plan, template, &state).ok()
            }
            // A template is never longer than a report built.
            Ok(None) | Err(_) => None,
        }?;
        self.sent = Some(now);
        Some(built)
    }

    /// The first moment the target has a report to send: at once if it has
    /// something to report, else when its last report is to be repeated.
    #[must_use]
    pub fn next_report(&self) -> Option<Nanos> {
        self.plan()?;
        if self.queue.is_empty() {
            self.repeat_at()
        } else {
            Some(0)
        }
    }

    /// When the last report is to be repeated: an idle period after it, but
    /// no sooner than the controller polls (HID 1.11 §7.2.4).
    fn repeat_at(&self) -> Option<Nanos> {
        let period = self.idle?.max(self.interval);
        self.sent.map(|sent| sent.saturating_add(period))
    }
}

/// The layout of a target's report in `protocol`, given its layout in the
/// report protocol, if known, and in the boot protocol, which only an
/// interface's `primary` target has.
fn select<'a>(
    protocol: Protocol,
    report: Option<&'a FieldPlan>,
    boot: &'a FieldPlan,
    primary: bool,
) -> Option<&'a FieldPlan> {
    match protocol {
        Protocol::Report => report,
        Protocol::Boot => primary.then_some(boot),
    }
}

/// The counts `detents` of a wheel are with `multiplier`: its magnitude,
/// since a multiplier only scales the reports, and a negative one would
/// turn the wheel the other way (HUT 1.7 §4.3.1).
fn counts(multiplier: Multiplier, detents: i64) -> i64 {
    let counts = multiplier.counts(detents);
    if multiplier.numerator() < 0 {
        counts.saturating_neg()
    } else {
        counts
    }
}

#[cfg(test)]
mod tests {
    use usb::{
        IdleRate, Protocol,
        hid::{
            Buttons, FieldPlan, Motion, ReportDescriptor,
            corpus::{C11_MOUSE_AND_KEYBOARD, C32_TWO_MULTIPLIERS},
            decode,
        },
    };

    use super::{InjectError, Injection, MILLISECOND, MouseTarget, Owner, TargetId};

    const OWNER: Owner = Owner {
        controller: 0,
        slot: 1,
        interface: 0,
    };

    const ID: TargetId = TargetId {
        index: 0,
        generation: 1,
    };

    /// The report plans of the mice `descriptor` describes.
    fn plans(descriptor: &[u8]) -> alloc::vec::Vec<FieldPlan> {
        let mut parsed = ReportDescriptor::new();
        parsed.parse(descriptor).expect("a descriptor");
        parsed
            .mice()
            .map(|mouse| FieldPlan::new(&parsed, mouse).expect("a plan"))
            .collect()
    }

    /// A target for the mouse of the corpus's case 32: three buttons, then X,
    /// Y, a Wheel and an AC Pan of a signed byte each.
    fn target() -> MouseTarget {
        let plan = plans(C32_TWO_MULTIPLIERS).remove(0);
        MouseTarget::new(ID, OWNER, Some(plan), true)
    }

    fn button(number: u16) -> Buttons {
        Buttons::button(number).unwrap()
    }

    #[test]
    fn a_report_of_the_device_comes_out_as_it_went_in() {
        let mut target = target();
        let report = [0b101, 5, 0xFD, 1, 0xFF];
        target.ingest(&report).unwrap();
        assert_eq!(target.next_report(), Some(0));
        let built = target.emit(0).expect("a report");
        assert_eq!(built.report.as_slice(), report);
        // Nothing more to say, and no idle period to repeat it after.
        assert_eq!(target.emit(MILLISECOND), None);
        assert_eq!(target.next_report(), None);
    }

    #[test]
    fn the_device_letting_go_of_nothing_keeps_a_button_injected() {
        let mut target = target();
        let plan = target.plan().cloned().unwrap();
        target
            .inject(&Injection {
                press: button(2),
                ..Injection::default()
            })
            .unwrap();
        // The device reports no buttons held, as it did before: no change.
        target.ingest(&[0, 3, 0, 0, 0]).unwrap();
        let first = target.emit(0).unwrap();
        let held = decode(&plan, &first.report).buttons_after(Buttons::empty());
        assert_eq!(held, button(2));
        // The device's own press and release are changes of their own.
        target.ingest(&[0b1, 0, 0, 0, 0]).unwrap();
        target.ingest(&[0, 0, 0, 0, 0]).unwrap();
        let mut seen = alloc::vec::Vec::new();
        while let Some(built) = target.emit(0) {
            seen.push(decode(&plan, &built.report).buttons_after(Buttons::empty()));
        }
        assert_eq!(seen, [button(1).union(button(2)), button(2)]);
    }

    #[test]
    fn wheel_detents_are_scaled_by_the_resolution_multiplier_unless_raw() {
        let mut target = target();
        let plan = target.plan().cloned().unwrap();
        // Both multipliers set to their maximum: four counts to a detent.
        let vertical = plan.resolutions()[0].effective(&[1, 1]).unwrap();
        let horizontal = plan.resolutions()[1].effective(&[1, 1]).unwrap();
        target.set_multipliers(vertical, horizontal);
        let detent = Motion {
            wheel: 1,
            pan: -2,
            x: 7,
            ..Motion::NONE
        };
        target
            .inject(&Injection {
                motion: detent,
                ..Injection::default()
            })
            .unwrap();
        let built = target.emit(0).unwrap();
        let said = decode(&plan, &built.report).motion;
        assert_eq!((said.x, said.wheel, said.pan), (7, 4, -8));
        target
            .inject(&Injection {
                motion: detent,
                raw: true,
                ..Injection::default()
            })
            .unwrap();
        let built = target.emit(0).unwrap();
        let said = decode(&plan, &built.report).motion;
        assert_eq!((said.wheel, said.pan), (1, -2));
    }

    #[test]
    fn a_negative_resolution_multiplier_scales_by_its_magnitude() {
        // Case 32 with the Wheel's multiplier physically -1 to -4.
        let mut descriptor = C32_TWO_MULTIPLIERS.to_vec();
        let positive = [0x35, 0x01, 0x45, 0x04];
        let at = descriptor
            .windows(4)
            .position(|window| window == positive)
            .unwrap();
        descriptor[at..at + 4].copy_from_slice(&[0x35, 0xFF, 0x45, 0xFC]);
        let plan = plans(&descriptor).remove(0);
        let reversed = plan.resolutions()[0].effective(&[1, 0]).unwrap();
        assert_eq!(reversed.numerator(), -4);
        let mut target = MouseTarget::new(ID, OWNER, Some(plan.clone()), true);
        target.set_multipliers(reversed, reversed);
        target
            .inject(&Injection {
                motion: Motion {
                    wheel: 3,
                    ..Motion::NONE
                },
                ..Injection::default()
            })
            .unwrap();
        let built = target.emit(0).unwrap();
        assert_eq!(decode(&plan, &built.report).motion.wheel, 12);
    }

    #[test]
    fn an_idle_rate_repeats_the_last_report_without_its_movement() {
        let mut target = target();
        target.attach(Some(MILLISECOND));
        // Two units of four milliseconds.
        target.set_idle(Some(IdleRate::new(2)));
        target.ingest(&[0b10, 9, 9, 0, 0]).unwrap();
        assert!(target.emit(0).is_some());
        assert_eq!(target.next_report(), Some(8 * MILLISECOND));
        assert_eq!(target.emit(7 * MILLISECOND), None);
        let again = target.emit(8 * MILLISECOND).expect("a repeat");
        assert_eq!(again.report.as_slice(), [0b10, 0, 0, 0, 0]);
        assert_eq!(target.next_report(), Some(16 * MILLISECOND));
        // Polled less often than the idle rate: no sooner than polled.
        target.attach(Some(10 * MILLISECOND));
        assert_eq!(target.next_report(), Some(18 * MILLISECOND));
        // Rate 0 holds an unchanged report back for good.
        target.set_idle(Some(IdleRate::new(0)));
        assert_eq!(target.next_report(), None);
    }

    #[test]
    fn the_boot_protocol_has_the_interfaces_first_target_report_its_layout() {
        let mut target = target();
        target.set_protocol(Protocol::Boot);
        assert_eq!(target.plan().map(FieldPlan::length), Some(3));
        // A boot report of four bytes has a wheel.
        target.ingest(&[0b1, 2, 0xFE, 1]).unwrap();
        assert_eq!(target.plan().map(FieldPlan::length), Some(4));
        let built = target.emit(0).unwrap();
        assert_eq!(built.report.as_slice(), [0b1, 2, 0xFE, 1]);
        // Back in the report protocol the boot report is no template.
        target.set_protocol(Protocol::Report);
        target
            .inject(&Injection {
                motion: Motion {
                    x: 1,
                    ..Motion::NONE
                },
                ..Injection::default()
            })
            .unwrap();
        assert_eq!(target.emit(0).unwrap().report.as_slice(), [0b1, 1, 0, 0, 0]);
        let mut second = MouseTarget::new(ID, OWNER, plans(C32_TWO_MULTIPLIERS).pop(), false);
        second.set_protocol(Protocol::Boot);
        assert_eq!(
            second.inject(&Injection::default()),
            Err(InjectError::NotInjectable)
        );
        assert!(!second.owns(&[0, 0, 0]));
        // A target known only by its boot protocol starts in it.
        let boot = MouseTarget::new(ID, OWNER, None, true);
        assert_eq!(boot.protocol(), Protocol::Boot);
        assert!(boot.owns(&[0, 0, 0]));
    }

    #[test]
    fn a_target_owns_the_reports_of_its_report_id_only() {
        let plans = plans(C11_MOUSE_AND_KEYBOARD);
        assert_eq!(plans.len(), 1);
        let target = MouseTarget::new(ID, OWNER, plans.into_iter().next(), true);
        assert!(target.owns(&[1, 0, 0, 0]));
        assert!(!target.owns(&[2, 0, 0, 4, 0, 0, 0, 0, 0]));
    }
}
