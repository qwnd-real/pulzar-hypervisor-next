//! Where the exceptions raised while answering an exit go.
//!
//! An exit is answered the same way whichever guest took it — a register read
//! out of the same model, an instruction stepped over by the same decoder —
//! but an exception that answer raises belongs to the guest that took it, and
//! the two levels keep their events apart. So the answers take where their
//! exceptions go as a parameter, rather than the guest's own events.

use inject::Pending;
use svm::{CleanBits, Event};
use vcpu::Vcpu;

/// Where an exception raised while answering an exit is delivered.
pub(crate) trait Deliver {
    /// Delivers the exception `event` to the guest that took the exit, at the
    /// instruction that exited — with `address` the fault address, where the
    /// exception is a page fault.
    fn exception(&mut self, vcpu: &mut Vcpu, event: Event, address: Option<u64>);
}

/// The guest's own events, for an exit the guest took.
impl Deliver for Pending {
    fn exception(&mut self, vcpu: &mut Vcpu, event: Event, address: Option<u64>) {
        if let Some(address) = address {
            // What the handler reads to find out which address it has to
            // describe. The architecture publishes it in `CR2`, and nothing
            // else carries it.
            vcpu.save_mut().cr2 = address;
            vcpu.soil(CleanBits::FAULT_ADDRESS);
        }
        self.raise_exception(vcpu, event);
    }
}
