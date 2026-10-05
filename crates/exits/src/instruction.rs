//! Completion addresses prepared before intercepted instruction effects.

use descriptors::Vector;
use emulate::EmulateError;
use log::error;
use svm::Event;
use vcpu::{Flow, Vcpu};

use crate::deliver::Deliver;

/// A validated sequential instruction pointer, including a valid zero.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Completion {
    next_rip: u64,
    retirement: emulate::Retirement,
}

impl Completion {
    /// Retains the instruction pointer supplied by hardware or full decoding.
    pub(crate) fn new(vcpu: &Vcpu, next_rip: u64) -> Self {
        Self {
            next_rip,
            retirement: emulate::Retirement::prepare(vcpu),
        }
    }

    /// Advances an instruction only after its emulated operation succeeded.
    pub(crate) fn apply(self, vcpu: &mut Vcpu, deliver: &mut impl Deliver) {
        if self.retirement.complete(vcpu, self.next_rip) {
            debug_trap(vcpu, deliver);
        }
    }
}

/// Delivers a known architectural fault; emulator failures stop with a
/// diagnostic.
pub(crate) fn failed(vcpu: &mut Vcpu, error: EmulateError, deliver: &mut impl Deliver) -> Flow {
    if let Some(fault) = error.guest_fault() {
        return crate::npf::raise(vcpu, fault, deliver);
    }
    error!(
        "exits: could not decode instruction at {:#x}: {error}",
        vcpu.save().rip
    );
    Flow::Leave
}

/// Queues the post-commit debug event after the emulator published DR6.
pub(crate) fn debug_trap(vcpu: &mut Vcpu, deliver: &mut impl Deliver) -> Flow {
    deliver.exception(vcpu, Event::exception(DEBUG), None);
    Flow::Resume
}

/// The architectural debug exception vector.
const DEBUG: Vector = Vector::new(1);
