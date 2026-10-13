//! Reading a mouse's reports, and building reports to stand in for them.
//!
//! Both go by a [`FieldPlan`], and neither scales anything: what a report
//! says is in the device's own counts, and what is to be reported is
//! expected in them too.
//!
//! A report built to stand in for the device's starts from the device's last
//! report, so that whatever the plan does not model — vendor fields, a
//! battery level, buttons beyond the ones tracked — reads as the device
//! sent it. Movement is the exception: a relative field is put at rest, or
//! the device's last movement would be reported again.

use heapless::Vec;
use thiserror::Error;

use super::{
    Axis, Buttons, Motion, MouseState, Observation,
    mouse::{FieldPlan, SYNTHESIZED_BYTES},
};

/// What one of the mouse's reports says.
///
/// A control holding a value outside its logical extents holds no value:
/// "the current value for the respective control will not be modified"
/// (HID 1.11 §5.10), so its axis moves by zero and its button is not
/// reported on. So are the controls a short report does not reach, and the
/// report is marked short. `report` must be one of the mouse's: see
/// [`FieldPlan::matches`].
#[must_use]
pub fn decode(plan: &FieldPlan, report: &[u8]) -> Observation {
    let mut observation = Observation::default();
    for axis in Axis::ALL {
        let Some(control) = plan.axis(axis) else {
            continue;
        };
        match control.read(report) {
            Ok(Some(value)) => observation.motion.set(axis, value),
            Ok(None) => {}
            Err(_) => observation.short = true,
        }
    }
    for &(number, control) in &plan.buttons {
        let button = Buttons::button(number).unwrap_or_default();
        match control.read(report) {
            Ok(Some(value)) => {
                observation.reported |= button;
                observation.pressed.set(button, value == 1);
            }
            Ok(None) => {}
            Err(_) => observation.short = true,
        }
    }
    for array in &plan.arrays {
        let mut pressed = Buttons::empty();
        let mut whole = true;
        for slot in 0..array.slots {
            match array.first.nth(slot).map(|control| control.read(report)) {
                Some(Ok(Some(value))) => pressed |= array.button(value).unwrap_or_default(),
                Some(Ok(None)) => {}
                Some(Err(_)) | None => whole = false,
            }
        }
        // An array lists the buttons held, so every button it can list is
        // reported on — unless some of its slots are missing.
        if whole {
            observation.reported |= array.buttons;
            observation.pressed |= pressed;
        } else {
            observation.short = true;
        }
    }
    observation
}

/// A report built to stand in for one of the device's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Encoded {
    /// The report, its ID first if the mouse has one.
    pub report: Vec<u8, SYNTHESIZED_BYTES>,
    /// The movement the report could not carry: what lay beyond an axis's
    /// logical extents, and all of it for an axis the report does not have
    /// or does not reach.
    pub remainder: Motion,
    /// The buttons the report says are held: those of the state the report
    /// can say so of. An array with fewer slots than buttons held lists the
    /// lowest-numbered ones.
    pub pressed: Buttons,
}

/// Why a report could not be built.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum EncodeError {
    /// The device's report to start from is longer than a report built.
    #[error("the template is longer than {SYNTHESIZED_BYTES} bytes")]
    TemplateTooLong,
}

/// Builds a report carrying `state`, starting from `template`, the device's
/// last report, or from nothing if it has not sent one.
///
/// The report is as long as the template, since a device sends a report
/// the same length each time, or without one as long as the plan's report.
/// Each axis carries as much of its movement as its logical extents allow
/// and the rest is returned, so that nothing is lost over successive
/// reports. Every field the plan knows of that is not part of the state is
/// put at rest if it is relative, or if there is no template.
///
/// # Errors
///
/// [`EncodeError::TemplateTooLong`] if the template is longer than a report
/// built.
pub fn encode(
    plan: &FieldPlan,
    template: &[u8],
    state: &MouseState,
) -> Result<Encoded, EncodeError> {
    let mut report: Vec<u8, SYNTHESIZED_BYTES> =
        Vec::from_slice(template).map_err(|_| EncodeError::TemplateTooLong)?;
    let fresh = template.is_empty();
    if fresh {
        // The plan's length was checked against the capacity when it was
        // made.
        report
            .resize(plan.length(), 0)
            .map_err(|_| EncodeError::TemplateTooLong)?;
    }
    if let (Some(id), Some(first)) = (plan.report_id(), report.first_mut()) {
        *first = id;
    }
    // A control the report does not reach is not sent, which is how a
    // device's shorter report is followed; whatever it would have carried
    // stays with the caller.
    for rest in plan.rest.iter().filter(|rest| rest.relative || fresh) {
        for control in (0..rest.count).filter_map(|index| rest.first.nth(index)) {
            _ = control.write(&mut report, rest.value);
        }
    }

    let mut remainder = state.motion;
    for axis in Axis::ALL {
        let Some(control) = plan.axis(axis) else {
            continue;
        };
        let wanted = state.motion.get(axis);
        let logical = control.logical();
        let sent = wanted.clamp(i64::from(logical.min), i64::from(logical.max));
        if control.write(&mut report, sent).is_ok() {
            remainder.set(axis, wanted.saturating_sub(sent));
        }
    }

    let mut pressed = Buttons::empty();
    for &(number, control) in &plan.buttons {
        let button = Buttons::button(number).unwrap_or_default();
        let held = state.buttons.contains(button);
        if control.write(&mut report, i64::from(held)).is_ok() && held {
            pressed |= button;
        }
    }
    for array in &plan.arrays {
        let waiting = state
            .buttons
            .intersection(array.buttons)
            .difference(pressed);
        let mut waiting = (1..=Buttons::COUNT).filter_map(|number| {
            Buttons::button(number)
                .filter(|&button| waiting.contains(button))
                .map(|button| (number, button))
        });
        for control in (0..array.slots).filter_map(|slot| array.first.nth(slot)) {
            let next = waiting.next();
            let value = next
                .and_then(|(number, _)| array.value(number))
                .unwrap_or(array.none);
            if control.write(&mut report, value).is_ok() {
                pressed |= next.map(|(_, button)| button).unwrap_or_default();
            }
        }
    }

    Ok(Encoded {
        report,
        remainder,
        pressed,
    })
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use proptest::prelude::*;

    use super::{EncodeError, decode, encode};
    use crate::hid::{
        Axis, Buttons, FieldPlan, Motion, MouseState, Observation, ReportDescriptor,
        SYNTHESIZED_BYTES, corpus::*,
    };

    /// The plan of the descriptor's first mouse.
    fn plan(descriptor: &[u8]) -> FieldPlan {
        let mut model = ReportDescriptor::new();
        model.parse(descriptor).unwrap();
        let mouse = model.mice().next().unwrap();
        FieldPlan::new(&model, mouse).unwrap()
    }

    fn held(numbers: &[u16]) -> Buttons {
        numbers.iter().fold(Buttons::empty(), |set, &number| {
            set.union(Buttons::button(number).unwrap())
        })
    }

    fn moved(x: i64, y: i64) -> Motion {
        Motion {
            x,
            y,
            ..Motion::NONE
        }
    }

    fn state(motion: Motion, buttons: &[u16]) -> MouseState {
        MouseState {
            motion,
            buttons: held(buttons),
        }
    }

    #[test]
    fn appendix_e10_reports_decode() {
        let plan = plan(C01_APPENDIX_E10);
        // Buttons 1 and 3 held, X -1, Y 2.
        assert_eq!(
            decode(&plan, &[0b0000_0101, 0xFF, 0x02]),
            Observation {
                motion: moved(-1, 2),
                pressed: held(&[1, 3]),
                reported: held(&[1, 2, 3]),
                short: false,
            }
        );
    }

    #[test]
    fn values_outside_the_extents_change_nothing() {
        // -128 is outside -127 to 127, flagged Null State or not.
        for descriptor in [C38_NULL_STATE, C01_APPENDIX_E10] {
            let plan = plan(descriptor);
            let report = if plan.length() == 2 {
                vec![0x80, 0x05]
            } else {
                vec![0x00, 0x80, 0x05]
            };
            assert_eq!(decode(&plan, &report).motion, moved(0, 5));
        }
        // Two-bit buttons from 0 to 1: 2 and 3 are no value.
        let descriptor = [
            0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x05, 0x09, 0x19, 0x01, 0x29, 0x02, //
            0x15, 0x00, 0x25, 0x01, 0x75, 0x02, 0x95, 0x02, 0x81, 0x02, //
            0x75, 0x04, 0x95, 0x01, 0x81, 0x01, //
            0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F, //
            0x75, 0x08, 0x95, 0x02, 0x81, 0x06, 0xC0,
        ];
        let plan = plan(&descriptor);
        // Button 1 holds 1, button 2 holds 3.
        let observation = decode(&plan, &[0b1101, 0, 0]);
        assert_eq!(observation.pressed, held(&[1]));
        assert_eq!(observation.reported, held(&[1]));
        assert_eq!(observation.buttons_after(held(&[2])), held(&[1, 2]));
    }

    #[test]
    fn a_short_report_leaves_what_it_does_not_reach() {
        let plan = plan(C01_APPENDIX_E10);
        let observation = decode(&plan, &[0b0000_0001]);
        assert!(observation.short);
        assert_eq!(observation.motion, Motion::NONE);
        assert_eq!(observation.pressed, held(&[1]));
        assert_eq!(observation.reported, held(&[1, 2, 3]));
    }

    #[test]
    fn button_arrays_decode_to_the_buttons_listed() {
        let plan = plan(C08_BUTTON_ARRAY);
        let observation = decode(&plan, &[0x01, 0x03, 0x05, 0xFB]);
        assert_eq!(observation.pressed, held(&[1, 3]));
        assert_eq!(observation.reported, held(&[1, 2, 3, 4, 5]));
        assert_eq!(observation.motion, moved(5, -5));
        let none = decode(&plan, &[0x00, 0x00, 0x00, 0x00]);
        assert_eq!(none.pressed, Buttons::empty());
        assert_eq!(none.reported, held(&[1, 2, 3, 4, 5]));
        // Without its second slot, the array says nothing.
        let short = decode(&plan, &[0x02]);
        assert!(short.short);
        assert_eq!(short.reported, Buttons::empty());
    }

    #[test]
    fn a_report_without_a_template() {
        let plan = plan(C01_APPENDIX_E10);
        let encoded = encode(&plan, &[], &state(moved(5, -3), &[1, 3])).unwrap();
        assert_eq!(encoded.report, [0b0000_0101, 0x05, 0xFD]);
        assert_eq!(encoded.remainder, Motion::NONE);
        assert_eq!(encoded.pressed, held(&[1, 3]));
    }

    #[test]
    fn movement_beyond_the_extents_is_kept() {
        let plan = plan(C01_APPENDIX_E10);
        let encoded = encode(&plan, &[], &state(moved(1000, -1000), &[])).unwrap();
        assert_eq!(encoded.report, [0x00, 0x7F, 0x81]);
        assert_eq!(encoded.remainder, moved(873, -873));
    }

    #[test]
    fn a_template_keeps_what_the_plan_does_not_model() {
        let e10 = plan(C01_APPENDIX_E10);
        // The device's last report: padding bits 3 to 7 set, button 2 held,
        // and movement, which must not be repeated.
        let template = [0b1111_1010, 0x10, 0x20];
        let encoded = encode(&e10, &template, &state(Motion::NONE, &[1])).unwrap();
        assert_eq!(encoded.report, [0b1111_1001, 0x00, 0x00]);

        // Case 31's vendor bytes come through.
        let vendor = plan(C31_VENDOR_INSIDE_MOUSE);
        let template = [0x00, 0xAA, 0xBB, 0x01, 0x01];
        let encoded = encode(&vendor, &template, &state(moved(2, 3), &[])).unwrap();
        assert_eq!(encoded.report, [0x00, 0xAA, 0xBB, 0x02, 0x03]);
    }

    #[test]
    fn a_numbered_report_starts_with_its_id() {
        let plan = plan(C11_MOUSE_AND_KEYBOARD);
        let encoded = encode(&plan, &[], &state(moved(1, 2), &[2])).unwrap();
        assert_eq!(encoded.report, [0x01, 0b0000_0010, 0x01, 0x02]);
    }

    #[test]
    fn a_report_is_as_long_as_its_template() {
        let plan = plan(C01_APPENDIX_E10);
        // A device that sends two bytes: Y is never sent.
        let encoded = encode(&plan, &[0x00, 0x00], &state(moved(4, 9), &[])).unwrap();
        assert_eq!(encoded.report, [0x00, 0x04]);
        assert_eq!(encoded.remainder, moved(0, 9));
        // And one that sends a byte more than its descriptor says.
        let encoded = encode(&plan, &[0x00, 0x00, 0x00, 0x77], &state(moved(4, 9), &[])).unwrap();
        assert_eq!(encoded.report, [0x00, 0x04, 0x09, 0x77]);
        let long = [0; SYNTHESIZED_BYTES + 1];
        assert_eq!(
            encode(&plan, &long, &MouseState::default()),
            Err(EncodeError::TemplateTooLong)
        );
    }

    #[test]
    fn button_arrays_list_the_lowest_buttons_they_have_room_for() {
        let plan = plan(C08_BUTTON_ARRAY);
        let encoded = encode(&plan, &[], &state(Motion::NONE, &[2, 4, 5, 9])).unwrap();
        assert_eq!(encoded.report, [0x02, 0x04, 0x00, 0x00]);
        assert_eq!(encoded.pressed, held(&[2, 4]));
        let none = encode(&plan, &[0x01, 0x02, 0x00, 0x00], &MouseState::default()).unwrap();
        assert_eq!(none.report, [0x00, 0x00, 0x00, 0x00]);
    }

    #[test]
    fn a_million_counts_through_a_byte_arrive_whole() {
        let plan = plan(C04_WHEEL);
        let mut pending = Motion {
            x: 1_000_000,
            wheel: -1_000_000,
            ..Motion::NONE
        };
        let mut arrived = Motion::NONE;
        let mut reports = 0;
        while !pending.is_none() {
            let encoded = encode(&plan, &[], &state(pending, &[])).unwrap();
            let seen = decode(&plan, &encoded.report).motion;
            arrived.x += seen.x;
            arrived.wheel += seen.wheel;
            pending = encoded.remainder;
            reports += 1;
        }
        assert_eq!((arrived.x, arrived.wheel), (1_000_000, -1_000_000));
        assert_eq!(reports, 1_000_000_u32.div_ceil(127));
    }

    #[test]
    fn boot_reports() {
        let plan = FieldPlan::boot(3);
        assert_eq!(plan.length(), 3);
        assert_eq!(plan.report_id(), None);
        assert_eq!(plan.axis(Axis::Wheel), None);
        assert_eq!(
            decode(&plan, &[0b1111_1101, 0x81, 0x7F]),
            Observation {
                motion: moved(-127, 127),
                pressed: held(&[1, 3]),
                reported: held(&[1, 2, 3]),
                short: false,
            }
        );
        let encoded = encode(&plan, &[0xF8, 0x05, 0x05], &state(moved(-2, 1), &[2])).unwrap();
        assert_eq!(encoded.report, [0b1111_1010, 0xFE, 0x01]);

        let wheel = FieldPlan::boot(4);
        assert_eq!(wheel.length(), 4);
        let scroll = Motion {
            wheel: -1,
            ..Motion::NONE
        };
        let encoded = encode(&wheel, &[0x00, 0x00, 0x00, 0x05, 0x66], &state(scroll, &[])).unwrap();
        assert_eq!(encoded.report, [0x00, 0x00, 0x00, 0xFF, 0x66]);
        assert_eq!(decode(&wheel, &encoded.report).motion, scroll);
    }

    /// Descriptors whose mice the properties are run over.
    const MICE: [&[u8]; 6] = [
        C01_APPENDIX_E10,
        C05_WIDE_AXES,
        C08_BUTTON_ARRAY,
        C09_AC_PAN,
        C11_MOUSE_AND_KEYBOARD,
        C18_TWELVE_BIT_AXES,
    ];

    /// A state the plan can carry in one report.
    fn carried(plan: &FieldPlan, motion: [i64; 5], buttons: u32) -> MouseState {
        let mut state = MouseState::default();
        for (axis, wanted) in Axis::ALL.into_iter().zip(motion) {
            if let Some(control) = plan.axis(axis) {
                let logical = control.logical();
                let span = i64::from(logical.max) - i64::from(logical.min) + 1;
                state
                    .motion
                    .set(axis, i64::from(logical.min) + wanted.rem_euclid(span));
            }
        }
        // An array carries as many buttons as it has slots: keep to the
        // lowest ones.
        let mut buttons = Buttons::from_bits_retain(buttons).intersection(plan.buttons());
        if let Some(array) = plan.arrays.first() {
            while buttons.bits().count_ones() > u32::from(array.slots) {
                buttons.remove(Buttons::from_bits_retain(2_u32.pow(buttons.bits().ilog2())));
            }
        }
        state.buttons = buttons;
        state
    }

    proptest! {
        #[test]
        fn what_is_encoded_decodes(
            mouse in 0..MICE.len(),
            motion in any::<[i64; 5]>(),
            buttons in any::<u32>(),
        ) {
            let plan = plan(MICE[mouse]);
            let state = carried(&plan, motion, buttons);
            let encoded = encode(&plan, &[], &state).unwrap();
            prop_assert_eq!(encoded.remainder, Motion::NONE);
            prop_assert_eq!(encoded.pressed, state.buttons);
            prop_assert!(plan.matches(&encoded.report));
            let observation = decode(&plan, &encoded.report);
            prop_assert_eq!(observation.motion, state.motion);
            prop_assert_eq!(observation.pressed, state.buttons);
            prop_assert_eq!(observation.reported, plan.buttons());
            prop_assert!(!observation.short);
        }

        #[test]
        fn encoding_touches_only_what_the_plan_models(
            template in any::<[u8; 5]>(),
            x in -127_i64..=127,
            y in -127_i64..=127,
            buttons in any::<u32>(),
        ) {
            // Case 31: bits 3 to 23 are padding and vendor bytes.
            let plan = plan(C31_VENDOR_INSIDE_MOUSE);
            let state = MouseState {
                motion: moved(x, y),
                buttons: Buttons::from_bits_retain(buttons),
            };
            let encoded = encode(&plan, &template, &state).unwrap();
            prop_assert_eq!(encoded.report[0] / 8, template[0] / 8);
            prop_assert_eq!(&encoded.report[1..3], &template[1..3]);
        }

        #[test]
        fn movement_is_conserved_across_reports(
            mouse in 0..MICE.len(),
            total in any::<[i32; 5]>(),
        ) {
            let plan = plan(MICE[mouse]);
            let total = total.map(i64::from);
            let mut pending = Motion::NONE;
            for (axis, value) in Axis::ALL.into_iter().zip(total) {
                pending.set(axis, value);
            }
            let mut arrived = [0_i64; 5];
            for _ in 0..64 {
                let encoded = encode(&plan, &[], &state(pending, &[])).unwrap();
                let seen = decode(&plan, &encoded.report).motion;
                for (sum, axis) in arrived.iter_mut().zip(Axis::ALL) {
                    *sum += seen.get(axis);
                }
                pending = encoded.remainder;
            }
            for (index, axis) in Axis::ALL.into_iter().enumerate() {
                prop_assert_eq!(arrived[index] + pending.get(axis), total[index]);
            }
        }

        #[test]
        fn boot_and_e10_read_the_same_reports(report in any::<[u8; 3]>()) {
            let boot = decode(&FieldPlan::boot(3), &report);
            let described = decode(&plan(C01_APPENDIX_E10), &report);
            prop_assert_eq!(boot, described);
        }

        #[test]
        fn arbitrary_reports_never_break_decoding(
            mouse in 0..MICE.len(),
            report in proptest::collection::vec(any::<u8>(), 0..=SYNTHESIZED_BYTES),
        ) {
            let plan = plan(MICE[mouse]);
            let observation = decode(&plan, &report);
            prop_assert!(observation.pressed.difference(plan.buttons()).is_empty());
            prop_assert!(observation.reported.difference(plan.buttons()).is_empty());
            let encoded = encode(&plan, &report, &MouseState::default());
            prop_assert!(encoded.is_ok());
        }
    }

    #[test]
    fn the_properties_cover_every_kind_of_control() {
        let plans: Vec<FieldPlan> = MICE.iter().map(|descriptor| plan(descriptor)).collect();
        assert!(plans.iter().any(|plan| !plan.arrays.is_empty()));
        assert!(plans.iter().any(|plan| plan.axis(Axis::Pan).is_some()));
        assert!(plans.iter().any(|plan| plan.report_id().is_some()));
    }
}
