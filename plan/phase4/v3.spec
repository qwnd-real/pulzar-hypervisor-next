<<<OLD
pub fn deliverable() -> Result<bool, VlapicError> {
    activation::deliverable()
}
===
pub fn deliverable() -> Result<bool, VlapicError> {
    activation::deliverable()
}

/// Takes the interrupt this processor's backing page holds that its guest
/// would take at this instant, moving it from requested to in service as the
/// hardware does when it delivers one — or `None` where there is none.
///
/// For the guest's interrupts while a guest of the guest's own runs and the
/// guest leaves its interrupts to that guest: they are delivered there by
/// injection, and the guest retires each against the page as though the
/// hardware had delivered it. What the model still holds is the caller's to
/// hand over first, through [`hand_over`].
///
/// # Errors
///
/// As [`crate::read_msr`].
pub fn take() -> Result<Option<Vector>, VlapicError> {
    activation::take_deliverable()
}
>>>
