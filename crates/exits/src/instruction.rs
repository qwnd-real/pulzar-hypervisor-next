//! Completion addresses prepared before intercepted instruction effects.

use descriptors::Vector;
use emulate::EmulateError;
use log::error;
use memory::NestedTables;
use partition::{Addressing, Partition};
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

/// The completion of the instruction the guest that exited is at, out of the
/// exit or a full decode of the instruction through `partition` — through the
/// guest's tables `nested`, where the guest that exited is a guest's guest
/// running with nested paging of the guest's.
pub(crate) fn completion(
    vcpu: &Vcpu,
    partition: &Partition,
    nested: Option<NestedTables>,
) -> Result<Completion, EmulateError> {
    let addressing = Addressing::from_vcpu(vcpu);
    partition.with_running_memory(nested, addressing, |guest| {
        emulate::next_rip(vcpu, guest).map(|next_rip| Completion::new(vcpu, next_rip))
    })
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
