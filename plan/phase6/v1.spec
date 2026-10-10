<<<OLD
#[must_use]
pub fn check(control: &ControlArea, save: &SaveArea, limits: Limits) -> Option<Invalid> {
    let bits = limits.physical_bits;
    if let Some(invalid) = state(save, limits) {
        return Some(invalid);
    }
    if !control
===
#[must_use]
pub fn check(control: &ControlArea, save: &SaveArea, limits: Limits) -> Option<Invalid> {
    state(save, limits).or_else(|| controls(control, save, limits))
}

/// The first rule of [`check`]'s that is about more than the block's own
/// registers, or `None` if it breaks none of those.
///
/// Every rule [`check`] applies is either one of these or one about the
/// state-save area's registers alone — the control, debug and feature
/// registers, and the supervisor shadow-stack controls. A block whose
/// registers are already known to keep their rules is judged in full by these:
/// one whose registers were taken from a block judged before, or left by the
/// processor at its guest's last exit.
#[must_use]
pub fn controls(control: &ControlArea, save: &SaveArea, limits: Limits) -> Option<Invalid> {
    let bits = limits.physical_bits;
    if !control
>>>
