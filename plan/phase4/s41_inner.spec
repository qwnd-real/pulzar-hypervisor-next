<<<OLD
use descriptors::Vector;
use inject::Pending;
use log::{error, trace};
use memory::NestedTables;
use nested::{
    Nested, NestedError,
    census::Outcome,
    handle::{Answer, Owed},
    npf::Faulted,
    reflect::ExitInfo,
    route::Routed,
};
use partition::Partition;
use svm::{Event, ExitCode};
===
use descriptors::Vector;
use inject::Pending;
use log::{error, trace};
use memory::NestedTables;
use nested::{
    Nested, NestedError,
    census::Outcome,
    handle::{self, Answer, Owed},
    npf::Faulted,
    reflect::ExitInfo,
    route::Routed,
};
use partition::{Addressing, Partition};
use svm::{Event, ExitCode, exit::MovCr};
>>>
<<<OLD
        Answer::Instruction => extension::exit(vcpu, partition, nested, code, true, &mut raised),
===
        Answer::Instruction => extension::exit(vcpu, partition, nested, code, true, &mut raised),
        Answer::TaskPriority { write } => completed(
            vcpu,
            partition,
            running,
            &mut raised,
            |vcpu, raised, completed| {
                task_priority(vcpu, partition, running, write, raised, completed)
            },
        ),
        Answer::Window => {
            nested.close_window(vcpu, slot);
            Flow::Resume
        }
>>>
<<<OLD
/// Answers the instruction the guest's guest is at with `answer`, once where
===
/// Answers a move of the guest's guest to or from `CR8` — to it where `write`
/// says so — that the guest left to be its own task priority, completed as
/// `completed` says, and decoded through the guest's tables `running` where
/// the exit does not name the register it goes through.
fn task_priority(
    vcpu: &mut Vcpu,
    partition: &Partition,
    running: Option<NestedTables>,
    write: bool,
    raised: &mut Raised,
    completed: Completion,
) -> Flow {
    let reported = MovCr::from_bits(vcpu.control().exit_info_1);
    let register = if reported.is_mov() {
        reported.register()
    } else {
        let addressing = Addressing::from_vcpu(vcpu);
        let decoded = partition.with_running_memory(running, addressing, |guest| {
            emulate::control_register_operand(vcpu, guest)
        });
        match decoded {
            Ok(Some(register)) => register,
            // Not such a move any more: another processor rewrote the bytes
            // since this one exited, and the guest's guest executes whatever
            // is there now.
            Ok(None) => return Flow::Resume,
            Err(error) => return instruction::failed(vcpu, error, raised),
        }
    };
    match handle::task_priority(vcpu, write, register) {
        Ok(None) => completed.apply(vcpu, raised),
        Ok(Some(fault)) => raised.exception(vcpu, fault, None),
        Err(error) => {
            error!("exits: the guest's guest's move of CR8 could not be answered: {error}");
            return Flow::Leave;
        }
    }
    Flow::Resume
}

/// Answers the instruction the guest's guest is at with `answer`, once where
>>>
