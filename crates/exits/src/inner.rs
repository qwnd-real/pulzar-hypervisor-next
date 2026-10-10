//! Exits of the guest's own guest.
//!
//! While the guest runs a guest of its own, every exit the processor takes is
//! that guest's guest's, and none of it is answered the way an exit of the
//! guest is: nothing of the guest's own bookkeeping — its pending events, its
//! controller's task priority, its firmware's stages, the census of its exits
//! — has anything to do with it. So such an exit takes this path from the
//! start, decided before anything else is done for it: the route the guest's
//! guest's block was built with says whether the exit is the guest's to be
//! told of, this hypervisor's to answer, or one that needs a closer look.
//!
//! # Answered here, raised there
//!
//! What this hypervisor answers it answers with the same code that answers the
//! guest — a register out of the same model, an instruction stepped over by
//! the same decoder — but an exception that raises is the guest's guest's,
//! which the guest may be intercepting. So it is held until the answer is
//! done and then raised in the guest's guest, which may end the guest's run
//! instead.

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
use vcpu::{AuxiliarySlot, Flow, Vcpu};

use crate::{
    census::Census,
    cpuid,
    deliver::Deliver,
    extension, hypercall,
    instruction::{self, Completion},
    msr::Virtualization,
    mtrr::Mtrrs,
    npf, park,
};

/// What of the guest's own an exit of its guest may need answering.
pub(crate) struct Guest<'a> {
    /// The guest, across every processor it runs on.
    pub(crate) partition: &'static Partition,
    /// The guest's own pending events.
    pub(crate) pending: &'a mut Pending,
    /// The guest's registers of the extension, where it may not use it.
    pub(crate) virtualization: &'a mut Virtualization,
    /// The guest's memory-type ranges.
    pub(crate) mtrrs: &'a mut Mtrrs,
    /// The counts of the guest's own exits on this processor, which a dump
    /// asked for by the guest's guest reports.
    pub(crate) census: &'a Census,
}

/// Answers one exit of the guest's guest running in `slot`.
pub(crate) fn exit(
    nested: &mut Nested,
    slot: AuxiliarySlot,
    vcpu: &mut Vcpu,
    mut guest: Guest<'_>,
) -> Flow {
    // First, as for any exit: a change to the guest's memory waits for every
    // processor inside the guest at any level, and this one has left.
    guest.partition.after_exit();
    nested.exiting(vcpu, slot);
    nested.forget_written(vcpu, slot);
    let code = vcpu.control().exit_code;
    let routed = nested.route(slot, code);
    match answer(nested, slot, vcpu, &mut guest, code, routed) {
        Ok(flow) => flow,
        Err(error) => {
            error!("exits: the guest's guest's {code:?} could not be answered: {error}");
            Flow::Leave
        }
    }
}

/// Answers the exit reporting `code`, routed `routed`.
fn answer(
    nested: &mut Nested,
    slot: AuxiliarySlot,
    vcpu: &mut Vcpu,
    guest: &mut Guest<'_>,
    code: ExitCode,
    routed: Routed,
) -> Result<Flow, NestedError> {
    let partition = guest.partition;
    let owed = nested.answer(vcpu, partition, slot, routed)?;
    let outcome = match owed {
        Owed::Guest => Outcome::Reflected,
        Owed::Here(_) => Outcome::Answered,
        Owed::Nobody => Outcome::Unanswered,
    };
    if nested.census().exit(code, outcome)
        && let Some(composing) = partition.composing()
    {
        composing.describe("nested");
    }
    let answer = match owed {
        Owed::Guest => {
            // The guest is entered next, as after any exit of its own, and
            // takes whatever it is owed on the way in.
            nested.reflect(vcpu, partition, slot, ExitInfo::reported(vcpu.control()))?;
            return Ok(Flow::Resume);
        }
        Owed::Nobody => {
            error!("exits: nothing answers the guest's guest's {code:?}, routed {routed:?}");
            return Ok(Flow::Leave);
        }
        Owed::Here(answer) => answer,
    };
    nested.stay(vcpu);
    nested.harvest(vcpu, partition, slot)?;
    let mut raised = Raised(None);
    let flow = perform(nested, slot, vcpu, guest, code, answer, &mut raised)?;
    if let Some((event, address)) = raised.0 {
        nested.raise_inner(vcpu, partition, guest.pending, slot, event, address)?;
    }
    if flow == Flow::Resume && answer == Answer::Halt && nested.inner() == Some(slot) {
        let pending = &*guest.pending;
        let vcpu = &*vcpu;
        park(|| nested.inner_wakeable(vcpu, pending, slot));
    }
    Ok(flow)
}

/// Performs `answer`, this hypervisor's answer to the exit reporting `code`
/// of the guest's guest in `slot`, holding an exception it raises in that
/// guest in `raised`.
fn perform(
    nested: &mut Nested,
    slot: AuxiliarySlot,
    vcpu: &mut Vcpu,
    guest: &mut Guest<'_>,
    code: ExitCode,
    answer: Answer,
    raised: &mut Raised,
) -> Result<Flow, NestedError> {
    let partition = guest.partition;
    // What the guest's guest's addresses are translated by before the guest's
    // memory, where the guest gives it nested paging.
    let running = nested.tables(slot);
    Ok(match answer {
        Answer::Nothing => Flow::Resume,
        // The halt is stepped over first, because the wait below is what it
        // asked for.
        Answer::Halt => completed(
            vcpu,
            partition,
            running,
            raised,
            |vcpu, raised, completed| {
                completed.apply(vcpu, raised);
                Flow::Resume
            },
        ),
        Answer::Shutdown => {
            trace!("exits: the guest's guest shut down, and with it the guest's processor");
            guest.pending.shut_down();
            Flow::Resume
        }
        Answer::Cpuid => completed(
            vcpu,
            partition,
            running,
            raised,
            |vcpu, raised, completed| cpuid::exit(vcpu, Some(nested.view()), raised, completed),
        ),
        Answer::Recalled(recalled) => completed(
            vcpu,
            partition,
            running,
            raised,
            |vcpu, raised, completed| cpuid::answer(vcpu, recalled, raised, completed),
        ),
        Answer::Msr => completed(
            vcpu,
            partition,
            running,
            raised,
            |vcpu, raised, completed| {
                guest
                    .virtualization
                    .exit(vcpu, guest.mtrrs, Some(nested), raised, completed)
            },
        ),
        Answer::Hypercall => completed(
            vcpu,
            partition,
            running,
            raised,
            |vcpu, raised, completed| {
                // Only this hypervisor's own: the firmware's notifications come
                // from the guest, and nothing else of the guest's guest's is
                // answered here, so it is the invalid opcode the instruction is
                // where nothing intercepts it.
                let sources = hypercall::Sources {
                    nested: Some(nested),
                    census: guest.census,
                };
                hypercall::exit(vcpu, partition, running, sources, raised, completed)
                    .unwrap_or_else(|| {
                        raised.exception(vcpu, Event::exception(Vector::INVALID_OPCODE), None);
                        Flow::Resume
                    })
            },
        ),
        Answer::Instruction => extension::exit(vcpu, partition, nested, code, true, raised),
        Answer::TaskPriority { write } => completed(
            vcpu,
            partition,
            running,
            raised,
            |vcpu, raised, completed| {
                task_priority(vcpu, partition, running, write, raised, completed)
            },
        ),
        Answer::Window => {
            nested.close_window(vcpu, slot);
            Flow::Resume
        }
        Answer::PageFault if running.is_some() => {
            composed_fault(nested, slot, vcpu, partition, running, raised)?
        }
        Answer::PageFault => npf::exit(vcpu, partition, None, raised),
    })
}

/// Answers a nested page fault of the guest's guest in `slot`, which runs on
/// tables composed from the guest's `running` and this hypervisor's.
///
/// One the guest's tables owe the guest has been handed to it by the time
/// this returns, and the guest is what runs next.
fn composed_fault(
    nested: &mut Nested,
    slot: AuxiliarySlot,
    vcpu: &mut Vcpu,
    partition: &Partition,
    running: Option<NestedTables>,
    raised: &mut Raised,
) -> Result<Flow, NestedError> {
    let faulted = nested.page_fault(vcpu, partition, slot)?;
    nested.census().fault(&faulted);
    Ok(match faulted {
        Faulted::Resolved | Faulted::Reflected => Flow::Resume,
        Faulted::Served(outcome) => npf::served(vcpu, partition, outcome, running, raised),
    })
}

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
/// it completes is known — decoded, where it has to be, through the guest's
/// tables `running` where the guest gives its guest nested paging.
fn completed(
    vcpu: &mut Vcpu,
    partition: &Partition,
    running: Option<NestedTables>,
    raised: &mut Raised,
    answer: impl FnOnce(&mut Vcpu, &mut Raised, Completion) -> Flow,
) -> Flow {
    match instruction::completion(vcpu, partition, running) {
        Ok(completion) => answer(vcpu, raised, completion),
        Err(error) => instruction::failed(vcpu, error, raised),
    }
}

/// The exception an answer raised in the guest's guest, held until the answer
/// is done.
///
/// An answer raises one at most: a fault instead of completing, or a trap
/// after it.
struct Raised(Option<(Event, Option<u64>)>);

impl Deliver for Raised {
    fn exception(&mut self, _: &mut Vcpu, event: Event, address: Option<u64>) {
        self.0.get_or_insert((event, address));
    }
}
