<<<OLD
pub(crate) fn deliverable() -> Result<bool, VlapicError> {
    let activation = ACTIVATED.get().ok_or(VlapicError::NotProvisioned)?;
    let vlapic = current()?;
    let page = activation.page(vlapic.index().get())?;
    let spurious = activation
        .word(page, Register::SPURIOUS.offset())?
        .load(Ordering::SeqCst);
    if spurious & SOFTWARE_ENABLE == 0 {
        return Ok(false);
    }
    let task = activation
        .word(page, Register::TASK_PRIORITY.offset())?
        .load(Ordering::SeqCst);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "only the low byte of the task priority register carries meaning"
    )]
    let task = task as u8;
    let servicing = activation.highest(page, Register::IN_SERVICE, Ordering::SeqCst)?;
    let processor = priority::processor_priority(Priority::new(task), servicing);
    Ok(activation
        .highest(page, Register::INTERRUPT_REQUEST, Ordering::SeqCst)?
        .is_some_and(|vector| priority::deliverable(vector, processor)))
}
===
pub(crate) fn deliverable() -> Result<bool, VlapicError> {
    let activation = ACTIVATED.get().ok_or(VlapicError::NotProvisioned)?;
    let vlapic = current()?;
    let page = activation.page(vlapic.index().get())?;
    Ok(highest_deliverable(activation, page)?.is_some())
}

/// Takes the interrupt this processor's backing page holds that its guest
/// would take at this instant, as the hardware takes one it delivers: out of
/// the request bank and into the in-service bank — or answers `None` where the
/// page holds nothing the guest would take.
///
/// For a delivery the software performs out of the page while the hardware
/// cannot: the guest's own guest is running, never with this controller, and
/// the guest left that guest to take the guest's interrupts. The guest then
/// retires the vector against the page as though the hardware had delivered
/// it — out of the in-service bank, with the trigger mode the request bank's
/// publication left beside it — so nothing else of the delivery is owed.
///
/// Only this processor takes a bit out of its page's request bank, and it does
/// so only while the hardware is not driving the page, so the vector found is
/// the one taken. Another processor may set request bits meanwhile, which is
/// why the bank is changed one atomic bit at a time.
///
/// # Errors
///
/// As [`crate::read_msr`].
pub(crate) fn take_deliverable() -> Result<Option<Vector>, VlapicError> {
    let activation = ACTIVATED.get().ok_or(VlapicError::NotProvisioned)?;
    let vlapic = current()?;
    let page = activation.page(vlapic.index().get())?;
    let Some(vector) = highest_deliverable(activation, page)? else {
        return Ok(None);
    };
    let (within, bit) = bank_bit(vector);
    activation
        .word(page, Register::INTERRUPT_REQUEST.offset() + within)?
        .fetch_and(!bit, Ordering::AcqRel);
    activation
        .word(page, Register::IN_SERVICE.offset() + within)?
        .fetch_or(bit, Ordering::AcqRel);
    Ok(Some(vector))
}

/// The highest interrupt the backing page at `page` holds that its guest would
/// take at this instant, against the priority its task priority and in-service
/// bank impose — or `None`, for a page holding none or a controller its guest
/// has software-disabled.
///
/// Every load sequentially consistent, for the reason [`deliverable`] gives.
fn highest_deliverable(
    activation: &Activation,
    page: PhysAddr,
) -> Result<Option<Vector>, VlapicError> {
    let spurious = activation
        .word(page, Register::SPURIOUS.offset())?
        .load(Ordering::SeqCst);
    if spurious & SOFTWARE_ENABLE == 0 {
        return Ok(None);
    }
    let task = activation
        .word(page, Register::TASK_PRIORITY.offset())?
        .load(Ordering::SeqCst);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "only the low byte of the task priority register carries meaning"
    )]
    let task = task as u8;
    let servicing = activation.highest(page, Register::IN_SERVICE, Ordering::SeqCst)?;
    let processor = priority::processor_priority(Priority::new(task), servicing);
    Ok(activation
        .highest(page, Register::INTERRUPT_REQUEST, Ordering::SeqCst)?
        .filter(|&vector| priority::deliverable(vector, processor)))
}
>>>
