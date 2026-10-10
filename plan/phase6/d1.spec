<<<OLD
use processor::SvmFeatures;
use svm::{ControlArea, SaveArea};
===
use processor::SvmFeatures;
use svm::{CleanBits, ControlArea, SaveArea};
>>>
<<<OLD
/// The first rule the control block with `control` and `save` breaks, judged
/// against `limits` for a guest that was told of `features` and runs with
/// paging on where `paging` says so.
///
/// # Errors
///
/// The [`Refusal`] naming the rule.
pub fn validate(
    control: &ControlArea,
    save: &SaveArea,
    paging: bool,
    features: SvmFeatures,
    limits: Limits,
) -> Result<(), Refusal> {
===
/// The groups of registers a rule is about on its own: the control, debug and
/// feature registers, the segments whose attributes decide the mode, and the
/// supervisor shadow-stack controls.
pub const RULED: CleanBits = CleanBits::CONTROL_REGISTERS
    .union(CleanBits::DEBUG_REGISTERS)
    .union(CleanBits::SEGMENTS)
    .union(CleanBits::CONTROL_FLOW);

/// The first rule the control block with `control` and `save` breaks, judged
/// against `limits` for a guest that was told of `features` and runs with
/// paging on where `paging` says so.
///
/// The rules about the registers alone are judged where `registers` says so,
/// and otherwise taken as kept: by registers out of a block judged before, or
/// left by the processor at its guest's exit.
///
/// # Errors
///
/// The [`Refusal`] naming the rule.
pub fn validate(
    control: &ControlArea,
    save: &SaveArea,
    paging: bool,
    features: SvmFeatures,
    limits: Limits,
    registers: bool,
) -> Result<(), Refusal> {
>>>
<<<OLD
    if control.nested_paging.enabled() && !paging {
        return Err(Refusal::NestedPagingUnpaged);
    }
    match vcpu::check(&masked(control, features), save, limits) {
        Some(invalid) => Err(invalid.into()),
        None => Ok(()),
    }
}
===
    if control.nested_paging.enabled() && !paging {
        return Err(Refusal::NestedPagingUnpaged);
    }
    let control = masked(control, features);
    let invalid = if registers {
        vcpu::check(&control, save, limits)
    } else {
        vcpu::controls(&control, save, limits)
    };
    match invalid {
        Some(invalid) => Err(invalid.into()),
        None => Ok(()),
    }
}
>>>
