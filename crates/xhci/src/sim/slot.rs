//! The controller's own record of each Device Slot and its endpoints.
//!
//! What a command checks is the state the controller keeps, not what the
//! Output Device Context in memory says: software may not change the Output
//! Device Context, and the controller may write it late (xHCI §4.8.3).

use alloc::vec::Vec;

use zerocopy::FromZeros;

use super::{
    Nanos,
    td::{Control, Td},
};
use crate::layout::{EndpointContext, EndpointState, SlotState as ContextSlotState, Trb};

/// Device Slots a controller has at most, plus the unused index 0.
pub(super) const DCIS: usize = 31;

/// The state of a Device Slot (xHCI §4.5.3, Table 4-1). Enabled and Disabled
/// are one value in the Slot Context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SlotState {
    /// Not in use.
    Disabled,
    /// Allocated by an Enable Slot Command and not addressed yet.
    Enabled,
    /// The device has the default address.
    Default,
    /// The device has an address of its own.
    Addressed,
    /// The device has a configuration.
    Configured,
}

impl SlotState {
    /// The value of a Slot Context's Slot State field.
    pub(super) fn context(self) -> ContextSlotState {
        match self {
            Self::Disabled | Self::Enabled => ContextSlotState::DisabledEnabled,
            Self::Default => ContextSlotState::Default,
            Self::Addressed => ContextSlotState::Addressed,
            Self::Configured => ContextSlotState::Configured,
        }
    }

    /// Whether the slot is enabled in any state.
    pub(super) fn is_enabled(self) -> bool {
        self != Self::Disabled
    }

    /// Whether a command that needs an addressed device may run: the slot is
    /// Default, Addressed or Configured.
    pub(super) fn has_device(self) -> bool {
        matches!(self, Self::Default | Self::Addressed | Self::Configured)
    }
}

/// The state of an endpoint (xHCI §4.8.3, Figure 4-5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EpState {
    /// Not operational.
    Disabled,
    /// Waiting for a doorbell or processing TDs.
    Running,
    /// A halt condition was detected on the USB.
    Halted,
    /// Stopped by a command, or recovering from a halt.
    Stopped,
    /// A TRB Error.
    Error,
}

impl EpState {
    /// The value of an Endpoint Context's EP State field.
    pub(super) fn context(self) -> EndpointState {
        match self {
            Self::Disabled => EndpointState::Disabled,
            Self::Running => EndpointState::Running,
            Self::Halted => EndpointState::Halted,
            Self::Stopped => EndpointState::Stopped,
            Self::Error => EndpointState::Error,
        }
    }
}

/// When a change of an endpoint's state that no command made reaches its
/// Output Endpoint Context, as the knob that lets it lag says (xHCI §4.8.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lag {
    /// A microframe after the Transfer Event reporting the error is written:
    /// when that is, once it is.
    AfterEvent(Option<Nanos>),
    /// With the next Command Completion Event.
    NextCompletion,
    /// A doorbell's restart: before the endpoint's next Transfer Event, and
    /// with the next Command Completion Event if `completion`.
    Restart {
        /// Whether the next Command Completion Event writes it too.
        completion: bool,
    },
}

/// One endpoint of a slot.
#[derive(Clone, Debug)]
pub(super) struct Endpoint {
    /// Its state.
    pub(super) state: EpState,
    /// The Endpoint Context it was configured with, as the controller reads
    /// the fields that stay: type, packet size, interval, error count.
    pub(super) context: EndpointContext,
    /// The Transfer Ring Dequeue Pointer the controller keeps.
    pub(super) dequeue: u64,
    /// The Consumer Cycle State for the TRB at the Dequeue Pointer.
    pub(super) cycle: bool,
    /// The TD in progress, if one was started.
    pub(super) td: Option<Td>,
    /// The control transfer in progress, between its stages.
    pub(super) control: Control,
    /// TRBs read ahead of the Dequeue Pointer.
    pub(super) cache: Vec<(u64, Trb)>,
    /// Errors left before the endpoint halts: the Error Count (xHCI §4.10.2.7).
    pub(super) errors: u8,
    /// When the endpoint is next given the bus, if it has work.
    pub(super) next: Option<Nanos>,
}

impl Endpoint {
    /// An endpoint that is not enabled.
    pub(super) fn disabled() -> Self {
        Self::new(EpState::Disabled, EndpointContext::new_zeroed(), 0, false)
    }

    /// An endpoint in state `state` configured by `context`, whose ring begins
    /// at `dequeue` with cycle state `cycle`.
    pub(super) fn new(state: EpState, context: EndpointContext, dequeue: u64, cycle: bool) -> Self {
        Self {
            state,
            context,
            dequeue,
            cycle,
            td: None,
            control: Control::default(),
            cache: Vec::new(),
            errors: context.dword1.error_count(),
            next: None,
        }
    }

    /// Forgets the transfer in progress: the TD, the control transfer and
    /// what was read ahead (xHCI §4.6.10).
    pub(super) fn clear_transfer(&mut self) {
        self.td = None;
        self.control = Control::default();
        self.cache.clear();
        self.errors = self.context.dword1.error_count();
    }
}

/// A Device Slot.
#[derive(Clone, Debug)]
pub(super) struct Slot {
    /// Its state.
    pub(super) state: SlotState,
    /// The Output Device Context, once an Address Device Command found it in
    /// the Device Context Base Address Array.
    pub(super) output: Option<u64>,
    /// The root hub port the device is on, numbered from 1.
    pub(super) port: u8,
    /// The route from the root hub port to the device.
    pub(super) route: u32,
    /// The address the device was given.
    pub(super) address: u8,
    /// The Interrupter Target of the Slot Context.
    pub(super) interrupter: u16,
    /// The endpoints, by Device Context Index minus one.
    pub(super) endpoints: Vec<Endpoint>,
}

impl Slot {
    /// A slot that is not in use.
    pub(super) fn new() -> Self {
        Self {
            state: SlotState::Disabled,
            output: None,
            port: 0,
            route: 0,
            address: 0,
            interrupter: 0,
            endpoints: (0..DCIS).map(|_| Endpoint::disabled()).collect(),
        }
    }

    /// Takes the slot back to unused.
    pub(super) fn clear(&mut self) {
        *self = Self::new();
    }

    /// The endpoint of Device Context Index `dci`, 1 to 31.
    pub(super) fn endpoint(&mut self, dci: u8) -> Option<&mut Endpoint> {
        let index = usize::from(dci).checked_sub(1)?;
        self.endpoints.get_mut(index)
    }
}
