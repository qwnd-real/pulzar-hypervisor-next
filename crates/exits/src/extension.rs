//! The virtualization extension's own instructions, from a guest that may run
//! guests of its own.
//!
//! What each instruction does is [`nested`]'s to decide. What is decided here
//! is what the exit says about it: which instruction the guest executed, the
//! operand it named, where the guest resumes — and, once [`nested`] has
//! answered, whether the guest resumes there or takes an exception instead.

use emulate::{EmulateError, Extension, Operation};
use inject::Pending;
use log::error;
use nested::{
    Nested,
    svm_insn::{Instruction, Performed},
};
use partition::{Addressing, Partition};
use svm::ExitCode;
use vcpu::{Flow, Vcpu};

use crate::{
    cpuid::low,
    instruction::{self, Completion},
};

/// Answers an instruction of the extension that names an address in the
/// accumulator: a control block, or for `INVLPGA` a page — for `VMRUN` with
/// the guest past the firmware's hand-over of the machine where `handed` says
/// so.
///
/// The instruction is decoded rather than taken from the exit code, because
/// how much of the accumulator its operand is depends on its address size, and
/// nothing in the exit says which that was.
pub(crate) fn operand(
    vcpu: &mut Vcpu,
    partition: &Partition,
    nested: &mut Nested,
    code: ExitCode,
    handed: bool,
    interrupts: &mut Pending,
) -> Flow {
    let decoded = match decode(vcpu, partition) {
        Ok(decoded) => decoded,
        Err(error) => return instruction::failed(vcpu, error, interrupts),
    };
    let Some(decoded) = decoded else {
        // Not an instruction of the extension any more: another processor
        // rewrote the bytes since this one exited. The guest executes whatever
        // is there now, as it would have had it got there first.
        return Flow::Resume;
    };
    let address = decoded.address_size.truncate(vcpu.primary_save().rax);
    let instruction = match (code, decoded.operation) {
        (ExitCode::VMRUN, Operation::Vmrun) => Instruction::Vmrun { address, handed },
        (ExitCode::VMLOAD, Operation::Vmload) => Instruction::Vmload(address),
        (ExitCode::VMSAVE, Operation::Vmsave) => Instruction::Vmsave(address),
        (ExitCode::INVLPGA, Operation::Invlpga) => Instruction::Invlpga {
            address,
            asid: low(vcpu.registers().rcx),
        },
        // The same rewrite, to another instruction of the extension: the guest
        // executes that one instead, and it exits for itself.
        _ => return Flow::Resume,
    };
    let completed = Completion::new(vcpu, decoded.next_rip);
    perform(vcpu, partition, nested, instruction, completed, interrupts)
}

/// Answers an instruction of the extension that names no operand at all.
pub(crate) fn bare(
    vcpu: &mut Vcpu,
    partition: &Partition,
    nested: &mut Nested,
    instruction: Instruction,
    interrupts: &mut Pending,
) -> Flow {
    let addressing = Addressing::from_vcpu(vcpu);
    let next_rip = match partition.with_memory(addressing, |guest| emulate::next_rip(vcpu, guest)) {
        Ok(next_rip) => next_rip,
        Err(error) => return crate::instruction::failed(vcpu, error, interrupts),
    };
    let completed = Completion::new(vcpu, next_rip);
    perform(vcpu, partition, nested, instruction, completed, interrupts)
}

/// Has [`nested`] perform `instruction`, and leaves the guest wherever that
/// says.
fn perform(
    vcpu: &mut Vcpu,
    partition: &Partition,
    nested: &mut Nested,
    instruction: Instruction,
    completed: Completion,
    interrupts: &mut Pending,
) -> Flow {
    match nested.execute(vcpu, partition, instruction) {
        Ok(performed) => performed_as(vcpu, performed, completed, interrupts),
        Err(error) => {
            error!("exits: the guest's {instruction:?} could not be performed: {error}");
            Flow::Leave
        }
    }
}

/// Completes a `VMLOAD` or `VMSAVE` the processor ran for the guest without an
/// exit, whose operand turned out not to be ordinary memory, or answers `None`
/// if the guest was not executing one.
///
/// Asked before the access is handed to whatever answers for the region it
/// reached, because neither instruction is an access anything answering for a
/// device could perform: the processor stopped part-way through one of its own
/// instructions, and only the extension's rules say how that ends.
pub(crate) fn unreached(
    vcpu: &mut Vcpu,
    partition: &Partition,
    nested: &Nested,
    interrupts: &mut Pending,
) -> Option<Flow> {
    if !nested.runs_vmload(vcpu) {
        return None;
    }
    let decoded = decode(vcpu, partition).ok()??;
    let load = match decoded.operation {
        Operation::Vmload => true,
        Operation::Vmsave => false,
        Operation::Vmrun | Operation::Invlpga => return None,
    };
    let completed = Completion::new(vcpu, decoded.next_rip);
    let performed = nested.unreached(vcpu, load);
    Some(performed_as(vcpu, performed, completed, interrupts))
}

/// The instruction at the guest's instruction pointer, if it is one of the
/// extension's that names a control block.
fn decode(vcpu: &Vcpu, partition: &Partition) -> Result<Option<Extension>, EmulateError> {
    let addressing = Addressing::from_vcpu(vcpu);
    partition.with_memory(addressing, |guest| emulate::extension(vcpu, guest))
}

/// What the guest is left doing once [`nested`] has answered: resumed after
/// the instruction, or taking the exception it raised there.
fn performed_as(
    vcpu: &mut Vcpu,
    performed: Performed,
    completed: Completion,
    interrupts: &mut Pending,
) -> Flow {
    match performed {
        Performed::Completed => completed.apply(vcpu, interrupts),
        Performed::Raised(exception) => interrupts.raise_exception(vcpu, exception),
    }
    Flow::Resume
}
