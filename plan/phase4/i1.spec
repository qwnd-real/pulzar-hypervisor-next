<<<OLD
    /// Shuts the guest's processor down, as a processor does that cannot
===
    /// Takes one owed non-maskable interrupt out of the guest's hands, for a
    /// guest of the guest's own that takes it in the guest's place — answering
    /// whether there was one the guest could have taken, as
    /// [`Pending::nmi_owed`] judges it.
    ///
    /// Nothing of the guest's own blocking changes: the interrupt is delivered
    /// through the guest's guest's descriptor table, and the guest's guest's
    /// blocking is what it starts.
    pub fn hand_nmi_on(&mut self, vcpu: &Vcpu) -> bool {
        if !self.nmi_owed(vcpu) {
            return false;
        }
        self.nmi -= 1;
        true
    }

    /// Shuts the guest's processor down, as a processor does that cannot
>>>
