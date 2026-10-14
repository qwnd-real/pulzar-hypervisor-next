//! What a simulated controller is like: its size, its capabilities and how
//! long its slow operations take.

use super::Nanos;
use crate::layout::ContextStride;

/// The protocol a root hub port speaks (xHCI §7.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PortProtocol {
    /// USB 2: a device is attached disabled and enabled by a port reset
    /// (xHCI §4.3).
    Usb2,
    /// USB 3: a device is enabled as it is attached (xHCI §4.3).
    Usb3,
}

/// Which TRB a Short Packet is attributed to when the data ended exactly where
/// a TRB of the TD ends and more TRBs follow (xHCI §4.10.1.1 leaves it open).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShortFill {
    /// The TRB the data filled.
    Filled,
    /// The TRB after it, which got no data.
    Following,
}

/// What a Stop Endpoint Command reports for a TD that was fetched and has
/// moved no data (xHCI §4.6.9, Table 4-2 leave the choice open).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StopStyle {
    /// Stopped, with the TRB's whole length as the residual.
    Residual,
    /// Stopped - Length Invalid.
    LengthInvalid,
}

/// When an endpoint's EP State reaches its Output Endpoint Context (xHCI
/// §4.8.3 lets the controller lag).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StateWrite {
    /// As the state changes.
    Immediate,
    /// After the event that explains the change.
    AfterEvent,
    /// With the next Command Completion Event.
    NextCompletion,
}

/// Whether the Output Endpoint Context's TR Dequeue Pointer follows the
/// controller's while the endpoint runs (xHCI §4.8.3: undefined while Running).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DequeueWrite {
    /// Only when the endpoint stops, as the specification promises.
    Stopped,
    /// After every TD as well.
    EveryTd,
}

/// Which rings stop when an Event Ring is full (xHCI §4.9.4, Figure 4-12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RingFull {
    /// All of them.
    All,
    /// Only the endpoints whose events target that ring.
    Targeting,
}

/// Every choice the specification leaves to the implementation. A test that
/// must hold under any of them runs once for each setting.
///
/// Only the defaults of `state_write`, `dequeue_write` and `ring_full` are
/// modelled so far: [`SimKnobs::check`] refuses the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SimKnobs {
    /// What stopping a fetched TD that moved no data reports.
    pub(crate) stop_untouched: StopStyle,
    /// When EP State reaches the Output Endpoint Context.
    pub(crate) state_write: StateWrite,
    /// Whether the output TR Dequeue Pointer follows while Running.
    pub(crate) dequeue_write: DequeueWrite,
    /// TRBs the controller reads ahead of the one it executes.
    pub(crate) read_ahead: u8,
    /// Where a Short Packet that ends on a TRB boundary is attributed.
    pub(crate) short_fill: ShortFill,
    /// Which rings an Event Ring Full stops.
    pub(crate) ring_full: RingFull,
}

impl Default for SimKnobs {
    fn default() -> Self {
        Self {
            stop_untouched: StopStyle::Residual,
            state_write: StateWrite::Immediate,
            dequeue_write: DequeueWrite::Stopped,
            read_ahead: 0,
            short_fill: ShortFill::Filled,
            ring_full: RingFull::All,
        }
    }
}

impl SimKnobs {
    /// Panics if a knob is set to a behaviour the simulator does not model
    /// yet, so that a test never passes under a setting it did not get.
    pub(crate) fn check(self) {
        let modelled = Self::default();
        assert!(
            self.state_write == modelled.state_write
                && self.dequeue_write == modelled.dequeue_write
                && self.ring_full == modelled.ring_full,
            "a knob is set to a behaviour the simulator does not model yet: {self:?}"
        );
    }
}

/// A simulated controller's parameters. [`SimConfig::default`] is a small
/// controller with 64-bit addressing and 32-byte contexts.
#[derive(Clone, Debug)]
pub(crate) struct SimConfig {
    /// Device slots (`MaxSlots`).
    pub(crate) max_slots: u8,
    /// Interrupters (`MaxIntrs`).
    pub(crate) max_interrupters: u16,
    /// Root hub ports speaking USB 2, numbered first.
    pub(crate) usb2_ports: u8,
    /// Root hub ports speaking USB 3, numbered after the USB 2 ones.
    pub(crate) usb3_ports: u8,
    /// Whether the controller addresses 64 bits (AC64).
    pub(crate) addressing_64: bool,
    /// How far apart the controller lays its contexts (CSZ).
    pub(crate) context_stride: ContextStride,
    /// Whether the controller parses every Event Data TRB after a short packet
    /// (PAE).
    pub(crate) parse_all_event_data: bool,
    /// What the specification leaves to the implementation.
    pub(crate) knobs: SimKnobs,
    /// The log base 2 of the largest Event Ring Segment Table (ERST Max).
    pub(crate) erst_max_log2: u8,
    /// Scratchpad buffers the controller asks for.
    pub(crate) scratchpad_buffers: u16,
    /// Bytes from the BAR's start to the operational registers (CAPLENGTH).
    pub(crate) capability_length: u8,
    /// Bytes from the BAR's start to the runtime registers.
    pub(crate) runtime_offset: u32,
    /// Bytes from the BAR's start to the doorbell array.
    pub(crate) doorbell_offset: u32,
    /// How long after power the controller is not ready.
    pub(crate) power_on: Nanos,
    /// How long a host controller reset takes.
    pub(crate) reset: Nanos,
    /// How long a light host controller reset takes.
    pub(crate) light_reset: Nanos,
    /// How long after Run/Stop is cleared the controller halts.
    pub(crate) halt: Nanos,
    /// How long saving or restoring the controller's state takes.
    pub(crate) save_restore: Nanos,
    /// How long a root hub port takes to reset a device.
    pub(crate) port_reset: Nanos,
    /// How long a command that touches no device takes to execute.
    pub(crate) command: Nanos,
    /// How long a command that sends a request to a device waits before it
    /// does.
    pub(crate) device_command: Nanos,
    /// Endpoints the controller can have enabled at once (xHCI §4.6.6, the
    /// Resources Available variable, one unit for each).
    pub(crate) resources: u32,
    /// Bandwidth the periodic endpoints may reserve in all (xHCI §4.6.6, the
    /// Bandwidth Available variable): each one costs its maximum packet size
    /// times its bursts.
    pub(crate) bandwidth: u32,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            max_slots: 16,
            max_interrupters: 4,
            usb2_ports: 4,
            usb3_ports: 2,
            addressing_64: true,
            context_stride: ContextStride::Bytes32,
            parse_all_event_data: true,
            knobs: SimKnobs::default(),
            erst_max_log2: 7,
            scratchpad_buffers: 4,
            capability_length: 0x20,
            runtime_offset: 0x600,
            doorbell_offset: 0x800,
            power_on: 200_000,
            reset: 1_000_000,
            light_reset: 500_000,
            halt: 125_000,
            save_restore: 250_000,
            port_reset: 10_000_000,
            command: 20_000,
            device_command: 100_000,
            resources: 64,
            bandwidth: 10_000,
        }
    }
}

impl SimConfig {
    /// Root hub ports in all (`MaxPorts`).
    pub(crate) fn ports(&self) -> u8 {
        self.usb2_ports + self.usb3_ports
    }

    /// The protocol of port `port`, numbered from 1.
    pub(crate) fn protocol(&self, port: u8) -> Option<PortProtocol> {
        match port {
            1.. if port <= self.usb2_ports => Some(PortProtocol::Usb2),
            1.. if port <= self.ports() => Some(PortProtocol::Usb3),
            _ => None,
        }
    }

    /// Where the extended capabilities begin: after the doorbell array, on a
    /// 16-byte boundary.
    pub(crate) fn extended_offset(&self) -> u32 {
        (self.doorbell_offset + (u32::from(self.max_slots) + 1) * 4).next_multiple_of(16)
    }

    /// Bytes of BAR the registers and capabilities occupy.
    pub(crate) fn bar_bytes(&self) -> u64 {
        u64::from(self.extended_offset()) + EXTENDED_BYTES
    }
}

/// Bytes of extended capabilities: two xHCI Supported Protocol capabilities of
/// four Dwords (xHCI §7.2).
pub(crate) const EXTENDED_BYTES: u64 = 2 * 16;

#[cfg(test)]
mod tests {
    use super::{DequeueWrite, RingFull, SimKnobs, StateWrite};

    #[test]
    fn the_default_knobs_are_the_ones_that_are_modelled() {
        SimKnobs::default().check();
    }

    #[test]
    fn a_knob_that_is_not_modelled_yet_is_refused() {
        let others = [
            SimKnobs {
                state_write: StateWrite::AfterEvent,
                ..SimKnobs::default()
            },
            SimKnobs {
                state_write: StateWrite::NextCompletion,
                ..SimKnobs::default()
            },
            SimKnobs {
                dequeue_write: DequeueWrite::EveryTd,
                ..SimKnobs::default()
            },
            SimKnobs {
                ring_full: RingFull::Targeting,
                ..SimKnobs::default()
            },
        ];
        for knobs in others {
            assert!(std::panic::catch_unwind(|| knobs.check()).is_err());
        }
    }
}
