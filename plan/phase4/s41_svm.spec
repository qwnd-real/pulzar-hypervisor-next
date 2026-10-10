<<<OLD
use crate::{Nested, NestedError};
===
use crate::{Nested, NestedError, events::Request};
>>>
<<<OLD
    /// Sets or clears the global interrupt flag of the guest's guest in
    /// `slot`.
    ///
    /// The processor delivers the interrupt the guest requests for its guest
    /// whatever that flag says, so while it is clear the request is held back
    /// out of the block, and put back when it is set.
    fn set_inner_gif(&mut self, vcpu: &mut Vcpu, slot: AuxiliarySlot, gif: bool) {
        let held = self.slots.slot_mut(slot);
        if held.gif() == gif {
            return;
        }
        held.set_gif(gif);
        let interrupts = vcpu.control().interrupt_control;
        let release = gif && held.parked();
        let park = !gif && interrupts.virtual_irq_pending();
        if !release && !park {
            return;
        }
        held.set_parked(park);
        vcpu.control_mut().interrupt_control = interrupts.with_virtual_irq_pending(release);
        vcpu.soil(CleanBits::INTERRUPT);
    }
===
    /// Sets or clears the global interrupt flag of the guest's guest in
    /// `slot`.
    ///
    /// The processor delivers the interrupt the guest requests for its guest
    /// whatever that flag says, so while it is clear the request is held back
    /// out of the block, and put back when it is set. Where this hypervisor's
    /// window has the block's virtual interrupt the request is held already,
    /// and goes back when the window closes.
    fn set_inner_gif(&mut self, vcpu: &mut Vcpu, slot: AuxiliarySlot, gif: bool) {
        let held = self.slots.slot_mut(slot);
        if held.gif() == gif {
            return;
        }
        held.set_gif(gif);
        if held.window() {
            return;
        }
        let interrupts = vcpu.control().interrupt_control;
        let written = if gif {
            let Some(request) = held.request() else {
                return;
            };
            held.set_request(None);
            request.put(interrupts)
        } else {
            held.set_request(Some(Request::of(interrupts)));
            interrupts.with_virtual_irq_pending(false)
        };
        if written != interrupts {
            vcpu.control_mut().interrupt_control = written;
            vcpu.soil(CleanBits::INTERRUPT);
        }
    }
>>>
