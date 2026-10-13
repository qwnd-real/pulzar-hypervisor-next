//! Root hub ports: attach, reset and detach (xHCI §4.3, §4.19, §5.4.8).
//!
//! A port is in one of a few states, which PORTSC reports through PED, PR, PLS
//! and CCS. Link power management is not modelled: a write to PLS is ignored,
//! and a port never suspends, and neither is port power, which is hard wired
//! (PPC = 0).

use alloc::boxed::Box;

use usb::Speed;

use super::{Nanos, config::PortProtocol, device::Device, image::PortscImage};

/// PLS: the link is in U0 (xHCI Table 5-27).
const U0: u8 = 0;

/// PLS: the link is `Disabled`.
const DISABLED: u8 = 4;

/// PLS: the link is in `RxDetect`.
const RX_DETECT: u8 = 5;

/// PLS: the link is in `Polling`.
const POLLING: u8 = 7;

/// Why a device could not be attached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttachError {
    /// A device is attached already.
    Occupied,
    /// The device's speed is not one the port's protocol carries.
    Speed,
}

/// A reset in progress.
#[derive(Clone, Copy, Debug)]
struct Reset {
    /// When it ends.
    ends: Nanos,
    /// Whether it is a warm reset.
    warm: bool,
}

/// One root hub port.
pub(super) struct Port {
    /// The protocol the port speaks.
    protocol: PortProtocol,
    /// The device attached, if any.
    device: Option<Box<dyn Device>>,
    /// PORTSC as the controller holds it.
    status: PortscImage,
    /// The reset in progress, if there is one.
    resetting: Option<Reset>,
    /// The Port Status Change Event Generation signal (xHCI §4.19.2).
    generating: bool,
    /// Whether the signal has risen since the event it caused was taken.
    event_due: bool,
    /// Whether a change bit has risen since PCD was last taken.
    changed: bool,
}

impl Port {
    /// A powered port with nothing attached.
    pub(super) fn new(protocol: PortProtocol) -> Self {
        Self {
            protocol,
            device: None,
            status: PortscImage::new()
                .with_power(true)
                .with_link_state(RX_DETECT),
            resetting: None,
            generating: false,
            event_due: false,
            changed: false,
        }
    }

    /// PORTSC as software reads it: the write strobes read as zero.
    pub(super) fn read(&self) -> u32 {
        self.status
            .with_link_write_strobe(false)
            .with_warm_reset(false)
            .into_bits()
    }

    /// Applies a write of PORTSC (xHCI Table 5-27): `1` clears a change bit
    /// and disables an enabled port, and sets PR, which starts a reset of an
    /// attached device that takes `duration` from `now`. Everything else
    /// software can write is not modelled or has no effect.
    pub(super) fn write(&mut self, value: u32, now: Nanos, duration: Nanos) {
        let value = PortscImage::from_bits(value);
        self.mutate(|port| {
            let status = &mut port.status;
            if value.connect_change() {
                status.set_connect_change(false);
            }
            if value.enable_change() {
                status.set_enable_change(false);
            }
            if value.warm_reset_change() {
                status.set_warm_reset_change(false);
            }
            if value.over_current_change() {
                status.set_over_current_change(false);
            }
            if value.reset_change() {
                status.set_reset_change(false);
            }
            if value.link_change() {
                status.set_link_change(false);
            }
            if value.config_error_change() {
                status.set_config_error_change(false);
            }
            status.set_wake_on_connect(value.wake_on_connect());
            status.set_wake_on_disconnect(value.wake_on_disconnect());
            status.set_wake_on_over_current(value.wake_on_over_current());
            let resetting = status.reset();
            if value.enabled() && !value.reset() && status.enabled() && !resetting {
                // Software disabled the port; a reset enables it again.
                status.set_enabled(false);
                status.set_link_state(match port.protocol {
                    PortProtocol::Usb2 => POLLING,
                    PortProtocol::Usb3 => DISABLED,
                });
            }
            let warm = value.warm_reset() && port.protocol == PortProtocol::Usb3;
            if (value.reset() || warm) && !resetting && port.device.is_some() {
                port.begin_reset(now + duration, warm);
            }
        });
    }

    /// Ends the reset in progress if it is due at `now`.
    pub(super) fn advance(&mut self, now: Nanos) {
        if self.resetting.is_some_and(|reset| reset.ends <= now) {
            self.mutate(Self::finish_reset);
        }
    }

    /// When the reset in progress ends, if there is one.
    pub(super) fn next_deadline(&self) -> Option<Nanos> {
        self.resetting.map(|reset| reset.ends)
    }

    /// Attaches `device`.
    ///
    /// # Errors
    ///
    /// [`AttachError`] if the port is taken or does not carry the device's
    /// speed.
    pub(super) fn attach(&mut self, device: Box<dyn Device>) -> Result<(), AttachError> {
        if self.device.is_some() {
            return Err(AttachError::Occupied);
        }
        let carries = match self.protocol {
            PortProtocol::Usb2 => device.speed() != Speed::Super,
            PortProtocol::Usb3 => device.speed() == Speed::Super,
        };
        if !carries {
            return Err(AttachError::Speed);
        }
        self.device = Some(device);
        self.mutate(Self::detect);
        Ok(())
    }

    /// Detaches the device, if there is one.
    pub(super) fn detach(&mut self) -> Option<Box<dyn Device>> {
        let device = self.device.take()?;
        self.mutate(|port| {
            port.resetting = None;
            port.status = port
                .status
                .with_connected(false)
                .with_enabled(false)
                .with_reset(false)
                .with_link_state(RX_DETECT)
                .with_speed(0)
                .with_connect_change(true);
        });
        Some(device)
    }

    /// The device attached, if there is one.
    pub(super) fn device_mut(&mut self) -> Option<&mut (dyn Device + 'static)> {
        self.device.as_deref_mut()
    }

    /// Takes the port back to what a host controller reset leaves: powered,
    /// with nothing changed, and the device, if there is one, detected again.
    pub(super) fn reinitialize(&mut self) {
        let attached = self.device.is_some();
        self.generating = false;
        self.event_due = false;
        self.changed = false;
        self.resetting = None;
        self.status = PortscImage::new()
            .with_power(true)
            .with_link_state(RX_DETECT);
        if attached {
            self.mutate(Self::detect);
        }
    }

    /// Recomputes the Port Status Change Event Generation signal for a
    /// controller that is halted or not (xHCI §4.19.2), and notes whether it
    /// has risen.
    pub(super) fn refresh(&mut self, halted: bool) {
        let generating = self.status.changed() && !halted;
        if generating && !self.generating {
            self.event_due = true;
        }
        self.generating = generating;
    }

    /// Whether a change bit has risen since this was last asked, which sets
    /// PCD (xHCI Table 5-21).
    pub(super) fn take_changed(&mut self) -> bool {
        core::mem::take(&mut self.changed)
    }

    /// Whether a Port Status Change Event is due, and no longer is.
    pub(super) fn take_event_due(&mut self) -> bool {
        core::mem::take(&mut self.event_due)
    }

    /// Runs `change`, and notes whether it raised a change bit.
    fn mutate(&mut self, change: impl FnOnce(&mut Self)) {
        let before = self.status;
        change(self);
        let after = self.status;
        let raised = (after.connect_change() && !before.connect_change())
            || (after.enable_change() && !before.enable_change())
            || (after.warm_reset_change() && !before.warm_reset_change())
            || (after.over_current_change() && !before.over_current_change())
            || (after.reset_change() && !before.reset_change())
            || (after.link_change() && !before.link_change())
            || (after.config_error_change() && !before.config_error_change());
        self.changed |= raised;
    }

    /// The controller notices a device (xHCI §4.3): it is connected, and a
    /// USB 3 port trains its link and enables itself, where a USB 2 port waits
    /// to be reset.
    fn detect(&mut self) {
        self.status.set_connected(true);
        self.status.set_connect_change(true);
        match self.protocol {
            PortProtocol::Usb2 => {
                self.status.set_enabled(false);
                self.status.set_link_state(POLLING);
            }
            PortProtocol::Usb3 => self.enable(),
        }
    }

    /// Enables the port at the speed of its device, whose reset has ended.
    fn enable(&mut self) {
        let speed = self
            .device
            .as_ref()
            .map_or(0, |device| speed_id(device.speed()));
        self.status.set_enabled(true);
        self.status.set_link_state(U0);
        self.status.set_speed(speed);
    }

    /// Starts resetting the device (xHCI §4.19.5): PR is set, PED is cleared.
    fn begin_reset(&mut self, ends: Nanos, warm: bool) {
        self.status.set_reset(true);
        self.status.set_enabled(false);
        self.status.set_speed(0);
        self.resetting = Some(Reset { ends, warm });
    }

    /// Ends the reset: the device is in the Default state, the port is
    /// enabled at its speed, and PRC is set (xHCI §4.19.5).
    fn finish_reset(&mut self) {
        let warm = self.resetting.take().is_some_and(|reset| reset.warm);
        if let Some(device) = self.device.as_mut() {
            device.reset();
        }
        self.status.set_reset(false);
        self.enable();
        self.status.set_reset_change(true);
        if warm {
            self.status.set_warm_reset_change(true);
        }
    }
}

/// The Protocol Speed ID a device of `speed` reports in PORTSC, by the default
/// speed IDs of a controller whose Supported Protocol capabilities define no
/// speeds of their own (xHCI Table 7-13).
pub(super) const fn speed_id(speed: Speed) -> u8 {
    match speed {
        Speed::Full => 1,
        Speed::Low => 2,
        Speed::High => 3,
        Speed::Super => 4,
    }
}
