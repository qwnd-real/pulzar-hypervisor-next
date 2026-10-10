/// Whether the guest's controller has a maskable interrupt the guest would
/// take now, against its own task priority: in the model, or — where the
/// hardware drives the guest's controller — in the backing page, which is the
/// authority for what the hardware holds and is consulted rather than
/// harvested while the guest's guest runs.
fn interrupt_owed(vcpu: &Vcpu) -> bool {
    vlapic::nominate().is_ok_and(|nomination| nomination.deliverable.is_some())
        || (vlapic::avic_accelerated(vcpu) && vlapic::avic_deliverable().unwrap_or(false))
}

/// Whether the guest's guest running on `vcpu` could be interrupted: its
/// interrupt flag set, and — unless it `halted` — no interrupt shadow.
fn interruptible(vcpu: &Vcpu, halted: bool) -> bool {
    RFlags::from_bits_retain(vcpu.save().rflags).contains(RFlags::INTERRUPT_FLAG)
        && (halted || !vcpu.control().interrupt_state.interrupt_shadow())
}

