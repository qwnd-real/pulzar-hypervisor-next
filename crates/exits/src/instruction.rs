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
    retirement: emulate::InstructionRetirement,
    /// Whether completing the instruction counts it as retired in the guest's
    /// performance counters.
    counted: bool,
}

impl Completion {
    /// Retains the instruction pointer supplied by hardware or full decoding.
    pub(crate) fn new(vcpu: &Vcpu, next_rip: u64) -> Self {
        Self {
            next_rip,
            retirement: emulate::InstructionRetirement::prepare(vcpu),
            counted: true,
        }
    }

    /// The same completion, for an instruction whose retirement the guest's
    /// performance counters have already been given — or, for an answer the
    /// guest gave its guest before, never retired at all: the guest's guest's
    /// instruction is completed by the guest's handler on a machine of the
    /// guest's own, and what that handler cost is counted for it instead.
    pub(crate) const fn uncounted(self) -> Self {
        Self {
            counted: false,
            ..self
        }
    }

    /// Advances an instruction only after its emulated operation succeeded,
    /// and counts it as having retired where it ran.
    pub(crate) fn apply(self, vcpu: &mut Vcpu, deliver: &mut impl Deliver) {
        if self.counted {
            pmu::retired(vcpu);
        }
        if self.retirement.complete(vcpu, self.next_rip) {
            debug_trap(vcpu, deliver);
        }
    }
}

/// Completes an idle-port read with full port-breakpoint capture.
pub(crate) fn port(
    vcpu: &mut Vcpu,
    deliver: &mut impl Deliver,
    next_rip: u64,
    port: u16,
    bytes: u8,
) {
    let retirement = emulate::Retirement::prepare(vcpu);
    pmu::retired(vcpu);
    if retirement.complete_port(vcpu, next_rip, port, bytes) {
        debug_trap(vcpu, deliver);
    }
}

/// Counts an instruction the emulator performed for the guest that exited as
/// retired there, where `outcome` says it completed: a repeated one with
/// repetitions left retires when the last of them is done.
pub(crate) fn performed(vcpu: &mut Vcpu, outcome: &emulate::Outcome) {
    if matches!(
        outcome,
        emulate::Outcome::Stepped | emulate::Outcome::DebugTrap { completed: true }
    ) {
        pmu::retired(vcpu);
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
    if let Some(next_rip) = emulate::supplied(vcpu) {
        return Ok(Completion::new(vcpu, next_rip));
    }
    decoded(vcpu, partition, nested)
}

/// Keeps faultable memory capture and decoding off hardware-nRIP completions.
#[inline(never)]
fn decoded(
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
    deliver.exception(vcpu, Event::exception(Vector::DEBUG), None);
    Flow::Resume
}
