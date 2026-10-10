<<<OLD
//! guest can be interrupted. Where the guest masks its own interrupts and its
//! guest's interrupt flag is clear, nothing opens until it is set, and the
//! interrupt goes in at the first exit after that, or the window.
//!
===
//! guest can be interrupted. Where the guest masks its own interrupts and its
//! guest's interrupt flag is clear, nothing opens until it is set, and the
//! interrupt goes in at the first exit after that, or the window.
//!
//! A non-maskable interrupt of the guest's own is told of or delivered the
//! same way, first. One delivered into the guest's guest starts that guest's
//! blocking, which only its `IRET` ends — and nothing in the processor keeps
//! that blocking for a guest's guest, so the return is intercepted while it
//! lasts, and the blocking ends once a later exit finds that guest past the
//! instruction, exactly as [`inject::Pending`] keeps the guest's own. The
//! guest's own blocking is the guest's throughout: an interrupt it is still
//! blocked for at its `VMRUN` is not owed until it returns from the handler
//! after its guest exits to it.
//!
>>>
<<<OLD
        /// Maskable interrupts.
        const INTR = 1 << 0;
    }
}

impl Intercepted {
    /// What a block intercepting `intercepts` asks to be told of.
    #[must_use]
    pub fn of(intercepts: Intercepts1) -> Self {
        let mut intercepted = Self::empty();
        intercepted.set(Self::INTR, intercepts.contains(Intercepts1::INTR));
        intercepted
    }
}
===
        /// Maskable interrupts.
        const INTR = 1 << 0;
        /// Non-maskable interrupts.
        const NMI = 1 << 1;
    }
}

impl Intercepted {
    /// What a block intercepting `intercepts` asks to be told of.
    #[must_use]
    pub fn of(intercepts: Intercepts1) -> Self {
        let mut intercepted = Self::empty();
        intercepted.set(Self::INTR, intercepts.contains(Intercepts1::INTR));
        intercepted.set(Self::NMI, intercepts.contains(Intercepts1::NMI));
        intercepted
    }
}
>>>
<<<OLD
pub(crate) enum Kind {
    /// Its highest deliverable maskable interrupt.
    Interrupt,
}
===
pub(crate) enum Kind {
    /// A non-maskable interrupt it is owed.
    Nmi,
    /// Its highest deliverable maskable interrupt.
    Interrupt,
}
>>>
<<<OLD
    pub fn enter_inner(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        pending: &Pending,
        slot: AuxiliarySlot,
    ) -> Result<Entered, NestedError> {
===
    pub fn enter_inner(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        pending: &mut Pending,
        slot: AuxiliarySlot,
    ) -> Result<Entered, NestedError> {
>>>
<<<OLD
            Decision::Inject(Kind::Interrupt) => {
                self.close_window(vcpu, slot);
                inject_interrupt(vcpu)?;
            }
===
            Decision::Inject(Kind::Nmi) => {
                self.close_window(vcpu, slot);
                if pending.hand_nmi_on(vcpu) {
                    vcpu.control_mut().event_injection = Event::nmi();
                    self.slots.slot_mut(slot).block_nmi();
                    self.watch_iret(vcpu, slot);
                }
            }
            Decision::Inject(Kind::Interrupt) => {
                self.close_window(vcpu, slot);
                inject_interrupt(vcpu)?;
            }
>>>
<<<OLD
    /// What an entry of the guest's guest in `slot` does about what the guest
    /// is owed itself: a non-maskable interrupt first, as the processor takes
    /// one first, and then a maskable one as the slot's gate admits it — an
    /// exit where the guest intercepts it, an injection where it does not.
    ///
    /// `halted` asks it of a guest's guest that halted rather than of one about
    /// to be entered, whose interrupt shadow holds nothing off: the
    /// architecture recognizes an interrupt at a halt whatever the shadow says.
    pub(crate) fn decide(
        &self,
        vcpu: &Vcpu,
        pending: &Pending,
        slot: AuxiliarySlot,
        halted: bool,
    ) -> Decision {
        if pending.nmi_owed(vcpu) {
            return Decision::Exit(ExitCode::NMI);
        }
        let held = self.slots.slot(slot);
        let gate = held.gate();
        if gate == Gate::Closed || !interrupt_owed(vcpu) {
            return Decision::Nothing;
        }
===
    /// What an entry of the guest's guest in `slot` does about what the guest
    /// is owed itself: a non-maskable interrupt first, as the processor takes
    /// one first, and then a maskable one as the slot's gate admits it — each
    /// an exit where the guest intercepts it, an injection where it does not.
    ///
    /// A non-maskable interrupt the guest's guest is still blocked for waits
    /// for the return that ends the blocking, which is intercepted already;
    /// one that waits for anything else waits for this hypervisor's window.
    ///
    /// `halted` asks it of a guest's guest that halted rather than of one about
    /// to be entered, whose interrupt shadow holds nothing off: the
    /// architecture recognizes an interrupt at a halt whatever the shadow says.
    pub(crate) fn decide(
        &self,
        vcpu: &Vcpu,
        pending: &Pending,
        slot: AuxiliarySlot,
        halted: bool,
    ) -> Decision {
        let held = self.slots.slot(slot);
        let mut waiting = false;
        if pending.nmi_owed(vcpu) {
            if held.intercepted().contains(Intercepted::NMI) {
                return Decision::Exit(ExitCode::NMI);
            }
            if !held.nmi_blocked() {
                if self.injectable(vcpu, slot, halted) {
                    return Decision::Inject(Kind::Nmi);
                }
                waiting = true;
            }
        }
        let gate = held.gate();
        if gate == Gate::Closed || !interrupt_owed(vcpu) {
            return if waiting {
                Decision::Window
            } else {
                Decision::Nothing
            };
        }
>>>
<<<OLD
    /// Whether this hypervisor may inject an event into the guest's guest in
===
    /// Intercepts the return of the guest's guest in `slot` from a
    /// non-maskable interrupt's handler, where this hypervisor is waiting for
    /// one to end the blocking it started and has not seen it yet.
    pub(crate) fn watch_iret(&self, vcpu: &mut Vcpu, slot: AuxiliarySlot) {
        let held = self.slots.slot(slot);
        let control = vcpu.control_mut();
        if !held.nmi_blocked()
            || held.iret_awaiting().is_some()
            || control.intercept_1.contains(Intercepts1::IRET)
        {
            return;
        }
        control.intercept_1 |= Intercepts1::IRET;
        vcpu.soil(CleanBits::INTERCEPTS);
    }

    /// Settles what the exit of the guest's guest in `slot` says about its
    /// return from a non-maskable interrupt's handler, before anything else
    /// is done for the exit.
    ///
    /// An exit at a later instruction than the return that was intercepted
    /// proves it retired, which ends the blocking. The intercepted return
    /// itself is let through once: the instruction pointer it was at is
    /// remembered, and the intercept is left only where the guest asked for
    /// it — so whether the return executed is decided by where the next exit
    /// finds the guest's guest, never by the intercept, which an event that
    /// wins first would make look executed.
    pub fn exiting(&mut self, vcpu: &mut Vcpu, slot: AuxiliarySlot) {
        let rip = vcpu.save().rip;
        let held = self.slots.slot_mut(slot);
        if held.iret_awaiting().is_some_and(|awaited| awaited != rip) {
            held.unblock_nmi();
        }
        let control = vcpu.control_mut();
        if control.exit_code != ExitCode::IRET
            || !held.nmi_blocked()
            || held.iret_awaiting().is_some()
        {
            return;
        }
        held.await_iret(rip);
        control
            .intercept_1
            .set(Intercepts1::IRET, held.route().reflects(ExitCode::IRET));
        vcpu.soil(CleanBits::INTERCEPTS);
    }

    /// Whether this hypervisor may inject an event into the guest's guest in
>>>
<<<OLD
        assert_eq!(
            Intercepted::of(Intercepts1::INTR | Intercepts1::HLT),
            Intercepted::INTR
        );
===
        assert_eq!(
            Intercepted::of(Intercepts1::INTR | Intercepts1::HLT),
            Intercepted::INTR
        );
        assert_eq!(
            Intercepted::of(Intercepts1::NMI | Intercepts1::INTR),
            Intercepted::INTR | Intercepted::NMI
        );
>>>
