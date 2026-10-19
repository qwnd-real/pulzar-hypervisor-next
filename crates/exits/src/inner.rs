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

use ::hypercall::NtosLevel;
use descriptors::Vector;
use inject::Pending;
use log::{error, trace};
use memory::NestedTables;
use nested::{
    Nested, NestedError,
    census::Outcome,
    handle::{Answer, Owed},
    npf::Faulted,
    recall::Question,
    reflect::ExitInfo,
    route::Routed,
};
use partition::Partition;
use pmu::Site;
use svm::{Event, ExitCode};
use vcpu::{AuxiliarySlot, Flow, Vcpu};

use crate::{
    address_space,
    census::Census,
    cpuid,
    deliver::Deliver,
    extension, hypercall,
    instruction::{self, Completion},
    msr::Virtualization,
    mtrr::Mtrrs,
    npf, park, task_priority, tpm,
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
    /// This processor's share of what is known of the address spaces the
    /// guest's guest loads.
    pub(crate) ntos: &'a mut ntos::Cpu,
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
    if guest.ntos.retrying() {
        address_space::retry(
            vcpu,
            guest.partition,
            nested.tables(slot),
            NtosLevel::Inner,
            guest.ntos,
        );
    }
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
    let owed = match nested.answer(vcpu, partition, slot, routed)? {
        // The guest's handler is spared only where its counters can be given
        // what it would have cost them; otherwise it runs after all.
        Owed::Here(Answer::Recalled(_)) if !replayed(nested, vcpu) => Owed::Guest,
        owed => owed,
    };
    // Measured from where the guest is given the exit, where it is one the
    // guest's answer to may be recalled next time.
    let site = (code == ExitCode::CPUID)
        .then(|| nested.question(vcpu))
        .flatten()
        .map(site);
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
            // Seen on its way: the guest is about to be told, and what it does
            // about it is its own business.
            match code {
                address_space::WRITE => {
                    address_space::reflected(vcpu, partition, nested.tables(slot), guest.ntos);
                }
                ExitCode::VMMCALL => {
                    address_space::switched(vcpu, partition, nested.tables(slot), guest.ntos);
                }
                _ => {}
            }
            // The guest is entered next, as after any exit of its own, and
            // takes whatever it is owed on the way in.
            nested.reflect(vcpu, partition, slot, ExitInfo::reported(vcpu.control()))?;
            if let Some(site) = site {
                pmu::open(vcpu, site);
            }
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
        park(vcpu, || nested.inner_wakeable(vcpu, pending, slot));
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
        Answer::Io => crate::io::exit(vcpu, partition, running, raised),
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
        // The TPM's quantum, and then the wait completes as a wake nothing
        // caused, which the architecture allows of every wait and every waiting
        // loop is written for.
        Answer::Wait => completed(
            vcpu,
            partition,
            running,
            raised,
            |vcpu, raised, completed| {
                tpm::wait(vcpu);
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
            |vcpu, raised, completed| cpuid::answer(vcpu, recalled, raised, completed.uncounted()),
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
                task_priority::exit(vcpu, partition, running, write, raised, completed)
            },
        ),
        Answer::AddressSpace => load_address_space(vcpu, partition, running, guest.ntos, raised),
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

/// Performs the guest's guest's write of `CR3`, which the guest did not ask to
/// be told of, and shows the address space to `tracker`.
fn load_address_space(
    vcpu: &mut Vcpu,
    partition: &Partition,
    running: Option<NestedTables>,
    tracker: &mut ntos::Cpu,
    raised: &mut Raised,
) -> Flow {
    completed(
        vcpu,
        partition,
        running,
        raised,
        |vcpu, raised, completed| {
            address_space::exit(
                vcpu,
                partition,
                running,
                NtosLevel::Inner,
                tracker,
                raised,
                completed,
            )
        },
    )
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

/// Whether the guest's counters were given what its handler would have cost
/// for the `CPUID` of its guest `vcpu` runs exited on, which an answer the
/// guest gave before is about to be given for.
fn replayed(nested: &Nested, vcpu: &mut Vcpu) -> bool {
    nested
        .question(vcpu)
        .is_none_or(|question| pmu::replay(vcpu, site(question)))
}

/// Where the guest is spared its handler for a `CPUID` of its guest's.
const fn site(question: Question) -> Site {
    Site::Recalled {
        leaf: question.leaf(),
        subleaf: question.subleaf(),
        state: question.state(),
        privileged: question.privileged(),
    }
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
