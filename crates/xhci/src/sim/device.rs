//! A USB device behind a simulated controller's port.

use usb::Speed;

/// A device as the bus sees it.
///
/// The bus is driven by the controller: a device answers what it is asked and
/// never acts on its own, and what a script makes it say it queues beforehand.
pub(crate) trait Device: Send {
    /// The speed the device signals at when it is attached.
    fn speed(&self) -> Speed;

    /// Resets the device to the Default state, as a bus reset does (USB 2.0
    /// §9.1.1.1): it drops its address and its configuration.
    fn reset(&mut self);
}
