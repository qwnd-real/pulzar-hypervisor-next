//! Taking a controller over: checking that it can be, and the state the
//! layer starts from.
//!
//! A controller is taken over while it is halted, before the guest's driver
//! programs it, so that every ring the guest gives it is shadowed from the
//! start. One that cannot be taken over is left to the guest untouched: the
//! layer fails open.

use thiserror::Error;

use crate::{
    backend::{Arena, Registers},
    config::ConfigAccess,
    controller::{
        Controller, Deliver, Nanos, SNAPSHOT_INTERRUPTERS, Snapshot, State,
        events::Registers as InterrupterRegisters,
    },
    layout::InterrupterTarget,
};

/// How long a controller may take to halt once Run/Stop is cleared (xHCI
/// §5.4.1).
const HALT_LIMIT: Nanos = 16_000_000;

/// How long the layer waits between two looks at a halting controller.
const HALT_POLL: Nanos = 1_000_000;

/// Why a controller is left to the guest.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum Refusal {
    /// Required host deadlines cannot be kept.
    #[error("the host cannot keep the controller's deadlines")]
    Deadline,
    /// It is not ready (USBSTS.CNR).
    #[error("the controller is not ready")]
    NotReady,
    /// It reports an internal error (USBSTS.HCE).
    #[error("the controller reports an internal error")]
    Failed,
    /// It runs, and did not halt when told to.
    #[error("the controller did not halt within 16 ms")]
    Running,
}

/// A controller left to the guest, and what was to take it over.
#[derive(Debug)]
pub struct Refused<R, A> {
    /// Why.
    pub reason: Refusal,
    /// Its registers.
    pub registers: R,
    /// The memory set aside for it.
    pub arena: A,
}

/// Takes over the controller `registers` reach, with `arena` for the memory
/// of the layer's own, `config` its configuration space and `deliver` where
/// the guest's interrupts go. `wait` lets the given nanoseconds pass, while a
/// running controller halts. `iommu` says that an IOMMU translates the
/// controller's accesses, which the layer's memory may then not be reachable
/// through: the takeover goes on, and says so.
///
/// # Errors
///
/// [`Refused`], with the registers and the arena, if the controller is not
/// ready, reports an internal error, or runs and does not halt.
pub fn take_over<R: Registers, A: Arena, C: ConfigAccess, D: Deliver>(
    registers: R,
    arena: A,
    config: C,
    deliver: D,
    iommu: bool,
    mut wait: impl FnMut(Nanos),
) -> Result<Controller<R, A, C, D>, Refused<R, A>> {
    let refuse = |reason, registers, arena| {
        log::warn!("xhci: a controller is left alone: {reason}");
        Err(Refused {
            reason,
            registers,
            arena,
        })
    };
    let status = registers.usbsts();
    if status.controller_not_ready() {
        return refuse(Refusal::NotReady, registers, arena);
    }
    if status.host_controller_error() {
        return refuse(Refusal::Failed, registers, arena);
    }
    if !status.hc_halted() {
        registers.set_usbcmd(registers.usbcmd().with_run_stop(false));
        let mut waited = 0;
        while !registers.usbsts().hc_halted() {
            if waited >= HALT_LIMIT {
                return refuse(Refusal::Running, registers, arena);
            }
            wait(HALT_POLL);
            waited += HALT_POLL;
        }
    }
    if iommu {
        log::warn!(
            "xhci: an IOMMU translates the controller's accesses; taking it over all the same"
        );
    }
    let geometry = *registers.geometry();
    let mut snapshot = Snapshot {
        usbcmd: registers.usbcmd(),
        dcbaap: registers.dcbaap().into_bits(),
        config: registers.config(),
        interrupters: [InterrupterRegisters::default(); SNAPSHOT_INTERRUPTERS],
    };
    let count = usize::from(geometry.max_interrupters).min(SNAPSHOT_INTERRUPTERS);
    for (index, slot) in snapshot.interrupters.iter_mut().enumerate().take(count) {
        if let Some(target) = u16::try_from(index).ok().and_then(InterrupterTarget::new) {
            *slot = InterrupterRegisters::read(&registers, target);
        }
    }
    let erst_max = registers.capabilities().structural2.erst_max();
    let baseline = config.snapshot();
    let state = State::new(geometry, erst_max, arena, &snapshot, baseline);
    Ok(Controller::assemble(registers, config, deliver, state))
}
