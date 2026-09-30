//! Completion addresses prepared before intercepted instruction effects.

use descriptors::Vector;
use emulate::EmulateError;
use inject::Pending;
use log::error;
use svm::Event;
use vcpu::{Flow, Vcpu};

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
    pub(crate) fn apply(self, vcpu: &mut Vcpu, interrupts: &mut Pending) {
        if self.retirement.complete(vcpu, self.next_rip) {
            debug_trap(vcpu, interrupts);
        }
    }
}

/// Delivers a known architectural fault; emulator failures stop with a
/// diagnostic.
pub(crate) fn failed(vcpu: &mut Vcpu, error: EmulateError, interrupts: &mut Pending) -> Flow {
    if let Some(fault) = error.guest_fault() {
        return crate::nested::raise(vcpu, fault, interrupts);
    }
    error!(
        "exits: could not decode instruction at {:#x}: {error}",
        vcpu.save().rip
    );
    Flow::Leave
}

/// Queues the post-commit debug event after the emulator published DR6.
pub(crate) fn debug_trap(vcpu: &mut Vcpu, interrupts: &mut Pending) -> Flow {
    interrupts.raise_exception(vcpu, Event::exception(DEBUG));
    Flow::Resume
}

/// The architectural debug exception vector.
const DEBUG: Vector = Vector::new(1);
