//! Delivering the intercepted MSI-X table's messages to the guest.

use log::trace;

use crate::{
    controller::{Deliver, Nanos},
    interrupt::Message,
    layout::InterrupterTarget,
};

/// The interrupts the layer makes, written into the guest's interrupt
/// controllers as the function's messages would be.
#[derive(Clone, Copy, Debug, Default)]
pub struct Messages;

impl Deliver for Messages {
    fn message(&self, interrupter: InterrupterTarget, message: Message, _now: Nanos) {
        if let Err(error) = vlapic::deliver_message(message.address, message.data) {
            // A message the guest's controllers cannot place is one the
            // function's own write would not have delivered either.
            trace!(
                "xhci: interrupter {} wrote a message nobody took: {error}",
                interrupter.get()
            );
        }
    }
}
