//! Completion addresses prepared before intercepted instruction effects.

use emulate::EmulateError;
use inject::Pending;
use log::error;
use vcpu::{Flow, Vcpu};

/// A validated sequential instruction pointer, including a valid zero.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Completion(u64);

impl Completion {
    /// Retains the instruction pointer supplied by hardware or full decoding.
    pub(crate) const fn new(next_rip: u64) -> Self {
        Self(next_rip)
    }

    /// Advances an instruction only after its emulated operation succeeded.
    pub(crate) fn apply(self, vcpu: &mut Vcpu) {
        vcpu.save_mut().rip = self.0;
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
