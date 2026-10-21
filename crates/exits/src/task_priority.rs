//! CR8 accesses to the primary guest's interrupt controller.
//!
//! Software delivery intercepts a primary write only while the controller's
//! task priority has a subclass, which a write of CR8 clears and the control
//! block's four-bit copy cannot show: there the write has to reach the model
//! for the full byte to stay exact. Every other primary write runs without an
//! exit and is taken up from the copy at the next one. A nested guest whose
//! hypervisor leaves interrupt masking unvirtualized reaches the same
//! controller through this handler, with its own selected registers and
//! control block.

use descriptors::Vector;
use log::error;
use memory::NestedTables;
use partition::{Addressing, Partition};
use svm::{CleanBits, Event, ExitCode, exit::MovCr};
use vcpu::{Flow, Vcpu};
use vlapic::VlapicError;

use crate::{
    deliver::Deliver,
    instruction::{self, Completion},
};

/// The primary write intercepted while software owns the task-priority byte.
pub(crate) const WRITE: ExitCode = ExitCode::write_control_register(8);

/// Answers a CR8 access, resolving its operand through `running` when needed.
pub(crate) fn exit(
    vcpu: &mut Vcpu,
    partition: &Partition,
    running: Option<NestedTables>,
    write: bool,
    deliver: &mut impl Deliver,
    completed: Completion,
) -> Flow {
    let addressing = Addressing::from_vcpu(vcpu);
    let reported = MovCr::from_bits(vcpu.control().exit_info_1);
    let register = if reported.is_mov() {
        reported.register()
    } else {
        let decoded = partition.with_running_memory(running, addressing, |guest| {
            emulate::task_priority_operand(vcpu, guest, write)
        });
        match decoded {
            Ok(Some(register)) => register,
            // The instruction changed after the exit; retry its current bytes.
            Ok(None) => return Flow::Resume,
            Err(error) => return instruction::failed(vcpu, error, deliver),
        }
    };
    match access(vcpu, write, register, addressing.long_mode()) {
        Ok(None) => completed.apply(vcpu, deliver),
        Ok(Some(fault)) => deliver.exception(vcpu, fault, None),
        Err(error) => {
            error!("exits: the move of CR8 could not be answered: {error}");
            return Flow::Leave;
        }
    }
    Flow::Resume
}

/// Applies an access to the primary controller and the selected guest state.
fn access(
    vcpu: &mut Vcpu,
    write: bool,
    register: u8,
    long_mode: bool,
) -> Result<Option<Event>, VlapicError> {
    if !write {
        let class = vlapic::task_priority()?.class();
        vcpu.set_gpr(register, u64::from(class));
        return Ok(None);
    }
    let Some(class) = written_class(vcpu.gpr(register), long_mode) else {
        return Ok(Some(Event::exception_with_code(
            Vector::GENERAL_PROTECTION,
            0,
        )));
    };
    vlapic::set_task_priority_class(class)?;
    let control = vcpu.control_mut();
    if control.interrupt_control.virtual_tpr() != class {
        control.interrupt_control = control.interrupt_control.with_virtual_tpr(class);
        vcpu.soil(CleanBits::INTERRUPT);
    }
    Ok(None)
}

/// The written class, after narrowing the source to the instruction's width.
fn written_class(value: u64, long_mode: bool) -> Option<u8> {
    // MOV CR uses r32 outside 64-bit code, including 16-bit and compatibility
    // code. High saved GPR bits are not part of that architectural operand.
    let value = if long_mode {
        value
    } else {
        value & u64::from(u32::MAX)
    };
    u8::try_from(value).ok().filter(|&class| class <= CLASS)
}

/// The largest priority class, which is all CR8 holds.
const CLASS: u8 = 0xF;

#[cfg(test)]
mod tests {
    //! Reserved-bit validation follows the executing code's operand width.

    use super::written_class;

    #[test]
    fn a_cr8_write_checks_only_the_architectural_source_bits() {
        for (value, wide, narrow) in [
            (0, Some(0), Some(0)),
            (15, Some(15), Some(15)),
            (16, None, None),
            (0x8000_0000, None, None),
            (0x1_0000_0000, None, Some(0)),
            (0xDEAD_BEEF_0000_0003, None, Some(3)),
            (0xFFFF_FFFF_FFFF_FFFF, None, None),
        ] {
            assert_eq!(written_class(value, true), wide, "64-bit {value:#x}");
            assert_eq!(written_class(value, false), narrow, "32-bit {value:#x}");
        }
    }
}
