//! The boot protocol's mouse report (HID 1.11 Appendix B.2).
//!
//! A boot mouse's report has a fixed layout that a host may use without its
//! report descriptor, and does once it sets the interface to the boot
//! protocol: buttons 1 to 3 in bits 0 to 2 of byte 0, then X and Y as signed
//! bytes from -127 to 127, then bytes the device defines; at most 8 bytes,
//! and no report ID (Appendix B). Bits 3 to 7 of byte 0 belong to the device
//! too: Appendix B.2's descriptor declares them as constant padding after the
//! three buttons, though its table says bits 4 to 7. Byte 3 is commonly a
//! wheel, which a device shows by sending it.

use heapless::Vec;

use super::{
    Axis,
    bits::BitRange,
    model::Extent,
    mouse::{Control, FieldPlan, Rest},
};

/// Bytes of the layout's own part: byte 0 of buttons, X and Y.
const BOOT_BYTES: usize = 3;

/// Buttons 1 to 3, bits 0 to 2 of byte 0.
const BUTTONS: [(u16, Control); 3] = [(1, button(0)), (2, button(1)), (3, button(2))];

/// X, byte 1.
const X: Control = displacement(1);

/// Y, byte 2.
const Y: Control = displacement(2);

/// The wheel, byte 3.
const WHEEL: Control = displacement(3);

/// Byte 0 of buttons, at rest when no template says otherwise.
const BUTTONS_AT_REST: Rest = Rest {
    first: button(0),
    count: 3,
    value: 0,
    relative: false,
};

/// X and Y, always at rest.
const MOTION_AT_REST: Rest = Rest {
    first: X,
    count: 2,
    value: 0,
    relative: true,
};

/// The wheel, always at rest.
const WHEEL_AT_REST: Rest = Rest {
    first: WHEEL,
    count: 1,
    value: 0,
    relative: true,
};

impl FieldPlan {
    /// The plan of a mouse's report in the boot protocol, for a device whose
    /// boot reports are `length` bytes long; one of at least 4 bytes has a
    /// wheel in byte 3.
    #[must_use]
    pub fn boot(length: usize) -> Self {
        let wheel = length > BOOT_BYTES;
        let mut axes = [None; Axis::ALL.len()];
        axes[Axis::X as usize] = Some(X);
        axes[Axis::Y as usize] = Some(Y);
        let rest = if wheel {
            axes[Axis::Wheel as usize] = Some(WHEEL);
            Vec::from_array([BUTTONS_AT_REST, MOTION_AT_REST, WHEEL_AT_REST])
        } else {
            Vec::from_array([BUTTONS_AT_REST, MOTION_AT_REST])
        };
        Self {
            report_id: None,
            length: if wheel { BOOT_BYTES + 1 } else { BOOT_BYTES },
            axes,
            buttons: Vec::from_array(BUTTONS),
            arrays: Vec::new(),
            rest,
            resolutions: Vec::new(),
        }
    }
}

/// A button, bit `bit` of byte 0.
const fn button(bit: u32) -> Control {
    Control {
        range: bit_range(bit, 1),
        signed: false,
        logical: Extent::new(0, 1),
    }
}

/// A signed byte from -127 to 127, byte `index` of the report.
const fn displacement(index: u32) -> Control {
    Control {
        range: bit_range(8 * index, 8),
        signed: true,
        logical: Extent::new(-127, 127),
    }
}

/// The range `offset` and `size` name, for the constants above, where a size
/// out of range fails to compile.
const fn bit_range(offset: u32, size: u8) -> BitRange {
    match BitRange::new(offset, size) {
        Some(range) => range,
        None => panic!("a boot report's controls are 1 to 8 bits"),
    }
}
