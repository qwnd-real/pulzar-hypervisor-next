//! The mice a report descriptor describes, and the plan of each one's
//! report.
//!
//! A mouse is a top-level application collection whose usage is Mouse or
//! Pointer, as system software looks for them (HUT 1.7 §4.1), with an input
//! report that holds X and Y. A device may describe several: a mouse beside
//! a keyboard, or one collection spread over several reports.
//!
//! A [`FieldPlan`] is what reading and writing one mouse's report needs,
//! worked out once: where each axis and button is, with its extents, and
//! what the rest of the report holds when nothing moves. Fields whose
//! meaning the parser ignored never become part of a plan.

use heapless::Vec;
use thiserror::Error;

use super::{
    Axis, Buttons,
    bits::{self, BitRange, OutOfReport},
    model::{CollectionKind, Extent, Field, ReportDescriptor},
    usage::{Usage, UsagePage},
};
use crate::request::ReportKind;

/// Bytes of the longest report a plan is made for, its ID included: the
/// layer builds the reports it stands in with, and keeps them this short.
pub const SYNTHESIZED_BYTES: usize = 64;

/// Variable button controls a plan holds: one per button tracked.
pub const BUTTON_CONTROLS: usize = Buttons::COUNT as usize;

/// Button arrays a plan holds.
pub const BUTTON_ARRAYS: usize = 4;

/// Usage ranges a button array may select from.
pub const ARRAY_RANGES: usize = 8;

/// Fields of the report a plan keeps at rest.
pub const REST_FIELDS: usize = 32;

/// Resolution Multipliers a plan holds.
pub const RESOLUTIONS: usize = 4;

/// The largest power of ten a multiplier is computed with.
const MAX_EXPONENT: u32 = 18;

/// How a mouse reports where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Movement {
    /// As movement since the last report: X and Y are Relative.
    Relative,
    /// As a position: X and Y are Absolute, as for a tablet or a touch
    /// screen.
    Absolute,
}

/// A mouse a report descriptor describes: one input report, of one top-level
/// Mouse or Pointer collection, that holds X and Y.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseSpec {
    /// The index of the top-level collection.
    pub collection: u16,
    /// The index of the input report.
    pub report: u8,
    /// The report's ID, which every report of the mouse starts with.
    pub report_id: Option<u8>,
    /// How X and Y report movement.
    pub movement: Movement,
}

impl ReportDescriptor {
    /// The mice the descriptor describes, by collection and then report.
    pub fn mice(&self) -> impl Iterator<Item = MouseSpec> + '_ {
        let mice = self
            .collections()
            .iter()
            .zip(0_u16..)
            .filter(|(collection, _)| {
                collection.parent.is_none()
                    && !collection.ignored
                    && collection.kind == CollectionKind::APPLICATION
                    && matches!(collection.usage, Some(Usage::MOUSE | Usage::POINTER))
            })
            .map(|(_, index)| index);
        mice.flat_map(move |collection| {
            self.reports()
                .iter()
                .zip(0_u8..)
                .filter(|(report, _)| report.kind == ReportKind::Input)
                .filter_map(move |(report, index)| {
                    let x = self.axis_field(collection, index, Usage::X)?;
                    let y = self.axis_field(collection, index, Usage::Y)?;
                    let movement = match (x.flags.relative(), y.flags.relative()) {
                        (true, true) => Movement::Relative,
                        (false, false) => Movement::Absolute,
                        _ => return None,
                    };
                    Some(MouseSpec {
                        collection,
                        report: index,
                        report_id: report.id,
                        movement,
                    })
                })
        })
    }

    /// The first field of `report` inside `collection` with a variable
    /// control that `usage` names and extents in order.
    fn axis_field(&self, collection: u16, report: u8, usage: Usage) -> Option<&Field> {
        self.fields().iter().find(|field| {
            field.report == report
                && self.is_part(field, collection)
                && field.flags.variable()
                && field.logical.min <= field.logical.max
                && (0..field.count).any(|control| self.control_usage(field, control) == Some(usage))
        })
    }

    /// Whether a field is data the mouse of `collection` may read: it is not
    /// constant, its meaning was not ignored, and it lies in the collection.
    fn is_part(&self, field: &Field, collection: u16) -> bool {
        !field.ignored
            && !field.flags.constant()
            && self
                .lineage(field.collection)
                .any(|index| index == collection)
    }
}

/// One control of a report: where it is and what it may hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Control {
    pub(crate) range: BitRange,
    pub(crate) signed: bool,
    pub(crate) logical: Extent,
}

impl Control {
    /// Control `control` of `field`, in a report that starts with an ID
    /// byte if `numbered`.
    fn new(field: &Field, control: u16, numbered: bool) -> Option<Self> {
        let id_bits = if numbered { 8 } else { 0 };
        let size = u8::try_from(field.size).ok()?;
        Some(Self {
            range: BitRange::new(id_bits + field.control_offset(control), size)?,
            signed: field.is_signed(),
            logical: field.logical,
        })
    }

    /// Where the control is in the report, its ID byte included.
    #[must_use]
    pub const fn range(&self) -> BitRange {
        self.range
    }

    /// Whether its values are two's complement.
    #[must_use]
    pub const fn is_signed(&self) -> bool {
        self.signed
    }

    /// The values it may hold.
    #[must_use]
    pub const fn logical(&self) -> Extent {
        self.logical
    }

    /// The value the control holds in `report`; `None` for a value outside
    /// its logical extents, which is no value at all (HID 1.11 §5.10).
    ///
    /// # Errors
    ///
    /// [`OutOfReport`] if the report ends before the control does.
    pub fn read(&self, report: &[u8]) -> Result<Option<i64>, OutOfReport> {
        let raw = bits::extract(report, self.range)?;
        let value = if self.signed {
            i64::from(bits::sign_extend(raw, self.range.size()))
        } else {
            i64::from(raw)
        };
        Ok(self.logical.contains(value).then_some(value))
    }

    /// The control `index` places after this one in a field of controls
    /// as wide.
    pub(crate) fn nth(self, index: u16) -> Option<Self> {
        let size = self.range.size();
        let offset = self.range.offset() + u32::from(index) * u32::from(size);
        Some(Self {
            range: BitRange::new(offset, size)?,
            ..self
        })
    }

    /// Writes `value` into the control in `report`, in the control's width.
    ///
    /// # Errors
    ///
    /// [`OutOfReport`] if the report ends before the control does.
    pub fn write(&self, report: &mut [u8], value: i64) -> Result<(), OutOfReport> {
        bits::insert(report, self.range, low_word(value))
    }

    /// The value a control of these extents and `size` bits holds to say
    /// nothing: zero if it may hold zero, else a null value; `None` if there
    /// is neither.
    fn rest(logical: Extent, size: u16, signed: bool) -> Option<i64> {
        if logical.contains(0) {
            Some(0)
        } else {
            Self::null(logical, size, signed)
        }
    }

    /// A value a control of these extents and `size` bits can hold that lies
    /// outside its extents, which means no value (HID 1.11 §5.10); `None` if
    /// the extents take up the whole width.
    fn null(logical: Extent, size: u16, signed: bool) -> Option<i64> {
        let span = 2_i64.checked_pow(u32::from(size))?;
        let (least, most) = if signed {
            (-span / 2, span / 2 - 1)
        } else {
            (0, span - 1)
        };
        let below = i64::from(logical.min) - 1;
        let above = i64::from(logical.max) + 1;
        if below >= least {
            Some(below)
        } else {
            (above <= most).then_some(above)
        }
    }
}

/// The low 32 bits of a value, which is what a control of at most 32 bits
/// holds of it.
const fn low_word(value: i64) -> u32 {
    let [b0, b1, b2, b3, ..] = value.to_le_bytes();
    u32::from_le_bytes([b0, b1, b2, b3])
}

/// Why a mouse's report cannot be planned.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum PlanError {
    /// The mouse is not one of the descriptor's.
    #[error("the mouse is not one the descriptor describes")]
    Mismatch,
    /// The mouse reports positions, which are not stood in for.
    #[error("the mouse reports absolute positions")]
    Absolute,
    /// The report is longer than the reports built to stand in for it.
    #[error("the report is longer than {SYNTHESIZED_BYTES} bytes")]
    TooLong,
    /// X or Y cannot say that nothing moved: zero lies outside its extents.
    #[error("X or Y cannot report no movement")]
    NoRest,
    /// The report has more fields of some kind than a plan holds.
    #[error("the report has more fields than a plan holds")]
    TooComplex,
}

/// Where a mouse's controls are in its report, and what the rest of the
/// report holds while nothing moves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldPlan {
    pub(crate) report_id: Option<u8>,
    pub(crate) length: usize,
    pub(crate) axes: [Option<Control>; Axis::ALL.len()],
    pub(crate) buttons: Vec<(u16, Control), BUTTON_CONTROLS>,
    pub(crate) arrays: Vec<ButtonArray, BUTTON_ARRAYS>,
    pub(crate) rest: Vec<Rest, REST_FIELDS>,
    pub(crate) resolutions: Vec<ResolutionPlan, RESOLUTIONS>,
}

/// A field of buttons as an array: slots whose values select the buttons
/// held (HID 1.11 §6.2.2.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ButtonArray {
    /// The first slot; the others follow it, each as wide.
    pub(crate) first: Control,
    /// Number of slots.
    pub(crate) slots: u16,
    /// The buttons the values select, in order from the logical minimum.
    pub(crate) ranges: Vec<(u16, u16), ARRAY_RANGES>,
    /// The value of a slot that selects no button.
    pub(crate) none: i64,
    /// The buttons any slot may select.
    pub(crate) buttons: Buttons,
}

impl ButtonArray {
    /// The button a slot's value selects, if it is one that is tracked.
    pub(crate) fn button(&self, value: i64) -> Option<Buttons> {
        let mut index = value.checked_sub(i64::from(self.first.logical.min))?;
        for &(first, last) in &self.ranges {
            let length = i64::from(last - first) + 1;
            if index < length {
                return Buttons::button(u16::try_from(i64::from(first) + index).ok()?);
            }
            index -= length;
        }
        None
    }

    /// The value that selects button `number`.
    pub(crate) fn value(&self, number: u16) -> Option<i64> {
        let mut index = i64::from(self.first.logical.min);
        for &(first, last) in &self.ranges {
            if (first..=last).contains(&number) {
                return Some(index + i64::from(number - first));
            }
            index += i64::from(last - first) + 1;
        }
        None
    }
}

/// A field of the report that is set to a value saying nothing when a
/// report is built: always if it is relative, since repeating a movement
/// would move again, and otherwise only when there is no report from the
/// device to start from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rest {
    /// Its first control; the others follow it, each as wide.
    pub(crate) first: Control,
    /// Number of controls.
    pub(crate) count: u16,
    /// What each control is set to.
    pub(crate) value: i64,
    /// Whether it is set even over a report from the device.
    pub(crate) relative: bool,
}

impl FieldPlan {
    /// The plan of `mouse`'s report, which must be one of `descriptor`'s.
    ///
    /// # Errors
    ///
    /// A [`PlanError`] if the report cannot be read and written as a mouse's.
    pub fn new(descriptor: &ReportDescriptor, mouse: MouseSpec) -> Result<Self, PlanError> {
        let report = descriptor
            .reports()
            .get(usize::from(mouse.report))
            .ok_or(PlanError::Mismatch)?;
        if mouse.movement == Movement::Absolute {
            return Err(PlanError::Absolute);
        }
        let length = report.length();
        if length > SYNTHESIZED_BYTES {
            return Err(PlanError::TooLong);
        }
        let numbered = report.id.is_some();
        let mut plan = Self {
            report_id: report.id,
            length,
            axes: [None; Axis::ALL.len()],
            buttons: Vec::new(),
            arrays: Vec::new(),
            rest: Vec::new(),
            resolutions: Vec::new(),
        };
        let mut axis_collections = [None; Axis::ALL.len()];
        let fields = descriptor.fields().iter().filter(|field| {
            field.report == mouse.report && !field.ignored && !field.flags.constant()
        });
        for field in fields {
            plan.keep_at_rest(field, numbered)?;
            if !descriptor.is_part(field, mouse.collection) || field.logical.min > field.logical.max
            {
                continue;
            }
            if !field.flags.variable() {
                plan.add_array(descriptor, field, numbered)?;
                continue;
            }
            for control in 0..field.count {
                let Some(usage) = descriptor.control_usage(field, control) else {
                    continue;
                };
                let Some(found) = Control::new(field, control, numbered) else {
                    continue;
                };
                if let Some(axis) = Axis::ALL.into_iter().find(|axis| axis.usage() == usage) {
                    let slot = &mut plan.axes[axis as usize];
                    if slot.is_none() && field.flags.relative() && field.logical.contains(0) {
                        *slot = Some(found);
                        axis_collections[axis as usize] = field.collection;
                    }
                } else if usage.page == UsagePage::BUTTON
                    && field.logical == Extent::new(0, 1)
                    && Buttons::button(usage.id).is_some()
                    && plan.buttons.iter().all(|&(number, _)| number != usage.id)
                {
                    plan.buttons
                        .push((usage.id, found))
                        .map_err(|_| PlanError::TooComplex)?;
                }
            }
        }
        if plan.axes[Axis::X as usize].is_none() || plan.axes[Axis::Y as usize].is_none() {
            return Err(PlanError::NoRest);
        }
        plan.add_resolutions(descriptor, mouse, &axis_collections)?;
        Ok(plan)
    }

    /// The ID every report of the mouse starts with.
    #[must_use]
    pub const fn report_id(&self) -> Option<u8> {
        self.report_id
    }

    /// The report's length, its ID byte included.
    #[must_use]
    pub const fn length(&self) -> usize {
        self.length
    }

    /// The control of an axis, if the report has one.
    #[must_use]
    pub const fn axis(&self, axis: Axis) -> Option<Control> {
        self.axes[axis as usize]
    }

    /// The buttons the report can say are held.
    #[must_use]
    pub fn buttons(&self) -> Buttons {
        let variable = self
            .buttons
            .iter()
            .filter_map(|&(number, _)| Buttons::button(number));
        let arrays = self.arrays.iter().map(|array| array.buttons);
        variable
            .chain(arrays)
            .fold(Buttons::empty(), Buttons::union)
    }

    /// The Resolution Multipliers that scale the mouse's axes.
    #[must_use]
    pub fn resolutions(&self) -> &[ResolutionPlan] {
        &self.resolutions
    }

    /// Whether `report` is one of the mouse's: it starts with the mouse's
    /// report ID, if the mouse has one.
    #[must_use]
    pub fn matches(&self, report: &[u8]) -> bool {
        self.report_id.is_none_or(|id| report.first() == Some(&id))
    }

    /// Notes what a field holds when nothing moves, if anything can say so.
    fn keep_at_rest(&mut self, field: &Field, numbered: bool) -> Result<(), PlanError> {
        let (Some(first), Some(value)) = (
            Control::new(field, 0, numbered),
            Control::rest(field.logical, field.size, field.is_signed()),
        ) else {
            return Ok(());
        };
        let rest = Rest {
            first,
            count: field.count,
            value,
            relative: field.flags.variable() && field.flags.relative(),
        };
        self.rest.push(rest).map_err(|_| PlanError::TooComplex)
    }

    /// Adds an array field if what it selects is buttons.
    fn add_array(
        &mut self,
        descriptor: &ReportDescriptor,
        field: &Field,
        numbered: bool,
    ) -> Result<(), PlanError> {
        let usages = descriptor.usages(field);
        if usages.is_empty() || usages.iter().any(|range| range.page != UsagePage::BUTTON) {
            return Ok(());
        }
        let Some(first) = Control::new(field, 0, numbered) else {
            return Ok(());
        };
        let mut ranges = Vec::new();
        for range in usages {
            ranges
                .push((range.first, range.last))
                .map_err(|_| PlanError::TooComplex)?;
        }
        let mut array = ButtonArray {
            first,
            slots: field.count,
            ranges,
            none: 0,
            buttons: Buttons::empty(),
        };
        array.buttons = (1..=Buttons::COUNT)
            .filter(|&number| {
                array
                    .value(number)
                    .is_some_and(|value| field.logical.contains(value))
            })
            .filter_map(Buttons::button)
            .fold(Buttons::empty(), Buttons::union);
        // A slot says no button with the usage that means so, Button 0, or
        // with a value that selects nothing.
        let Some(none) = array
            .value(0)
            .filter(|&value| field.logical.contains(value))
            .or_else(|| Control::null(field.logical, field.size, field.is_signed()))
        else {
            return Ok(());
        };
        array.none = none;
        self.arrays.push(array).map_err(|_| PlanError::TooComplex)
    }

    /// Adds every Resolution Multiplier that scales one of the plan's axes.
    ///
    /// A multiplier scales the controls of the Logical collection it lies in
    /// innermost, including those of collections inside that one, and with
    /// no Logical collection around it the controls of the input report with
    /// its report ID (HUT 1.7 §4.3.1).
    fn add_resolutions(
        &mut self,
        descriptor: &ReportDescriptor,
        mouse: MouseSpec,
        axis_collections: &[Option<u16>; Axis::ALL.len()],
    ) -> Result<(), PlanError> {
        let features = descriptor.fields().iter().filter(|field| {
            descriptor.report(field).kind == ReportKind::Feature
                && field.flags.variable()
                && field.logical.min < field.logical.max
                && descriptor.is_part(field, mouse.collection)
        });
        for field in features {
            let report_id = descriptor.report(field).id;
            let scope = descriptor.lineage(field.collection).find(|&index| {
                descriptor.collections()[usize::from(index)].kind == CollectionKind::LOGICAL
            });
            let mut axes = [false; Axis::ALL.len()];
            for (applies, collection) in axes.iter_mut().zip(axis_collections) {
                *applies = collection.is_some_and(|collection| match scope {
                    Some(scope) => descriptor
                        .lineage(Some(collection))
                        .any(|index| index == scope),
                    None => report_id == mouse.report_id,
                });
            }
            if !axes.contains(&true) {
                continue;
            }
            for control in 0..field.count {
                if descriptor.control_usage(field, control) != Some(Usage::RESOLUTION_MULTIPLIER) {
                    continue;
                }
                let Some(found) = Control::new(field, control, report_id.is_some()) else {
                    continue;
                };
                let resolution = ResolutionPlan {
                    report_id,
                    control: found,
                    physical: field.physical.unwrap_or(field.logical),
                    unit_exponent: field.unit_exponent,
                    axes,
                };
                self.resolutions
                    .push(resolution)
                    .map_err(|_| PlanError::TooComplex)?;
            }
        }
        Ok(())
    }
}

/// A Resolution Multiplier: a feature control that sets how many counts one
/// unit of movement of the axes it scales is reported as (HUT 1.7 §4.3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolutionPlan {
    report_id: Option<u8>,
    control: Control,
    physical: Extent,
    unit_exponent: i32,
    axes: [bool; Axis::ALL.len()],
}

impl ResolutionPlan {
    /// The ID of the feature report the multiplier is in.
    #[must_use]
    pub const fn report_id(&self) -> Option<u8> {
        self.report_id
    }

    /// The multiplier's control in its feature report.
    #[must_use]
    pub const fn control(&self) -> Control {
        self.control
    }

    /// Whether the multiplier scales `axis`.
    #[must_use]
    pub const fn applies_to(&self, axis: Axis) -> bool {
        self.axes[axis as usize]
    }

    /// The multiplier `feature`, a feature report of the device with the
    /// multiplier's ID, sets:
    /// `(RMV − LMin) / (LMax − LMin) × (PMax − PMin) + PMin`, times
    /// `10^UnitExponent` (HUT 1.7 §4.3.1).
    ///
    /// `None` if the report is another one, does not reach the control or
    /// holds no value in it, or if the multiplier would be zero, which no
    /// count can be divided by, or too large to represent.
    #[must_use]
    pub fn effective(&self, feature: &[u8]) -> Option<Multiplier> {
        if self
            .report_id
            .is_some_and(|id| feature.first() != Some(&id))
        {
            return None;
        }
        let value = i128::from(self.control.read(feature).ok()??);
        let logical = self.control.logical;
        let (lmin, lmax) = (i128::from(logical.min), i128::from(logical.max));
        let (pmin, pmax) = (i128::from(self.physical.min), i128::from(self.physical.max));
        let mut numerator = (value - lmin) * (pmax - pmin) + pmin * (lmax - lmin);
        let mut denominator = lmax - lmin;
        let exponent = self.unit_exponent.unsigned_abs();
        if exponent > MAX_EXPONENT {
            return None;
        }
        let power = 10_i128.pow(exponent);
        if self.unit_exponent >= 0 {
            numerator *= power;
        } else {
            denominator *= power;
        }
        Multiplier::new(numerator, denominator)
    }
}

/// A Resolution Multiplier's effect: counts reported per unit of movement,
/// as a fraction in lowest terms with a positive denominator. Negative
/// multipliers reverse the sense of the axis (HUT 1.7 §4.3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Multiplier {
    numerator: i64,
    denominator: i64,
}

impl Multiplier {
    /// One count per unit: what an axis without a multiplier reports.
    pub const ONE: Self = Self {
        numerator: 1,
        denominator: 1,
    };

    /// `numerator / denominator` in lowest terms; `None` if it is zero, has
    /// no denominator, or does not fit.
    fn new(numerator: i128, denominator: i128) -> Option<Self> {
        if numerator == 0 || denominator == 0 {
            return None;
        }
        let divisor = gcd(numerator.unsigned_abs(), denominator.unsigned_abs());
        let sign = denominator.signum();
        let divisor = i128::try_from(divisor).ok()?;
        Some(Self {
            numerator: i64::try_from(sign * numerator / divisor).ok()?,
            denominator: i64::try_from(sign * denominator / divisor).ok()?,
        })
    }

    /// The numerator.
    #[must_use]
    pub const fn numerator(self) -> i64 {
        self.numerator
    }

    /// The denominator, which is positive.
    #[must_use]
    pub const fn denominator(self) -> i64 {
        self.denominator
    }

    /// The counts `units` of movement are reported as, rounded toward zero
    /// and saturating.
    #[must_use]
    pub fn counts(self, units: i64) -> i64 {
        let counts = i128::from(units) * i128::from(self.numerator) / i128::from(self.denominator);
        i64::try_from(counts).unwrap_or(if counts < 0 { i64::MIN } else { i64::MAX })
    }
}

/// The greatest common divisor, by Euclid's algorithm.
const fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use super::{
        ButtonArray, Control, FieldPlan, MouseSpec, Movement, Multiplier, PlanError,
        ResolutionPlan, Rest,
    };
    use crate::hid::{Axis, Buttons, Extent, ReportDescriptor, bits::BitRange, corpus::*};

    fn model(descriptor: &[u8]) -> ReportDescriptor {
        let mut model = ReportDescriptor::new();
        model.parse(descriptor).unwrap();
        model
    }

    fn mice(descriptor: &[u8]) -> Vec<MouseSpec> {
        model(descriptor).mice().collect()
    }

    /// The plan of the descriptor's only mouse.
    fn plan(descriptor: &[u8]) -> FieldPlan {
        let model = model(descriptor);
        let [mouse] = model.mice().collect::<Vec<_>>()[..] else {
            panic!("not exactly one mouse");
        };
        FieldPlan::new(&model, mouse).unwrap()
    }

    fn spec(collection: u16, report: u8, report_id: Option<u8>) -> MouseSpec {
        MouseSpec {
            collection,
            report,
            report_id,
            movement: Movement::Relative,
        }
    }

    fn control(offset: u32, size: u8, (min, max): (i32, i32)) -> Control {
        Control {
            range: BitRange::new(offset, size).unwrap(),
            signed: min < 0 || max < 0,
            logical: Extent::new(min, max),
        }
    }

    fn byte(offset: u32) -> Control {
        control(offset, 8, (-127, 127))
    }

    fn button(offset: u32) -> Control {
        control(offset, 1, (0, 1))
    }

    fn held(numbers: &[u16]) -> Buttons {
        numbers.iter().fold(Buttons::empty(), |set, &number| {
            set.union(Buttons::button(number).unwrap())
        })
    }

    fn axes(plan: &FieldPlan) -> [Option<Control>; 5] {
        Axis::ALL.map(|axis| plan.axis(axis))
    }

    fn numbers(plan: &FieldPlan) -> Vec<(u16, u32)> {
        plan.buttons
            .iter()
            .map(|&(number, control)| (number, control.range().offset()))
            .collect()
    }

    #[test]
    fn appendix_e10_is_one_mouse() {
        assert_eq!(mice(C01_APPENDIX_E10), [spec(0, 0, None)]);
        let plan = plan(C01_APPENDIX_E10);
        assert_eq!(plan.report_id(), None);
        assert_eq!(plan.length(), 3);
        assert_eq!(
            axes(&plan),
            [Some(byte(8)), Some(byte(16)), None, None, None]
        );
        assert_eq!(
            plan.buttons,
            [(1, button(0)), (2, button(1)), (3, button(2))]
        );
        assert_eq!(plan.buttons(), held(&[1, 2, 3]));
        assert!(plan.arrays.is_empty());
        assert!(plan.resolutions().is_empty());
        assert_eq!(
            plan.rest,
            [
                Rest {
                    first: button(0),
                    count: 3,
                    value: 0,
                    relative: false
                },
                Rest {
                    first: byte(8),
                    count: 2,
                    value: 0,
                    relative: true
                },
            ]
        );
        assert!(plan.matches(&[0, 0, 0]));
    }

    #[test]
    fn appendix_b2_plans_like_e10() {
        assert_eq!(plan(C02_APPENDIX_B2), plan(C01_APPENDIX_E10));
    }

    #[test]
    fn wheels_and_wide_axes_are_found() {
        let wheel = plan(C04_WHEEL);
        assert_eq!(
            axes(&wheel),
            [Some(byte(8)), Some(byte(16)), None, Some(byte(24)), None]
        );

        let wide = plan(C05_WIDE_AXES);
        let axis = control(8, 16, (-32767, 32767));
        assert_eq!(wide.axis(Axis::X), Some(axis));
        assert_eq!(wide.axis(Axis::Y), Some(control(24, 16, (-32767, 32767))));
        assert_eq!(wide.axis(Axis::Wheel), Some(byte(40)));
        assert_eq!(wide.length(), 6);

        let pan = plan(C09_AC_PAN);
        assert_eq!(pan.axis(Axis::Wheel), Some(byte(24)));
        assert_eq!(pan.axis(Axis::Pan), Some(byte(32)));

        let twelve = plan(C18_TWELVE_BIT_AXES);
        assert_eq!(twelve.axis(Axis::Y), Some(control(20, 12, (-2047, 2047))));
    }

    #[test]
    fn buttons_are_found_by_usage() {
        assert_eq!(plan(C06_FIVE_BUTTONS).buttons(), held(&[1, 2, 3, 4, 5]));
        let sixteen = plan(C07_SIXTEEN_BUTTONS);
        assert_eq!(sixteen.buttons().bits(), 0xFFFF);
        assert_eq!(sixteen.axis(Axis::X), Some(byte(16)));
        // Case 37's explicit usages, in declaration order, with X and Y
        // after them.
        let mut explicit = C37_EXPLICIT_BUTTONS[..C37_EXPLICIT_BUTTONS.len() - 1].to_vec();
        explicit.extend([
            0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x02,
            0x81, 0x06, 0xC0,
        ]);
        assert_eq!(
            numbers(&plan(&explicit)),
            [
                (1, 0),
                (2, 1),
                (3, 2),
                (5, 3),
                (7, 4),
                (8, 5),
                (9, 6),
                (10, 7),
                (6, 8)
            ]
        );
    }

    #[test]
    fn a_button_array_says_none_with_a_value_it_does_not_select() {
        let plan = plan(C08_BUTTON_ARRAY);
        assert_eq!(
            plan.arrays,
            [ButtonArray {
                first: control(0, 8, (1, 5)),
                slots: 2,
                ranges: heapless::Vec::from_slice(&[(1, 5)]).unwrap(),
                none: 0,
                buttons: held(&[1, 2, 3, 4, 5]),
            }]
        );
        assert_eq!(plan.buttons(), held(&[1, 2, 3, 4, 5]));
        assert!(plan.buttons.is_empty());
        let array = &plan.arrays[0];
        assert_eq!(array.value(1), Some(1));
        assert_eq!(array.value(5), Some(5));
        assert_eq!(array.value(6), None);
    }

    #[test]
    fn a_button_array_with_no_button_pressed_says_none_with_it() {
        // Buttons 0 to 3 selected by 0 to 3: 0 is No Button Pressed.
        let descriptor = [
            0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, //
            0x05, 0x09, 0x19, 0x00, 0x29, 0x03, 0x15, 0x00, 0x25, 0x03, //
            0x75, 0x08, 0x95, 0x01, 0x81, 0x00, //
            0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F, //
            0x95, 0x02, 0x81, 0x06, 0xC0,
        ];
        let plan = plan(&descriptor);
        assert_eq!(plan.arrays[0].none, 0);
        assert_eq!(plan.buttons(), held(&[1, 2, 3]));
    }

    #[test]
    fn a_button_array_that_cannot_say_none_is_left_out() {
        // Buttons 1 to 256 selected by every value of a byte.
        let descriptor = [
            0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, //
            0x05, 0x09, 0x19, 0x01, 0x2A, 0x00, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, //
            0x75, 0x08, 0x95, 0x01, 0x81, 0x00, //
            0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F, //
            0x95, 0x02, 0x81, 0x06, 0xC0,
        ];
        let plan = plan(&descriptor);
        assert!(plan.arrays.is_empty());
        assert_eq!(plan.buttons(), Buttons::empty());
    }

    #[test]
    fn a_numbered_mouse_beside_a_keyboard() {
        assert_eq!(mice(C11_MOUSE_AND_KEYBOARD), [spec(0, 0, Some(1))]);
        let plan = plan(C11_MOUSE_AND_KEYBOARD);
        assert_eq!(plan.report_id(), Some(1));
        assert_eq!(plan.length(), 4);
        assert_eq!(plan.axis(Axis::X), Some(byte(16)));
        assert_eq!(plan.buttons[0], (1, button(8)));
        assert!(plan.matches(&[1, 0, 0, 0]));
        assert!(!plan.matches(&[2, 0, 0, 0]));
        assert!(!plan.matches(&[]));
    }

    #[test]
    fn a_vendor_collection_is_never_a_mouse() {
        assert_eq!(mice(C12_VENDOR_BEFORE_MOUSE), [spec(1, 1, Some(1))]);
        let inside = plan(C31_VENDOR_INSIDE_MOUSE);
        assert_eq!(inside.axis(Axis::X), Some(byte(24)));
        // The vendor bytes are left as the device sends them.
        assert!(
            inside
                .rest
                .iter()
                .all(|rest| rest.first.range().offset() != 8)
        );
    }

    #[test]
    fn what_is_not_a_relative_mouse() {
        assert_eq!(
            mice(C27_ABSOLUTE_POINTER),
            [MouseSpec {
                movement: Movement::Absolute,
                ..spec(0, 0, None)
            }]
        );
        let tablet = model(C27_ABSOLUTE_POINTER);
        let mouse = tablet.mice().next().unwrap();
        assert_eq!(FieldPlan::new(&tablet, mouse), Err(PlanError::Absolute));

        for descriptor in [
            C28_DIGITIZER,
            C36_LATE_REPORT_ID,
            C41_ONE_BYTE_255,
            C43_RESERVED_COLLECTION,
        ] {
            assert_eq!(mice(descriptor), [], "{descriptor:02X?}");
        }

        // X relative and Y absolute.
        let mixed = [
            0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95,
            0x01, //
            0x09, 0x30, 0x81, 0x06, 0x09, 0x31, 0x81, 0x02, 0xC0,
        ];
        assert_eq!(mice(&mixed), []);
    }

    #[test]
    fn a_pointer_collection_is_a_mouse() {
        assert_eq!(mice(C40_POINTER_ONLY), [spec(0, 0, None)]);
        assert_eq!(plan(C40_POINTER_ONLY), plan(C01_APPENDIX_E10));
    }

    #[test]
    fn null_state_axes_are_axes() {
        let plan = plan(C38_NULL_STATE);
        assert_eq!(
            axes(&plan),
            [Some(byte(0)), Some(byte(8)), None, None, None]
        );
    }

    #[test]
    fn several_mice_in_one_descriptor() {
        let mut descriptor = Vec::new();
        for id in [1, 2] {
            descriptor.extend_from_slice(&C40_POINTER_ONLY[..6]);
            descriptor.extend([0x85, id]);
            descriptor.extend_from_slice(&C40_POINTER_ONLY[6..]);
        }
        assert_eq!(
            mice(&descriptor),
            [spec(0, 0, Some(1)), spec(1, 1, Some(2))]
        );
    }

    #[test]
    fn plans_that_cannot_be_made() {
        // Case 1 with 64 bytes of padding: longer than a report built.
        let mut long = C01_APPENDIX_E10[..C01_APPENDIX_E10.len() - 2].to_vec();
        long.extend([0x75, 0x08, 0x95, 0x40, 0x81, 0x01, 0xC0, 0xC0]);
        let long = model(&long);
        let mouse = long.mice().next().unwrap();
        assert_eq!(FieldPlan::new(&long, mouse), Err(PlanError::TooLong));

        // X and Y from 1 to 127: they cannot say nothing moved.
        let mut unmoving = C01_APPENDIX_E10.to_vec();
        unmoving[39] = 0x01;
        let unmoving = model(&unmoving);
        let mouse = unmoving.mice().next().unwrap();
        assert_eq!(FieldPlan::new(&unmoving, mouse), Err(PlanError::NoRest));

        // Case 1 with 33 more data fields of a bit each.
        let mut busy = C01_APPENDIX_E10[..C01_APPENDIX_E10.len() - 2].to_vec();
        busy.extend([0x75, 0x01, 0x95, 0x01]);
        busy.extend([0x81, 0x02].repeat(super::REST_FIELDS));
        busy.extend([0xC0, 0xC0]);
        let busy = model(&busy);
        let mouse = busy.mice().next().unwrap();
        assert_eq!(FieldPlan::new(&busy, mouse), Err(PlanError::TooComplex));

        let e10 = model(C01_APPENDIX_E10);
        assert_eq!(
            FieldPlan::new(&e10, spec(0, 9, None)),
            Err(PlanError::Mismatch)
        );
    }

    #[test]
    fn case_10_the_hut_example_scales_the_wheel_by_8_at_7() {
        let plan = plan(C10_MOUSE_WITH_MULTIPLIER);
        assert_eq!(plan.axis(Axis::Wheel), Some(byte(24)));
        let [resolution] = plan.resolutions() else {
            panic!("not exactly one multiplier");
        };
        assert_eq!(resolution.report_id(), None);
        assert_eq!(resolution.control(), control(0, 4, (0, 15)));
        let applies = Axis::ALL.map(|axis| resolution.applies_to(axis));
        assert_eq!(applies, [false, false, false, true, false]);
        let effective = |value: u8| resolution.effective(&[value]);
        assert_eq!(effective(7), Some(Multiplier::new(8, 1).unwrap()));
        assert_eq!(effective(0), Some(Multiplier::ONE));
        assert_eq!(effective(15), Some(Multiplier::new(16, 1).unwrap()));
        assert_eq!(resolution.effective(&[]), None);
        assert_eq!(effective(7).unwrap().counts(3), 24);
    }

    #[test]
    fn case_32_each_multiplier_scales_its_own_wheel() {
        let plan = plan(C32_TWO_MULTIPLIERS);
        let [vertical, horizontal] = plan.resolutions() else {
            panic!("not exactly two multipliers");
        };
        let applies =
            |resolution: &ResolutionPlan| Axis::ALL.map(|axis| resolution.applies_to(axis));
        assert_eq!(applies(vertical), [false, false, false, true, false]);
        assert_eq!(applies(horizontal), [false, false, false, false, true]);
        assert_eq!(vertical.control(), control(0, 2, (0, 1)));
        assert_eq!(horizontal.control(), control(8, 2, (0, 1)));
        let four = Some(Multiplier::new(4, 1).unwrap());
        assert_eq!(vertical.effective(&[0x01, 0x00]), four);
        assert_eq!(vertical.effective(&[0x00, 0x01]), Some(Multiplier::ONE));
        assert_eq!(horizontal.effective(&[0x00, 0x01]), four);
    }

    #[test]
    fn case_33_a_multiplier_outside_a_logical_collection_scales_its_report() {
        let plan = plan(C33_REPORT_MULTIPLIER);
        let [resolution] = plan.resolutions() else {
            panic!("not exactly one multiplier");
        };
        let applies = Axis::ALL.map(|axis| resolution.applies_to(axis));
        assert_eq!(applies, [true, true, false, true, false]);
        assert_eq!(resolution.report_id(), Some(1));
        assert_eq!(resolution.control(), control(8, 8, (0, 1)));
        assert_eq!(
            resolution.effective(&[0x01, 0x01]),
            Some(Multiplier::new(8, 1).unwrap())
        );
        // Another report's ID is not this multiplier's report.
        assert_eq!(resolution.effective(&[0x02, 0x01]), None);
    }

    #[test]
    fn case_17_a_multiplier_with_the_mouse_report_id_scales_it() {
        let plan = plan(C17_REUSED_REPORT_ID);
        let [resolution] = plan.resolutions() else {
            panic!("not exactly one multiplier");
        };
        let applies = Axis::ALL.map(|axis| resolution.applies_to(axis));
        assert_eq!(applies, [true, true, false, false, false]);
    }

    #[test]
    fn multipliers_with_a_unit_exponent_and_a_sign() {
        let resolution = |physical: (i32, i32), unit_exponent| ResolutionPlan {
            report_id: None,
            control: control(0, 8, (0, 7)),
            physical: Extent::new(physical.0, physical.1),
            unit_exponent,
            axes: [false, false, false, true, false],
        };
        // Physical 10 to 80 tenths: 1 to 8.
        let tenths = resolution((10, 80), -1);
        assert_eq!(tenths.effective(&[7]), Some(Multiplier::new(8, 1).unwrap()));
        assert_eq!(tenths.effective(&[1]), Some(Multiplier::new(2, 1).unwrap()));
        // Physical -1 to -8: the sense reversed.
        let reversed = resolution((-1, -8), 0);
        assert_eq!(
            reversed.effective(&[7]),
            Some(Multiplier::new(-8, 1).unwrap())
        );
        // Physical 0 to 7 says zero at 0, which nothing divides by.
        assert_eq!(resolution((0, 7), 0).effective(&[0]), None);
        // Physical 1 to 2 over 0 to 7 is fractional between its ends.
        let fraction = resolution((1, 2), 0).effective(&[1]).unwrap();
        assert_eq!((fraction.numerator(), fraction.denominator()), (8, 7));
        assert_eq!(fraction.counts(7), 8);
        assert_eq!(fraction.counts(-7), -8);
        assert_eq!(resolution((1, 8), 19).effective(&[1]), None);
    }

    #[test]
    fn multipliers_are_kept_in_lowest_terms() {
        let multiplier = |numerator, denominator| {
            Multiplier::new(numerator, denominator).map(|m| (m.numerator(), m.denominator()))
        };
        assert_eq!(multiplier(16, 2), Some((8, 1)));
        assert_eq!(multiplier(-3, 6), Some((-1, 2)));
        assert_eq!(multiplier(3, -6), Some((-1, 2)));
        assert_eq!(multiplier(0, 1), None);
        assert_eq!(multiplier(1, 0), None);
        assert_eq!(multiplier(i128::MAX, 1), None);
        assert_eq!(Multiplier::ONE.counts(i64::MAX), i64::MAX);
        assert_eq!(Multiplier::new(2, 1).unwrap().counts(i64::MIN), i64::MIN);
    }

    #[test]
    fn controls_read_null_values_as_none() {
        let axis = byte(0);
        assert_eq!(axis.read(&[0x81]), Ok(Some(-127)));
        assert_eq!(axis.read(&[0x80]), Ok(None));
        let mut report = vec![0xAA];
        axis.write(&mut report, -2).unwrap();
        assert_eq!(report, [0xFE]);
        assert!(axis.read(&[]).is_err());
    }

    #[test]
    fn rest_values_say_nothing() {
        let extent = Extent::new;
        assert_eq!(Control::rest(extent(-127, 127), 8, true), Some(0));
        assert_eq!(Control::rest(extent(1, 5), 8, false), Some(0));
        assert_eq!(Control::rest(extent(0, 254), 8, false), Some(0));
        assert_eq!(Control::null(extent(0, 254), 8, false), Some(255));
        assert_eq!(Control::null(extent(1, 255), 8, false), Some(0));
        assert_eq!(Control::null(extent(0, 255), 8, false), None);
        assert_eq!(Control::null(extent(-127, 127), 8, true), Some(-128));
        assert_eq!(Control::null(extent(-128, 127), 8, true), None);
        assert_eq!(Control::rest(extent(1, 255), 8, false), Some(0));
        assert_eq!(Control::rest(extent(0, 1), 1, false), Some(0));
    }
}
