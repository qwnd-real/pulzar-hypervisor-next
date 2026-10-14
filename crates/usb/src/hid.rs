//! HID: the reports a human interface device sends, and the report
//! descriptor that says how they are laid out (HID 1.11).
//!
//! For a mouse, what a report carries comes down to a few values: movement
//! along each axis and which buttons are held. Those are the types here,
//! shared by what decodes a device's reports and what builds reports to
//! stand in for them, so nothing beyond this crate needs to know how a
//! report is laid out.

use bitflags::bitflags;

pub mod bits;
mod boot;
mod codec;
#[cfg(any(test, feature = "test-support"))]
pub mod corpus;
mod item;
mod model;
mod mouse;
mod parser;
mod usage;

pub use self::{
    codec::{EncodeError, Encoded, decode, encode},
    item::{Item, ItemData, ItemKind, ItemPrefix, Items, LongItem, ShortItem, Truncated},
    model::{
        COLLECTIONS, Collection, CollectionKind, DESCRIPTOR_BYTES, Extent, FIELDS, Field,
        MainFlags, NESTING, REPORT_BYTES, REPORTS, Report, ReportDescriptor, USAGE_RANGES,
        UsageRange, Warnings,
    },
    mouse::{
        ARRAY_RANGES, BUTTON_ARRAYS, BUTTON_CONTROLS, Control, FieldPlan, MouseSpec, Movement,
        Multiplier, PlanError, RESOLUTIONS, REST_FIELDS, ResolutionPlan, SYNTHESIZED_BYTES,
    },
    parser::{ITEM_USAGES, ParseError, STACK_DEPTH},
    usage::{Usage, UsagePage},
};

/// An axis a mouse reports movement along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Generic Desktop X: horizontal.
    X,
    /// Generic Desktop Y: vertical.
    Y,
    /// Generic Desktop Z: out of the plane.
    Z,
    /// Generic Desktop Wheel: the vertical scroll wheel.
    Wheel,
    /// Consumer AC Pan: the horizontal scroll wheel.
    Pan,
}

impl Axis {
    /// Every axis.
    pub const ALL: [Self; 5] = [Self::X, Self::Y, Self::Z, Self::Wheel, Self::Pan];

    /// The usage that names the axis in a report descriptor.
    #[must_use]
    pub const fn usage(self) -> Usage {
        match self {
            Self::X => Usage::X,
            Self::Y => Usage::Y,
            Self::Z => Usage::Z,
            Self::Wheel => Usage::WHEEL,
            Self::Pan => Usage::AC_PAN,
        }
    }
}

/// Movement along each axis, in the device's own counts: the logical units
/// of its fields, never scaled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Motion {
    /// Along X.
    pub x: i64,
    /// Along Y.
    pub y: i64,
    /// Along Z.
    pub z: i64,
    /// Of the vertical wheel.
    pub wheel: i64,
    /// Of the horizontal wheel.
    pub pan: i64,
}

impl Motion {
    /// No movement.
    pub const NONE: Self = Self {
        x: 0,
        y: 0,
        z: 0,
        wheel: 0,
        pan: 0,
    };

    /// The movement along `axis`.
    #[must_use]
    pub const fn get(&self, axis: Axis) -> i64 {
        match axis {
            Axis::X => self.x,
            Axis::Y => self.y,
            Axis::Z => self.z,
            Axis::Wheel => self.wheel,
            Axis::Pan => self.pan,
        }
    }

    /// Sets the movement along `axis`.
    pub const fn set(&mut self, axis: Axis, value: i64) {
        match axis {
            Axis::X => self.x = value,
            Axis::Y => self.y = value,
            Axis::Z => self.z = value,
            Axis::Wheel => self.wheel = value,
            Axis::Pan => self.pan = value,
        }
    }

    /// Whether there is no movement along any axis.
    #[must_use]
    pub fn is_none(&self) -> bool {
        *self == Self::NONE
    }
}

bitflags! {
    /// A set of buttons, by number: Button 1, the primary, to Button 32
    /// (HUT 1.7 §12). Buttons beyond 32 are not tracked.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Buttons: u32 {
        /// Every button tracked.
        const _ = !0;
    }
}

impl Buttons {
    /// Buttons tracked: the bits of the set.
    pub const COUNT: u16 = 32;

    /// The set of the one button with this number; `None` for Button 0,
    /// which means no button, and for buttons beyond the ones tracked.
    #[must_use]
    pub fn button(number: u16) -> Option<Self> {
        (1..=Self::COUNT)
            .contains(&number)
            .then(|| Self::from_bits_retain(2_u32.pow(u32::from(number - 1))))
    }
}

/// What one report a device sent says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Observation {
    /// The movement it reports. An axis whose field held no value (one
    /// outside its logical extents, HID 1.11 §5.10) moved by zero.
    pub motion: Motion,
    /// The buttons it reports held.
    pub pressed: Buttons,
    /// The buttons it reports on at all: a button whose field held no value
    /// keeps the state it had.
    pub reported: Buttons,
    /// Whether the report was shorter than its layout, which leaves the
    /// fields it does not reach without a value.
    pub short: bool,
}

impl Observation {
    /// The buttons held after the report, given those held before it.
    #[must_use]
    pub fn buttons_after(&self, before: Buttons) -> Buttons {
        before.difference(self.reported).union(self.pressed)
    }
}

/// What a report built to stand in for a device's is to carry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MouseState {
    /// The movement still to be reported.
    pub motion: Motion,
    /// The buttons held.
    pub buttons: Buttons,
}

#[cfg(test)]
mod tests {
    use super::{Axis, Buttons, Motion, Observation};

    fn held(numbers: &[u16]) -> Buttons {
        numbers.iter().fold(Buttons::empty(), |set, &number| {
            set.union(Buttons::button(number).unwrap())
        })
    }

    #[test]
    fn buttons_are_numbered_from_one_to_thirty_two() {
        assert_eq!(Buttons::button(0), None);
        assert_eq!(Buttons::button(1), Some(Buttons::from_bits_retain(0x1)));
        assert_eq!(
            Buttons::button(32),
            Some(Buttons::from_bits_retain(0x8000_0000))
        );
        assert_eq!(Buttons::button(33), None);
    }

    #[test]
    fn a_report_changes_only_the_buttons_it_reports() {
        let observation = Observation {
            pressed: held(&[2]),
            reported: held(&[1, 2, 3]),
            ..Observation::default()
        };
        assert_eq!(observation.buttons_after(held(&[1, 4])), held(&[2, 4]));
    }

    #[test]
    fn motion_is_addressed_by_axis() {
        let mut motion = Motion::NONE;
        for (value, axis) in (1..).zip(Axis::ALL) {
            motion.set(axis, value);
        }
        assert_eq!(
            motion,
            Motion {
                x: 1,
                y: 2,
                z: 3,
                wheel: 4,
                pan: 5
            }
        );
        assert_eq!(Axis::ALL.map(|axis| motion.get(axis)), [1, 2, 3, 4, 5]);
        assert!(!motion.is_none());
        assert!(Motion::default().is_none());
    }
}
