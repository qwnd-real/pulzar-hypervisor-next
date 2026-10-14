//! What a mouse has yet to report: movement and changes of its buttons, in
//! the device's own counts, oldest first, and the reports that carry them.
//!
//! The queue is a list of steps, each some movement followed, if it is
//! closed, by a change of the buttons held. Movement with no change of
//! buttons in between is one step, so a mouse that moves on and on while
//! the guest takes no report is a single step growing; a change of buttons
//! closes its step, so that what moved before a click is reported no later
//! than the click, and what moved after it no sooner.
//!
//! # Invariants
//!
//! - Movement is not lost: what the reports carried and what stays queued add
//!   up to what was pushed, but for movement along an axis the report cannot
//!   carry at all, which is dropped.
//! - Changes of buttons are reported in the order they were pushed, each in a
//!   report that carries all the movement pushed before it.
//! - The queue holds at most [`STEPS`] steps; a full queue still takes
//!   movement, and refuses only a change of buttons it has no step for.

use heapless::Deque;
use thiserror::Error;
use usb::hid::{Axis, Buttons, EncodeError, Encoded, FieldPlan, Motion, MouseState, encode};

/// Steps a queue holds at most.
pub const STEPS: usize = 256;

/// Some movement, and the buttons held after it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Step {
    /// The movement, in the device's counts.
    motion: Motion,
    /// The buttons held once the step is reported.
    buttons: Buttons,
    /// Whether the step ends with a change of the buttons held: no later
    /// movement joins it.
    closed: bool,
}

/// A change of buttons the queue had no room for.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
#[error("a mouse's queue is full: a change of its buttons was refused")]
pub struct QueueFull;

/// What a mouse has yet to report.
#[derive(Debug)]
pub struct MotionQueue {
    /// The steps, oldest first.
    steps: Deque<Step, STEPS>,
    /// The buttons held after every step queued.
    held: Buttons,
    /// The buttons the last report said were held.
    reported: Buttons,
}

impl MotionQueue {
    /// A queue with nothing to report, `buttons` being held.
    #[must_use]
    pub const fn new(buttons: Buttons) -> Self {
        Self {
            steps: Deque::new(),
            held: buttons,
            reported: buttons,
        }
    }

    /// The buttons held once everything queued is reported.
    #[must_use]
    pub const fn held(&self) -> Buttons {
        self.held
    }

    /// The buttons the last report said were held.
    #[must_use]
    pub const fn reported(&self) -> Buttons {
        self.reported
    }

    /// Whether nothing is left to report.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// How many more changes of buttons the queue takes for certain.
    #[must_use]
    pub fn room(&self) -> usize {
        STEPS - self.steps.len()
    }

    /// Queues `motion`, and then `buttons` as the buttons held.
    ///
    /// # Errors
    ///
    /// [`QueueFull`] if the buttons change and the queue has no step left for
    /// the change. The movement is queued all the same.
    pub fn push(&mut self, motion: Motion, buttons: Buttons) -> Result<(), QueueFull> {
        let change = buttons != self.held;
        if let Some(tail) = self.steps.back_mut().filter(|tail| !tail.closed) {
            tail.motion = sum(tail.motion, motion);
            if change {
                tail.buttons = buttons;
                tail.closed = true;
            }
        } else if change || !motion.is_none() {
            let step = Step {
                motion,
                buttons,
                closed: change,
            };
            if self.steps.push_back(step).is_err() {
                // Movement joins the last step, a little early rather than
                // lost; a change of buttons has nowhere to go.
                if let Some(tail) = self.steps.back_mut() {
                    tail.motion = sum(tail.motion, motion);
                }
                return if change { Err(QueueFull) } else { Ok(()) };
            }
        }
        self.held = buttons;
        Ok(())
    }

    /// Builds the next report from the oldest step, laid out by `plan` and
    /// starting from `template`: all of the step's movement it can carry,
    /// and the step's change of buttons if it carries all of the movement.
    /// Movement the report could not carry stays queued, but for movement
    /// along an axis it carries none of, which it never could. `None` if
    /// nothing is left to report.
    ///
    /// # Errors
    ///
    /// As [`encode`]; the queue is left as it was.
    pub fn report(
        &mut self,
        plan: &FieldPlan,
        template: &[u8],
    ) -> Result<Option<Encoded>, EncodeError> {
        let Some(step) = self.steps.front().copied() else {
            return Ok(None);
        };
        let whole = encode(
            plan,
            template,
            &MouseState {
                motion: step.motion,
                buttons: step.buttons,
            },
        )?;
        let remainder = carried(step.motion, whole.remainder);
        if remainder.is_none() {
            self.steps.pop_front();
            self.reported = step.buttons;
            return Ok(Some(whole));
        }
        // The change of buttons waits for the movement before it.
        let part = encode(
            plan,
            template,
            &MouseState {
                motion: step.motion,
                buttons: self.reported,
            },
        )?;
        if let Some(front) = self.steps.front_mut() {
            front.motion = remainder;
        }
        Ok(Some(part))
    }
}

/// `first` and `second` added, axis by axis, saturating.
fn sum(first: Motion, second: Motion) -> Motion {
    let mut total = first;
    for axis in Axis::ALL {
        total.set(axis, first.get(axis).saturating_add(second.get(axis)));
    }
    total
}

/// What is left of `wanted` once a report left `remainder` of it: the
/// remainder, but nothing along an axis the report carried none of.
fn carried(wanted: Motion, remainder: Motion) -> Motion {
    let mut left = remainder;
    for axis in Axis::ALL {
        if remainder.get(axis) == wanted.get(axis) {
            left.set(axis, 0);
        }
    }
    left
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use proptest::prelude::*;
    use usb::hid::{
        Axis, Buttons, FieldPlan, Motion, ReportDescriptor, corpus::C32_TWO_MULTIPLIERS, decode,
    };

    use super::{MotionQueue, QueueFull, STEPS};

    /// The plan of a mouse with three buttons, and X, Y, a Wheel and an AC
    /// Pan of a signed byte each.
    fn plan() -> FieldPlan {
        let mut descriptor = ReportDescriptor::new();
        descriptor.parse(C32_TWO_MULTIPLIERS).expect("a mouse");
        let mouse = descriptor.mice().next().expect("a mouse");
        FieldPlan::new(&descriptor, mouse).expect("a plan")
    }

    fn buttons(numbers: &[u16]) -> Buttons {
        numbers.iter().fold(Buttons::empty(), |set, &number| {
            set.union(Buttons::button(number).expect("a button"))
        })
    }

    fn moved(x: i64, y: i64) -> Motion {
        Motion {
            x,
            y,
            ..Motion::NONE
        }
    }

    /// Every report the queue builds until it is empty, decoded.
    fn drain(queue: &mut MotionQueue, plan: &FieldPlan) -> Vec<(Motion, Buttons)> {
        let mut reports = Vec::new();
        let mut held = queue.reported();
        while let Some(encoded) = queue.report(plan, &[]).expect("a report") {
            let observed = decode(plan, &encoded.report);
            held = observed.buttons_after(held);
            reports.push((observed.motion, held));
        }
        reports
    }

    #[test]
    fn movement_between_changes_of_buttons_is_one_report() {
        let plan = plan();
        let mut queue = MotionQueue::new(Buttons::empty());
        for _ in 0..10 {
            queue.push(moved(3, -2), Buttons::empty()).unwrap();
        }
        assert_eq!(
            drain(&mut queue, &plan),
            [(moved(30, -20), Buttons::empty())]
        );
        assert!(queue.is_empty());
    }

    #[test]
    fn a_click_between_two_moves_keeps_its_place() {
        let plan = plan();
        let mut queue = MotionQueue::new(Buttons::empty());
        let left = buttons(&[1]);
        queue.push(moved(5, 0), Buttons::empty()).unwrap();
        queue.push(Motion::NONE, left).unwrap();
        queue.push(moved(0, 7), left).unwrap();
        queue.push(Motion::NONE, Buttons::empty()).unwrap();
        // Movement before the click goes with it, movement after it in the
        // next report, and the release last.
        assert_eq!(
            drain(&mut queue, &plan),
            [(moved(5, 0), left), (moved(0, 7), Buttons::empty()),]
        );
    }

    #[test]
    fn a_press_and_release_between_two_reports_are_both_reported() {
        let plan = plan();
        let mut queue = MotionQueue::new(Buttons::empty());
        let right = buttons(&[2]);
        queue.push(Motion::NONE, right).unwrap();
        queue.push(Motion::NONE, Buttons::empty()).unwrap();
        assert_eq!(
            drain(&mut queue, &plan),
            [(Motion::NONE, right), (Motion::NONE, Buttons::empty())]
        );
    }

    #[test]
    fn movement_beyond_a_fields_extents_is_carried_on_and_the_click_waits() {
        let plan = plan();
        let mut queue = MotionQueue::new(Buttons::empty());
        let left = buttons(&[1]);
        // The Wheel is a signed byte: 300 detents' counts take three reports,
        // and the click comes with the last of them.
        let wheel = Motion {
            wheel: 300,
            ..Motion::NONE
        };
        queue.push(wheel, left).unwrap();
        let reports = drain(&mut queue, &plan);
        let wheels: Vec<i64> = reports.iter().map(|(motion, _)| motion.wheel).collect();
        assert_eq!(wheels, [127, 127, 46]);
        let held: Vec<Buttons> = reports.iter().map(|(_, held)| *held).collect();
        assert_eq!(held, [Buttons::empty(), Buttons::empty(), left]);
    }

    #[test]
    fn movement_along_an_axis_the_report_lacks_is_dropped() {
        let plan = plan();
        assert!(plan.axis(Axis::Z).is_none());
        let mut queue = MotionQueue::new(Buttons::empty());
        let along_z = Motion {
            z: 9,
            x: 1,
            ..Motion::NONE
        };
        queue.push(along_z, Buttons::empty()).unwrap();
        assert_eq!(drain(&mut queue, &plan), [(moved(1, 0), Buttons::empty())]);
        assert!(queue.is_empty());
    }

    #[test]
    fn a_full_queue_takes_movement_and_refuses_a_change_of_buttons() {
        let plan = plan();
        let mut queue = MotionQueue::new(Buttons::empty());
        let left = buttons(&[1]);
        for press in 0..STEPS {
            let state = if press % 2 == 0 {
                left
            } else {
                Buttons::empty()
            };
            queue.push(moved(1, 0), state).unwrap();
        }
        assert_eq!(queue.room(), 0);
        let held = queue.held();
        assert_eq!(queue.push(moved(2, 0), held), Ok(()));
        assert_eq!(queue.push(moved(4, 0), left), Err(QueueFull));
        assert_eq!(queue.held(), held);
        let reports = drain(&mut queue, &plan);
        assert_eq!(reports.len(), STEPS);
        let total: i64 = reports.iter().map(|(motion, _)| motion.x).sum();
        assert_eq!(total, i64::try_from(STEPS).unwrap() + 6);
    }

    #[test]
    fn nothing_queued_builds_no_report() {
        let plan = plan();
        let mut queue = MotionQueue::new(buttons(&[3]));
        queue.push(Motion::NONE, buttons(&[3])).unwrap();
        assert!(queue.is_empty());
        assert_eq!(queue.report(&plan, &[]), Ok(None));
    }

    #[test]
    fn a_long_burst_on_a_narrow_field_drains_in_order() {
        // Appendix B's boot layout: X is a signed byte.
        let plan = FieldPlan::boot(3);
        let mut queue = MotionQueue::new(Buttons::empty());
        queue.push(moved(1_000_000, 0), Buttons::empty()).unwrap();
        queue.push(Motion::NONE, buttons(&[1])).unwrap();
        let reports = drain(&mut queue, &plan);
        let total: i64 = reports.iter().map(|(motion, _)| motion.x).sum();
        assert_eq!(total, 1_000_000);
        assert_eq!(reports.len(), 1_000_000_usize.div_ceil(127));
        assert!(
            reports[..reports.len() - 1]
                .iter()
                .all(|(_, held)| held.is_empty())
        );
        assert_eq!(reports.last().map(|(_, held)| *held), Some(buttons(&[1])));
    }

    /// One event pushed: movement, then the buttons held.
    fn event() -> impl Strategy<Value = (i16, i16, i8, u8)> {
        (any::<i16>(), any::<i16>(), any::<i8>(), 0..4_u8)
    }

    proptest! {
        /// Whatever is pushed, the reports add up to it, each change of
        /// buttons comes in its order and with all the movement before it.
        #[test]
        fn reports_conserve_movement_and_keep_changes_in_order(
            events in proptest::collection::vec(event(), 0..64),
        ) {
            let plan = plan();
            let mut queue = MotionQueue::new(Buttons::empty());
            let mut changes = Vec::new();
            let mut held = Buttons::empty();
            let mut pushed = Motion::NONE;
            // Movement pushed before each change, as of that change.
            let mut before = Vec::new();
            for (x, y, wheel, state) in events {
                let motion = Motion {
                    x: i64::from(x),
                    y: i64::from(y),
                    wheel: i64::from(wheel),
                    ..Motion::NONE
                };
                let state = Buttons::from_bits_truncate(u32::from(state));
                queue.push(motion, state).unwrap();
                pushed = super::sum(pushed, motion);
                if state != held {
                    changes.push(state);
                    before.push(pushed);
                    held = state;
                }
            }
            let mut sent = Motion::NONE;
            let mut seen = Vec::new();
            let mut last = Buttons::empty();
            for (motion, state) in drain(&mut queue, &plan) {
                sent = super::sum(sent, motion);
                if state != last {
                    // Every change comes with all the movement before it.
                    prop_assert_eq!(Some(&sent), before.get(seen.len()));
                    seen.push(state);
                    last = state;
                }
            }
            prop_assert_eq!(sent, pushed);
            prop_assert_eq!(seen, changes);
        }
    }
}
