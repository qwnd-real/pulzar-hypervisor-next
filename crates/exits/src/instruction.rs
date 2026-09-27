//! Completion addresses prepared before intercepted instruction effects.

use vcpu::Vcpu;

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
