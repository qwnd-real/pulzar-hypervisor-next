<<<OLD
    /// The block asks for nested paging for its guest, and the guest was not
    /// told of it: nothing composes tables for its guests.
    NestedPaging,
    /// The block lets its guest's interrupt flag mask the guest's own
    /// interrupts, which is not carried out for a guest's guest.
    UnmaskedInterrupts,
===
    /// The block asks for nested paging for its guest, and the guest was not
    /// told of it: nothing composes tables for its guests.
    NestedPaging,
>>>
<<<OLD
            Self::NestedPaging => f.write_str("the control block enables nested paging"),
            Self::UnmaskedInterrupts => {
                f.write_str("the control block leaves interrupt masking unvirtualized")
            }
===
            Self::NestedPaging => f.write_str("the control block enables nested paging"),
>>>
<<<OLD
    if control.nested_paging.enabled() && !features.contains(SvmFeatures::NESTED_PAGING) {
        return Err(Refusal::NestedPaging);
    }
    if !control.interrupt_control.intercept_interrupt_masking() {
        return Err(Refusal::UnmaskedInterrupts);
    }
===
    if control.nested_paging.enabled() && !features.contains(SvmFeatures::NESTED_PAGING) {
        return Err(Refusal::NestedPaging);
    }
>>>
<<<OLD
        let mut vmcb = valid();
        vmcb.control.intercept_1 |= Intercepts1::INTR | Intercepts1::NMI;
        vmcb.control.interrupt_control = vmcb
            .control
            .interrupt_control
            .with_intercept_interrupt_masking(true);
        let told = SvmFeatures::NESTED_PAGING;
===
        let mut vmcb = valid();
        vmcb.control.intercept_1 |= Intercepts1::INTR | Intercepts1::NMI;
        let told = SvmFeatures::NESTED_PAGING;
>>>
<<<OLD
        let mut unmasked = vmcb;
        unmasked.control.interrupt_control = unmasked
            .control
            .interrupt_control
            .with_intercept_interrupt_masking(false);
        assert_eq!(
            supported(&unmasked.control, told),
            Err(Refusal::UnmaskedInterrupts)
        );

        for (missing, refusal) in [
===
        for (missing, refusal) in [
>>>
