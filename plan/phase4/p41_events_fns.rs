    /// What an entry of the guest's guest in `slot` does about what the guest
    /// is owed itself: a non-maskable interrupt first, as the processor takes
    /// one first, and then a maskable one as the slot's gate admits it.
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
        let gate = self.slots.slot(slot).gate();
        if gate == Gate::Closed || !interrupt_owed(vcpu) {
            return Decision::Nothing;
        }
        if gate == Gate::Static || interruptible(vcpu, halted) {
            Decision::Exit(ExitCode::INTR)
        } else {
            Decision::Window
        }
    }

    /// Arms this hypervisor's window in the block of the guest's guest in
    /// `slot`: the block's virtual interrupt, with its exit intercepted, which
    /// the processor raises the moment that guest can be interrupted. The
    /// guest's own request goes out of the block meanwhile, and back when the
    /// window is closed.
    fn arm_window(&mut self, vcpu: &mut Vcpu, slot: AuxiliarySlot) {
        let held = self.slots.slot_mut(slot);
        if held.window() {
            return;
        }
        let control = vcpu.control_mut();
        if held.request().is_none() {
            held.set_request(Some(Request::of(control.interrupt_control)));
        }
        held.set_window(true);
        control.interrupt_control = WINDOW.put(control.interrupt_control);
        control.intercept_1 |= Intercepts1::VINTR;
        vcpu.soil(CleanBits::INTERRUPT | CleanBits::INTERCEPTS);
    }

    /// Closes this hypervisor's window in the block of the guest's guest in
    /// `slot`, if it is armed: because the window opened, or because the guest
    /// is no longer owed what it was armed for.
    ///
    /// The exit is left intercepted exactly where the guest intercepts it, and
    /// the guest's request goes back into the block — unless the guest's
    /// guest's global interrupt flag still holds it out, in which case the
    /// block requests nothing.
    pub fn close_window(&mut self, vcpu: &mut Vcpu, slot: AuxiliarySlot) {
        let held = self.slots.slot_mut(slot);
        if !held.window() {
            return;
        }
        held.set_window(false);
        let control = vcpu.control_mut();
        control
            .intercept_1
            .set(Intercepts1::VINTR, held.route().reflects(ExitCode::VINTR));
        control.interrupt_control = match held.request() {
            Some(request) if held.gif() => {
                held.set_request(None);
                request.put(control.interrupt_control)
            }
            _ => control.interrupt_control.with_virtual_irq_pending(false),
        };
        vcpu.soil(CleanBits::INTERRUPT | CleanBits::INTERCEPTS);
    }

