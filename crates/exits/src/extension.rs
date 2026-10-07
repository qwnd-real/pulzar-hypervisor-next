//! The virtualization extension's own instructions, from a guest that may run
//! guests of its own.
//!
//! What each instruction does is [`nested`]'s to decide. What is decided here
//! is what the exit says about it: which instruction the guest executed, the
//! operand it named, where the guest resumes — and, once [`nested`] has
//! answered, whether the guest resumes there or takes an exception instead.

use emulate::{EmulateError, Extension, Operation};
use log::error;
use memory::NestedTables;
use nested::{
    Nested,
    svm_insn::{Instruction, Performed},
};
use partition::{Addressing, Partition};
use svm::ExitCode;
use vcpu::{Flow, Vcpu};

use crate::{
    cpuid::low,
    deliver::Deliver,
    instruction::{self, Completion},
};

/// Answers the instruction of the extension the guest exited with `code` on,
/// with the guest past the firmware's hand-over of the machine where `handed`
/// says so.
pub(crate) fn exit(
    vcpu: &mut Vcpu,
    partition: &Partition,
    nested: &mut Nested,
    code: ExitCode,
    handed: bool,
    deliver: &mut impl Deliver,
) -> Flow {
    let bare = match code {
        ExitCode::STGI => Instruction::Stgi,
        ExitCode::CLGI => Instruction::Clgi,
        ExitCode::SKINIT => Instruction::Skinit,
        _ => return operand(vcpu, partition, nested, code, handed, deliver),
    };
    self::bare(vcpu, partition, nested, bare, deliver)
}

/// Answers an instruction of the extension that names an address in the
/// accumulator: a control block, or for `INVLPGA` a page — for `VMRUN` with
/// the guest past the firmware's hand-over of the machine where `handed` says
/// so.
///
/// The instruction is decoded rather than taken from the exit code, because
/// how much of the accumulator its operand is depends on its address size, and
/// nothing in the exit says which that was.
fn operand(
    vcpu: &mut Vcpu,
    partition: &Partition,
    nested: &mut Nested,
    code: ExitCode,
    handed: bool,
    deliver: &mut impl Deliver,
) -> Flow {
    let decoded = match decode(vcpu, partition, nested.running()) {
        Ok(decoded) => decoded,
        Err(error) => return instruction::failed(vcpu, error, deliver),
    };
    let Some(decoded) = decoded else {
        // Not an instruction of the extension any more: another processor
        // rewrote the bytes since this one exited. The guest executes whatever
        // is there now, as it would have had it got there first.
        return Flow::Resume;
    };
    let address = decoded.address_size.truncate(vcpu.primary_save().rax);
    let instruction = match (code, decoded.operation) {
        (ExitCode::VMRUN, Operation::Vmrun) => Instruction::Vmrun {
            address,
            next_rip: decoded.next_rip,
            handed,
        },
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
    perform(vcpu, partition, nested, instruction, completed, deliver)
}

/// Answers an instruction of the extension that names no operand at all.
fn bare(
    vcpu: &mut Vcpu,
    partition: &Partition,
    nested: &mut Nested,
    instruction: Instruction,
    deliver: &mut impl Deliver,
) -> Flow {
    match instruction::completion(vcpu, partition, nested.running()) {
        Ok(completed) => perform(vcpu, partition, nested, instruction, completed, deliver),
        Err(error) => instruction::failed(vcpu, error, deliver),
    }
}

/// Has [`nested`] perform `instruction`, and leaves the guest wherever that
/// says.
fn perform(
    vcpu: &mut Vcpu,
    partition: &Partition,
    nested: &mut Nested,
    instruction: Instruction,
    completed: Completion,
    deliver: &mut impl Deliver,
) -> Flow {
    match nested.execute(vcpu, partition, instruction) {
        Ok(performed) => performed_as(vcpu, performed, completed, deliver),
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
    deliver: &mut impl Deliver,
) -> Option<Flow> {
    if !nested.runs_vmload(vcpu) {
        return None;
    }
    let decoded = decode(vcpu, partition, None).ok()??;
    let load = match decoded.operation {
        Operation::Vmload => true,
        Operation::Vmsave => false,
        Operation::Vmrun | Operation::Invlpga => return None,
    };
    let completed = Completion::new(vcpu, decoded.next_rip);
    let performed = nested.unreached(vcpu, load);
    Some(performed_as(vcpu, performed, completed, deliver))
}

/// The instruction at the instruction pointer of the guest that exited, if it
/// is one of the extension's that names a control block — read through the
/// guest's tables `nested` where that is a guest's guest run with nested
/// paging of the guest's.
fn decode(
    vcpu: &Vcpu,
    partition: &Partition,
    nested: Option<NestedTables>,
) -> Result<Option<Extension>, EmulateError> {
    // Nearly always settled by the exit itself, which saves reading the
    // instruction through the guest's tables a byte at a time.
    if let Some(reported) = emulate::reported(vcpu) {
        return Ok(Some(reported));
    }
    let addressing = Addressing::from_vcpu(vcpu);
    partition.with_running_memory(nested, addressing, |guest| emulate::extension(vcpu, guest))
}

/// What the guest is left doing once [`nested`] has answered: resumed after
/// the instruction, or taking the exception it raised there.
fn performed_as(
    vcpu: &mut Vcpu,
    performed: Performed,
    completed: Completion,
    deliver: &mut impl Deliver,
) -> Flow {
    match performed {
        Performed::Completed => completed.apply(vcpu, deliver),
        // The guest's guest runs next; the guest's instruction pointer moves
        // when its guest exits to it.
        Performed::Entered => {}
        Performed::Raised(exception) => deliver.exception(vcpu, exception, None),
    }
    Flow::Resume
}
