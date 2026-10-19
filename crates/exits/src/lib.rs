//! What a guest's exits mean.
//!
//! [`vcpu`] runs a guest and hands back every exit without interpreting one,
//! deliberately: what an exit means is policy. This is that policy — the loop
//! that answers each exit and decides whether the guest carries on.
//!
//! # What is answered, and how
//!
//! - `CPUID`, answered with the machine's own answer less what would let the
//!   guest discover the hypervisor underneath it, and with the virtualization
//!   extension as the guest is to see it: the machine's where the guest may not
//!   use it, and the view it is told where it may run guests of its own.
//! - The model-specific registers that decide whether that extension may be
//!   used, answered consistently with that — and the extended feature register
//!   whose enable bit would otherwise contradict it, and the host save address,
//!   which the guest is given a value of its own for rather than the machine's
//!   register.
//! - The memory-type range registers, answered out of a copy of this
//!   processor's own. They decide nothing about a guest's memory under nested
//!   paging and everything about the host's, so a guest write must reach the
//!   copy and never the register.
//! - Every other model-specific register the permission map cannot cover, which
//!   the processor intercepts whatever that map says. Those reach the machine's
//!   own register, and one the machine does not have is a fault the guest
//!   takes.
//! - Writes of CR8 while interrupt delivery is in software, which update the
//!   controller's whole task-priority byte and the control block's class.
//! - The two exits a hardware-driven interrupt controller raises: an
//!   inter-processor delivery the hardware could not finish, completed by the
//!   rule its failure names, and a register access it does not implement,
//!   either bookkept — the hardware finished it before it exited — or performed
//!   at whichever of the controller's two faces the guest reached the register
//!   through.
//! - Nested page faults, which are how a guest's memory comes to be described
//!   at all, and how a write to hypervisor memory is stepped over.
//! - Writes of CR3, from the moment a tool in the guest says where its Windows
//!   kernel keeps its processes: performed here, and shown to [`ntos`] so that
//!   each address space the guest loads is tied to the process that owns it.
//!   Where the kernel is the guest's guest, the guest's own interception of
//!   those writes, and its hypercalls that switch address spaces, are looked at
//!   on their way to it.
//! - The two notifications the [`portal`] makes, which are the only two things
//!   the guest ever deliberately tells the host.
//! - `MWAIT` and `MWAITX`, intercepted only in the image with a TPM of the
//!   hypervisor's own and only while it has work, which spend a short quantum
//!   running the TPM and complete as a wake nothing caused.
//!
//! Anything else stops the guest. A hypervisor that resumed an exit it did not
//! understand would be resuming a guest whose state it did not fix, and the
//! same exit would arrive again forever.
//!
//! # Firmware's guest passes through three stages
//!
//! The first guest is firmware, entered at the portal, and the host owes it
//! something different at each stage of its life. It starts inside the portal
//! with boot services live and the wrapper installed; it is handed the machine
//! when the wrapper reports `ExitBootServices` succeeded, which is where the
//! other processors are started; and the portal is gone from it at the first
//! exit taken outside those pages, which is where they are taken back and the
//! guest stops being able to see any hypervisor memory at all.
//!
//! # Every other processor waits to be started, and can be stopped again
//!
//! Only one processor is entered at the portal. The rest reach the guest
//! through [`Exits::joining`], and reach it held: the guest has never started
//! them, so their emulated controllers hold them exactly as reset holds a
//! processor that has had no start-up message. They halt rather than spin, and
//! the guest starting one is what releases it — at which point the processor
//! begins in real mode at the page the message named, in the state a processor
//! coming out of reset is in.
//!
//! That is not a one-way door. An operating system may reset a processor it has
//! already started, so the loop below is written for a guest that can stop
//! being runnable at any exit: a startup message takes the processor back out
//! of the guest, back to being held, and back in again when it is started
//! afresh.

#![no_std]

mod address_space;
mod avic;
mod census;
mod cpuid;
mod deliver;
mod extension;
mod firmware;
mod guest_memory;
mod hidden_svm;
mod hypercall;
mod inner;
mod instruction;
mod io;
mod mice;
mod msr;
pub mod mtrr;
mod npf;
mod task_priority;
mod tpm;
mod usb;

use core::convert::Infallible;

use ::hypercall::NtosLevel;
use descriptors::Vector;
use inject::{Injected, Pending};
use instruction::Completion;
use log::{error, info, trace};
use nested::{
    Nested,
    events::{self, Entered, Init},
};
use partition::{Addressing, Partition};
use portal::Portal;
use svm::{CleanBits, Event, ExitCode};
use thiserror::Error;
use vcpu::{AuxiliarySlot, BlockId, Flow, RunPhase, Vcpu, VcpuError};
use vlapic::{Resumption, VlapicError};
use x86_64::instructions::interrupts;

pub use crate::firmware::Boot;
use crate::{
    census::Census,
    firmware::{Firmware, Stray},
    msr::Virtualization,
    mtrr::Mtrrs,
};

/// The guest's exits, and everything the host needs to answer one.
///
/// One of these per processor, holding the things that are one processor's:
/// what its guest is owed, how far it has got out of firmware — which for every
/// processor but one is "there was no firmware" — what it has been told about
/// this machine's virtualization extension, the memory-type ranges it was
/// given in place of this core's own, and — where the image lets the guest run
/// guests of its own — this processor's share of those. The guest itself is
/// held for the machine's lifetime rather than borrowed, because what a
/// processor hands the guest's devices over to at the end of firmware has to
/// reach them for as long as the guest runs, from every processor it runs on.
#[derive(Debug)]
pub struct Exits {
    partition: &'static Partition,
    firmware: Option<Firmware>,
    interrupts: Pending,
    virtualization: Virtualization,
    mtrrs: Mtrrs,
    nested: Option<Nested>,
    /// This processor's share of what is known of the guest's address spaces.
    ntos: ntos::Cpu,
    left: Left,
    census: Census,
}

impl Exits {
    /// What will answer for a guest that is entered at `portal`.
    ///
    /// `nested` is this processor's share of the guest's own guests, where the
    /// image lets the guest run any. It is built where the processor is given
    /// its place in the guest, because it takes control blocks of its own.
    #[must_use]
    pub fn new(
        partition: &'static Partition,
        portal: Portal,
        boot: Boot,
        nested: Option<Nested>,
    ) -> Self {
        Self {
            partition,
            firmware: Some(Firmware::new(portal, boot)),
            interrupts: Pending::new(),
            virtualization: Virtualization::new(),
            mtrrs: Mtrrs::seed(),
            nested,
            ntos: ntos::Cpu::new(processor::physical_address_bits()),
            left: Left::Stopped,
            census: Census::new(),
        }
    }

    /// What will answer on a processor joining a guest that already exists.
    ///
    /// No portal, and nothing to do about firmware: the portal is the way
    /// *into* the guest and only one processor goes that way. This one
    /// reaches the same guest by being started by it, which cannot happen
    /// until firmware is long finished.
    ///
    /// The memory-type ranges are read here as they are on the processor that
    /// does go that way, and from this processor's own registers: what makes
    /// the guest's rendezvous over them find every processor agreeing is
    /// each one answering what firmware really left on the core it is
    /// running on.
    ///
    /// `nested` is as for [`Exits::new`].
    #[must_use]
    pub fn joining(partition: &'static Partition, nested: Option<Nested>) -> Self {
        Self {
            partition,
            firmware: None,
            interrupts: Pending::new(),
            virtualization: Virtualization::new(),
            mtrrs: Mtrrs::seed(),
            nested,
            ntos: ntos::Cpu::new(processor::physical_address_bits()),
            left: Left::Stopped,
            census: Census::new(),
        }
    }

    /// Runs the guest until an exit nothing here answers for.
    ///
    /// Returns only by failing: a processor whose guest is runnable stays in
    /// this, and one whose guest is not waits here for it to become runnable
    /// again rather than returning — there is nothing else for a processor of a
    /// running guest to be doing.
    ///
    /// # Errors
    ///
    /// [`ExitError::Vcpu`] if the processor refuses the control block, naming
    /// the rule it breaks, [`ExitError::Stopped`] if an exit was one this crate
    /// could not answer for, or [`ExitError::Vlapic`] if this processor's
    /// emulated controller cannot be reached — without which nothing can decide
    /// whether the guest should be running at all. Nothing is rolled back: the
    /// guest is not entered again either way.
    ///
    /// # Safety
    ///
    /// As [`Vcpu::run`]: the control block must not have moved or been entered
    /// on another processor since this processor last entered it, and the guest
    /// state in it must describe a guest this hypervisor is entitled to run.
    pub unsafe fn run(&mut self, vcpu: &mut Vcpu) -> Result<Infallible, ExitError> {
        // Interrupts are taken away from the guest before it is ever entered,
        // rather than at the first exit: one arriving during the first
        // instruction the guest runs must already be the host's.
        inject::arm(vcpu);
        interrupts::enable();

        loop {
            // Waiting is not idleness: a processor whose guest has been reset
            // has nothing to run until another one starts it, which may never
            // happen, and spinning on that would burn a core for the life of the
            // machine.
            while !self.startable(vcpu)? {
                tpm::present(false);
                usb::present(false);
                vlapic::hold()?;
            }
            tpm::present(true);
            usb::present(true);
            // Deciding what the guest takes can also discover that there is no
            // longer a guest to give it to, because a startup message can arrive
            // at any point up to the entry itself.
            // SAFETY: forwarded to the caller, whose obligations are
            // `Vcpu::run`'s in full.
            let ran = unsafe {
                vcpu.run(|vcpu, phase| match phase {
                    RunPhase::Enter => {
                        let flow = self.enter(vcpu);
                        // Last, once the block to enter is settled: which level
                        // runs is what the counters are armed for.
                        if flow == Flow::Resume {
                            let svme = self
                                .nested
                                .as_ref()
                                .is_some_and(|nested| nested.svm().enabled());
                            pmu::entering(vcpu, svme, vlapic::avic_accelerated(vcpu));
                        }
                        flow
                    }
                    // Decided here rather than inside `exit`, because an exit of
                    // the guest's guest owes nothing to anything that path does
                    // first, and not even its frame is worth setting up for it.
                    RunPhase::Exit => {
                        // First: nothing this hypervisor does from here is the
                        // guest's to count.
                        pmu::exited(vcpu);
                        let flow = if let Some(nested) = self.nested.as_mut()
                            && let Some(slot) = nested.inner()
                        {
                            let guest = inner::Guest {
                                partition: self.partition,
                                pending: &mut self.interrupts,
                                virtualization: &mut self.virtualization,
                                mtrrs: &mut self.mtrrs,
                                census: &self.census,
                                ntos: &mut self.ntos,
                            };
                            let flow = inner::exit(nested, slot, vcpu, guest);
                            if flow == Flow::Leave {
                                self.left = Left::Stopped;
                            }
                            flow
                        } else {
                            self.exit(vcpu)
                        };
                        // The safe point: the exit is answered, the guest at
                        // either level is saved whole and parked, and nothing is
                        // held — so the TPM may run here in its place. Never on
                        // the way out of the guest for good.
                        if flow == Flow::Resume {
                            // INS can hold a destination NPT mapping during the
                            // port operation. Install deferred controller aliases
                            // here, after every instruction/memory lock is gone.
                            if let Err(error) = dimm::service::reconcile(self.partition) {
                                error!("exits: DIMM alias reconfiguration failed: {error}");
                                self.left = Left::Stopped;
                                return Flow::Leave;
                            }
                            tpm::safe_point(vcpu, self.nested.as_mut());
                            usb::safe_point();
                        }
                        flow
                    }
                })
            };
            // The block a guest's guest runs with is built here from one the
            // guest's own entry check has already judged, so a refusal of it is
            // this hypervisor's mistake and is named as one.
            if let Err(VcpuError::Invalid(invalid)) = ran
                && vcpu.selected() != BlockId::Primary
            {
                error!(
                    "exits: the processor refused the block the guest's guest runs with, which is \
                     this hypervisor's mistake rather than the guest's: {invalid}"
                );
            }
            ran?;
            if self.left == Left::Stopped {
                return Err(ExitError::Stopped);
            }
        }
    }

    /// Whether this processor's guest may be entered, having applied whatever
    /// startup message arrived for it.
    ///
    /// The one place a virtual processor is built out of nothing. A guest that
    /// has just been told where to start gets the state a real processor has
    /// coming out of reset, and everything the host was holding for the guest
    /// that ran here before is dropped with it — an interrupt owed to a
    /// processor that has since been reset is owed to nobody.
    fn startable(&mut self, vcpu: &mut Vcpu) -> Result<bool, ExitError> {
        match vlapic::settle()? {
            Resumption::Carry => Ok(true),
            Resumption::Wait => Ok(false),
            Resumption::StartAt(page) => {
                info!(
                    "exits: the guest started this processor at page {:#x}",
                    page.number()
                );
                pmu::reset(vcpu);
                vcpu.start_at(page.number());
                self.reset(vcpu)?;
                Ok(true)
            }
            // The bootstrap processor's answer to the same message, and the only
            // one that does not wait: it is the processor that sends the start-up
            // messages, so nothing would ever release it.
            Resumption::Restart => {
                info!("exits: the guest reset this processor, which restarts at the reset vector");
                pmu::reset(vcpu);
                vcpu.restart();
                self.reset(vcpu)?;
                Ok(true)
            }
        }
    }

    /// Drops everything held for the guest that ran on this processor before
    /// it was reset, whichever level it was running.
    ///
    /// # Errors
    ///
    /// [`ExitError::Vcpu`] if the guest's own block could not be selected
    /// again.
    fn reset(&mut self, vcpu: &mut Vcpu) -> Result<(), ExitError> {
        self.interrupts.reset(vcpu);
        self.virtualization.reset();
        self.ntos.reset();
        if let Some(nested) = &mut self.nested {
            nested.reset(vcpu, self.partition)?;
        }
        Ok(())
    }

    /// Answers one exit.
    ///
    /// The order is not a matter of taste. This processor is out of the guest,
    /// so it says so to the guest's memory first, because until it does a
    /// change to that memory made anywhere on the machine waits for this
    /// processor to leave. An event whose delivery this exit interrupted
    /// has to be taken back before anything can overwrite the injection
    /// field; the guest's task priority has to be taken out of the backing
    /// page before anything consults it while hardware drives the controller,
    /// because the guest moves it there without exiting; and both have
    /// to happen before the exit is answered, because answering one can
    /// send this processor an interrupt.
    ///
    /// The code is matched raw rather than decoded through [`svm::Reason`].
    /// Every exit answered below is one the architecture gives a single code,
    /// so decoding first would turn one dispatch into two — a jump through a
    /// table to reach the reason and a second through another to reach the
    /// answer, both of them indirect branches on the one path every exit takes.
    /// What the decoded form is for is the codes that carry a register number
    /// or a vector, and nothing here answers one of those.
    fn exit(&mut self, vcpu: &mut Vcpu) -> Flow {
        let code = vcpu.primary_control().exit_code;
        // First, and one relaxed store: a change to the guest's memory makes
        // every processor inside the guest leave it and waits for each of them,
        // so a processor that has left and not said so is one such a change
        // waits out in full.
        self.partition.after_exit();
        self.census.record(vcpu);
        // Read out of the control block rather than out of the controller: which
        // authority owned the guest's task priority for the run that has just
        // ended is whatever the processor was entered with, and the controller
        // answers what the next entry will try to arrange.
        vlapic::observe_task_priority(vlapic::avic_accelerated(vcpu));
        // This processor is out of the guest and consults its controller below
        // before going back in, so nothing needs to interrupt it to make it
        // look.
        let _ = vlapic::set_away(false);
        // Withdrawn beside the away flag and for the same reason: a sender
        // that reads the running bit from here on takes the kick path, and
        // the rescan every park and every entry performs is what finds what
        // the kick is for. This is the only withdrawal there is — nothing
        // between here and the next entry's publication sets the bit again, so
        // the park below and a deactivation on the way back in both stand on
        // this one.
        let _ = vlapic::avic_unpublish_running();
        self.interrupts.complete_iret(vcpu);
        let next_rip = if Pending::needs_next_rip(vcpu) {
            let addressing = Addressing::from_vcpu(vcpu);
            match self
                .partition
                .with_memory(addressing, |guest| emulate::next_rip(vcpu, guest))
            {
                Ok(next_rip) => Some(next_rip),
                Err(error) => {
                    error!("exits: could not recover an interrupted software event: {error}");
                    self.left = Left::Stopped;
                    return Flow::Leave;
                }
            }
        } else {
            None
        };
        self.interrupts.harvest(vcpu, next_rip);
        // Before the exit is answered rather than after, because answering one
        // can resume the guest and the portal must be gone by the time it runs
        // again.
        if let Some(firmware) = &mut self.firmware {
            firmware.retire(vcpu, self.partition);
        }
        if self.ntos.retrying() {
            address_space::retry(vcpu, self.partition, None, NtosLevel::Guest, &mut self.ntos);
        }
        let flow = match code {
            ExitCode::IOIO => io::exit(vcpu, self.partition, None, &mut self.interrupts),
            ExitCode::CPUID
            | ExitCode::MSR
            | ExitCode::VMMCALL
            | ExitCode::HLT
            | ExitCode::MWAIT
            | ExitCode::MWAIT_ARMED
            | address_space::WRITE
            | task_priority::WRITE => self.instruction(vcpu, code),
            ExitCode::NPF => npf::exit(
                vcpu,
                self.partition,
                self.nested.as_ref(),
                &mut self.interrupts,
            ),
            ExitCode::AVIC_INCOMPLETE_IPI => avic::incomplete_ipi(vcpu, &mut self.census),
            ExitCode::AVIC_NOACCEL => avic::unaccelerated_access(
                vcpu,
                self.partition,
                &mut self.interrupts,
                &mut self.census,
            ),
            ExitCode::VMRUN
            | ExitCode::VMLOAD
            | ExitCode::VMSAVE
            | ExitCode::STGI
            | ExitCode::CLGI
            | ExitCode::SKINIT
            | ExitCode::INVLPGA => self.extension(vcpu, code),
            // Two exits that are answered by the fact of having happened.
            //
            // The first says the guest became willing to take an interrupt: the
            // window was armed to produce exactly this exit, and what to inject
            // is decided below for every exit alike. The second says a physical
            // interrupt arrived while the guest was running — it was taken by
            // the host at the world switch and has already been given to
            // whichever controller it was for, and the exit itself carries
            // nothing further.
            ExitCode::VINTR | ExitCode::INTR | ExitCode::NMI => Flow::Resume,
            // The guest left an interrupt handler, which ends the window during
            // which it takes no further non-maskable interrupt.
            ExitCode::IRET => {
                self.interrupts.intercepted_iret(vcpu);
                Flow::Resume
            }
            // Intercepted only while the guest's global interrupt flag is kept
            // here and clear: the exception goes back to the guest, and the
            // next entry discards it where only breakpoints raised it.
            DEBUG_EXCEPTION => {
                self.interrupts
                    .raise_exception(vcpu, Event::exception(Vector::DEBUG));
                Flow::Resume
            }
            _ => {
                error!("exits: unhandled {code:?}");
                Flow::Leave
            }
        };
        if flow == Flow::Leave {
            // Nothing here could answer the exit, whichever handler decided so.
            self.left = Left::Stopped;
            return flow;
        }
        Flow::Resume
    }

    /// Answers one of the extension's instructions: performed for a guest the
    /// image lets run guests of its own, an invalid opcode for any other, which
    /// is told the extension is disabled.
    fn extension(&mut self, vcpu: &mut Vcpu, code: ExitCode) -> Flow {
        let Some(nested) = &mut self.nested else {
            return hidden_svm::refuse(vcpu, &mut self.interrupts);
        };
        // Every processor but the one the guest was entered on joins it after
        // the hand-over, and has no firmware stage of its own.
        let handed = self.firmware.as_ref().is_none_or(Firmware::past_handover);
        extension::exit(
            vcpu,
            self.partition,
            nested,
            code,
            handed,
            &mut self.interrupts,
        )
    }

    /// Computes the complete instruction length before any emulated effects.
    fn instruction(&mut self, vcpu: &mut Vcpu, code: ExitCode) -> Flow {
        let completed = match instruction::completion(vcpu, self.partition, None) {
            Ok(completed) => completed,
            Err(error) => return instruction::failed(vcpu, error, &mut self.interrupts),
        };
        match code {
            ExitCode::CPUID => cpuid::exit(
                vcpu,
                self.nested.as_ref().map(Nested::view),
                &mut self.interrupts,
                completed,
            ),
            ExitCode::MSR => self.virtualization.exit(
                vcpu,
                &mut self.mtrrs,
                self.nested.as_mut(),
                &mut self.interrupts,
                completed,
            ),
            ExitCode::VMMCALL => {
                let sources = hypercall::Sources {
                    nested: self.nested.as_ref(),
                    census: &self.census,
                };
                match hypercall::exit(
                    vcpu,
                    self.partition,
                    None,
                    sources,
                    &mut self.interrupts,
                    completed,
                ) {
                    Some(flow) => flow,
                    None => self.notified(vcpu, completed),
                }
            }
            ExitCode::HLT => self.halted(vcpu, completed),
            // Intercepted only while the TPM has work: its quantum, and then
            // the wait completes as a wake nothing caused, which the
            // architecture allows of every wait.
            ExitCode::MWAIT | ExitCode::MWAIT_ARMED => {
                tpm::wait(vcpu);
                completed.apply(vcpu, &mut self.interrupts);
                Flow::Resume
            }
            task_priority::WRITE => task_priority::exit(
                vcpu,
                self.partition,
                None,
                true,
                &mut self.interrupts,
                completed,
            ),
            address_space::WRITE => address_space::exit(
                vcpu,
                self.partition,
                None,
                NtosLevel::Guest,
                &mut self.ntos,
                &mut self.interrupts,
                completed,
            ),
            _ => Flow::Leave,
        }
    }

    /// Acts on one of the portal's two notifications, if this processor is the
    /// one that has a portal.
    ///
    /// Reached only for an instruction that is not one of this hypervisor's own
    /// hypercalls: [`hypercall::exit`] decides that, by a selector no
    /// notification marker can be mistaken for, and answers the ones that
    /// are.
    ///
    /// A call that is not a notification the portal could send now is
    /// answered by what the guest is. A guest that may run guests of its own
    /// is a hypervisor, and the instruction is one it may use: one nothing here
    /// answers is the invalid opcode it is on hardware where nothing intercepts
    /// it, so that no instruction such a guest executes stops its own
    /// processor. Any other guest has no business making the call — the
    /// instruction is intercepted for the portal's sake alone — and stops.
    fn notified(&mut self, vcpu: &mut Vcpu, completed: Completion) -> Flow {
        let notified = match &mut self.firmware {
            Some(firmware) => {
                firmware.notified(vcpu, self.partition, &mut self.interrupts, completed)
            }
            None => Err(Stray::NoPortal),
        };
        match notified {
            Ok(flow) => flow,
            Err(stray) if self.nested.is_some() => {
                trace!("exits: {stray}, so it takes an invalid opcode");
                self.interrupts
                    .raise_exception(vcpu, Event::exception(Vector::INVALID_OPCODE));
                Flow::Resume
            }
            Err(stray) => {
                error!("exits: {stray}");
                Flow::Leave
            }
        }
    }

    /// Decides what the guest takes on its way back in, or that there is no
    /// longer a guest to enter.
    ///
    /// Everything asked of the controller here is a *last* look — nothing else
    /// will consult it before the guest is running again. So the store saying
    /// this processor has stopped watching comes before all of them, and
    /// that pairing is what stops any being lost to a processor that was
    /// entering the guest as the answer changed: a sender that misses the
    /// flag is one whose message one of these looks finds, and a
    /// look that misses the message is one the sender's doorbell interrupts.
    #[expect(
        clippy::too_many_lines,
        reason = "one sequence of decisions, each of which depends on what the ones before it                   left in the control block and in the controller"
    )]
    fn enter(&mut self, vcpu: &mut Vcpu) -> Flow {
        if self.interrupts.shutdown() {
            self.left = Left::Stopped;
            return Flow::Leave;
        }
        let _ = vlapic::set_away(true);
        // Before the guest's guest is built an entry, which composes its
        // intercepts out of what is said here.
        address_space::arm(vcpu, self.nested.as_mut());
        if let Some(nested) = self.nested.as_mut()
            && let Some(slot) = nested.inner()
        {
            match Self::enter_inner(
                nested,
                slot,
                vcpu,
                self.partition,
                &mut self.interrupts,
                &mut self.ntos,
            ) {
                Ok(Entered::Inner) => return Flow::Resume,
                Ok(Entered::Guest) => {}
                Ok(Entered::Reset) => {
                    self.left = Left::Held;
                    return Flow::Leave;
                }
                Err(left) => {
                    self.left = left;
                    return Flow::Leave;
                }
            }
        }
        // The control block's acceleration follows the guest's own state at
        // every entry: the enable bit, the backing page, the tables and the
        // description of the controllers' register page move here, and an entry
        // that changes nothing pays two comparisons for it. A failure demotes to
        // the software path below rather than refusing the entry.
        if let Err(error) = vlapic::avic_reconcile(vcpu, self.partition) {
            error!("exits: the interrupt acceleration could not be reconciled: {error}");
        }
        // Read out of the block rather than out of the controller, because the
        // block is what the processor is about to be entered with. The two agree
        // whenever the reconciliation above succeeded; where it could not, the
        // controller still asks for the hardware and the block was deliberately
        // left unarmed, and everything below has to serve the entry that is
        // actually going to happen.
        let driving = Driving::of(vlapic::avic_accelerated(vcpu));
        vcpu.intercept_task_priority(driving.intercepts_task_priority());
        if driving.hands_over() {
            // Everything the model is still holding that the hardware can
            // deliver goes into the backing page, so that the hardware both
            // delivers each vector and retires it. Nothing is injected below but
            // the one arrival no controller holds in service, and a failure here
            // leaves the interrupt in the model for the nomination to carry.
            if let Err(error) = vlapic::avic_hand_over() {
                error!(
                    "exits: the controller could not hand its interrupts to the hardware: {error}"
                );
            }
        }
        // CR8 reads use V_TPR with either delivery mode. A nested guest may
        // have updated the shared controller while the primary block was idle.
        Self::mirror_task_priority(vcpu);
        // A non-maskable interrupt another processor sent this one is held by
        // the controller, because the processor that sent it could not reach
        // what this exit loop owns.
        while vlapic::take_nmi().unwrap_or(false) {
            self.interrupts.raise_nmi();
            trace!("exits: this processor was owed a non-maskable interrupt");
        }
        // The single step of a `VMRUN` the guest's guest has just exited from,
        // which completed the instruction.
        if let Some(nested) = &mut self.nested
            && nested.take_step()
        {
            self.interrupts
                .raise_exception(vcpu, Event::exception(Vector::DEBUG));
        }
        // A startup message is not something an entry can carry: it says this
        // processor's guest no longer exists, so the loop takes the processor
        // back rather than entering a guest that has been reset out from under
        // it — unless the guest runs guests of its own, whose global interrupt
        // flag holds the INIT off while it is clear, and who may have asked
        // for INITs to arrive as an exception instead.
        let init = if vlapic::running().unwrap_or(true) {
            None
        } else {
            Some(
                self.nested
                    .as_ref()
                    .map_or(Init::Reset, |nested| nested.guest_init(vcpu)),
            )
        };
        if let Some(nested) = &mut self.nested {
            nested.hold_init(vcpu, init == Some(Init::Hold));
        }
        match init {
            Some(Init::Reset) => {
                self.left = Left::Held;
                return Flow::Leave;
            }
            Some(Init::Redirect) if vlapic::redirect_init().unwrap_or(false) => {
                self.interrupts.raise_exception(vcpu, events::redirected());
            }
            Some(Init::Hold | Init::Redirect) | None => {}
        }
        // Selected and committed as two steps, because only the second knows
        // whether the guest was actually given anything. The controller
        // nominates the highest-priority vector it has and keeps it requested;
        // the injection may then be declined — an event already part-way
        // through delivery goes first, a non-maskable interrupt outranks it, the
        // guest's interrupt window may be shut — and a controller that had
        // already consumed the request would have thrown the interrupt away.
        //
        // Both answers come out of one look at the controller, and the second is
        // the wider one: what an interrupt window is armed for. A guest changes
        // its task priority without exiting, so the vector that priority is
        // holding back has to be armed as well as the one it admits — otherwise
        // the guest lowering it is a change nothing on this machine hears about.
        //
        // Under the acceleration the window is never armed at all: the
        // pending-interrupt fields are ignored on entry by a processor driving
        // the controller itself, and leaving one armed would exit on every
        // window the guest opens. What is nominated there is only what the
        // hand-over above could not give the hardware — an arrival the legacy pin
        // brought in, which no controller holds in service — and it is injected
        // outright the moment the guest is willing, which is all the software
        // path owes it.
        inject::discard_breakpoints(vcpu, self.software_gif());
        let mut nomination = vlapic::nominate().unwrap_or_default();
        if !driving.arms_a_window() {
            nomination.blocked = None;
        }
        let (candidate, blocked) = (nomination.deliverable, nomination.blocked);
        let injected = self
            .interrupts
            .commit(vcpu, candidate, blocked, self.software_gif());
        // Only when there was something to decide about. Every exit reaches
        // here, and a guest with nothing owed would otherwise describe that
        // several thousand times a second — but an entry that had a candidate,
        // or armed a window, or put something in is one of the few that says
        // where an interrupt went.
        if candidate.is_some() || blocked.is_some() || injected != Injected::Nothing {
            trace!(
                "exits: entering with candidate {candidate:?}, blocked {blocked:?}, injected \
                 {injected:?}, virtual tpr {:#x}",
                vcpu.primary_control().interrupt_control.virtual_tpr()
            );
        } else {
            trace!(
                "exits: entering with candidate {candidate:?}, blocked {blocked:?}, injected \
                {injected:?}"
            );
        }
        if let Injected::Interrupt(vector) = injected {
            let _ = vlapic::committed(vector);
        }
        // Where a change to the guest's memory made on another processor is
        // honoured: this processor says it is going into the guest, and is told
        // whether anything has been made stricter since it was last in there — in
        // which case the entry discards what it cached of this guest's
        // translations. One relaxed store, one fence, one relaxed load and a
        // comparison, and it is deliberately after the acceleration has been
        // reconciled above: a processor waiting for that transition is not yet
        // in the guest, and one that said it was would be a processor a change
        // to the guest's memory waits for with interrupts already clear.
        self.partition.before_entry(vcpu);
        // Published last, when everything the entry prepared is in place and
        // the guest is about to run: from here until the exit, another
        // processor's own hardware may resolve an interprocessor interrupt to
        // this one and announce it without raising an exit on either side.
        if driving.publishes_running() {
            let _ = vlapic::avic_publish_running();
        }
        Flow::Resume
    }

    /// Decides the entry of the guest's guest in `slot`, or that the guest is
    /// entered in its place, or that there is no longer a guest to enter.
    ///
    /// What the entry of a guest's guest has in common with the guest's is
    /// what is about the guest's processor: a non-maskable interrupt another
    /// processor sent it, and an `INIT` — which the guest's own block decides
    /// the fate of, and [`Nested::enter_inner`] answers. What it does
    /// not have is everything about the guest's controller, which is not the
    /// one running — the hardware never drives a controller for the guest's
    /// guest, so the acceleration is neither reconciled nor published here,
    /// and the guest's controller is only asked whether the guest is owed
    /// something that ends its guest's run.
    fn enter_inner(
        nested: &mut Nested,
        slot: AuxiliarySlot,
        vcpu: &mut Vcpu,
        partition: &Partition,
        interrupts: &mut Pending,
        tracker: &mut ntos::Cpu,
    ) -> Result<Entered, Left> {
        while vlapic::take_nmi().unwrap_or(false) {
            interrupts.raise_nmi();
        }
        let entered = nested
            .enter_inner(vcpu, partition, interrupts, slot)
            .map_err(|error| {
                error!("exits: the guest's guest could not be entered: {error}");
                Left::Stopped
            })?;
        if entered == Entered::Inner {
            // Where the guest's handler for an exit of its guest ends, if the
            // counters were measuring one.
            pmu::close(vcpu, nested.take_answered());
            // The one thing an entry owes the guest's memory, at either level:
            // this processor says it is going in, and discards what it cached
            // if anything was made stricter meanwhile — and the tree the
            // guest's guest runs on is emptied where it was composed from
            // something made stricter since, which only a processor that has
            // said it is going in can read without missing a barrier.
            partition.before_entry(vcpu);
            nested.entering(partition, slot);
            address_space::entered(vcpu, partition, nested.tables(slot), tracker);
        }
        Ok(entered)
    }

    /// Parks this processor while its guest has nothing to take.
    ///
    /// The guest halted, which is a request to be woken by an interrupt, and
    /// what it is owed is in software: an interrupt window is a field read at
    /// an entry, so leaving the guest halted with one armed makes the
    /// wake-up depend on something re-entering it. Here the wait is the
    /// *host's* instead — the processor halts with its own interrupts
    /// enabled, where a physical arrival, a doorbell from another processor
    /// and a startup message all reach it — and the guest is re-entered
    /// with whatever that produced.
    ///
    /// The halt is stepped over first, because the wait below is what it asked
    /// for: coming back to it would halt twice for one request, and every wake
    /// would find the same instruction and do it again.
    ///
    /// The running bit was withdrawn by [`Exits::exit`] and is not withdrawn
    /// again here. That withdrawal is the half the park protocol pairs with the
    /// rescan below: it precedes it on this processor in program order, nothing
    /// between the two publishes the bit — the only thing that does runs after
    /// everything an entry prepares — and a request that landed either side of
    /// it is one the rescan finds. Withdrawing a second time would be a locked
    /// read-modify-write on a line every sender's hardware reads, bought for
    /// nothing; `vlapic` states the ordering both halves need where the bit is
    /// withdrawn.
    fn halted(&mut self, vcpu: &mut Vcpu, completed: Completion) -> Flow {
        completed.apply(vcpu, &mut self.interrupts);
        let vcpu = &*vcpu;
        park(vcpu, || self.wakeable(vcpu));
        Flow::Resume
    }

    /// Whether there is anything for this processor's guest to be re-entered
    /// for.
    ///
    /// The exact question a halted processor asks, and it is the architecture's
    /// rather than a convenience: an interrupt the guest's own priority is
    /// holding back does not wake a halted processor on real hardware either,
    /// and a guest cannot lower that priority while it is halted. So a vector
    /// that is merely pending is not a reason, and the two things that reach a
    /// guest whatever it has masked are — a non-maskable interrupt, and a
    /// startup message from another processor.
    ///
    /// The backing page is consulted whenever the control block's own enable
    /// bit is set, and that is not the same condition as the acceleration
    /// being permitted. The permission can be withdrawn for the whole
    /// machine by any processor, while this one is parked and reaching no
    /// entry — and the page goes on collecting requests from every peer
    /// still driving its own block until each of them notices at its next
    /// entry. Judged by the permission, this processor would park again
    /// with the only copy of a vector in a page it had stopped consulting
    /// and the kick that announced it already spent. Judged by the enable
    /// bit, the entry this answer produces settles the page — it either
    /// leaves the hardware to deliver what is there or takes the page's
    /// state into the model, and an entry that clears the enable bit
    /// instead is one after which this is not asked again.
    ///
    /// A guest whose global interrupt flag is clear takes no maskable
    /// interrupt at all, and holds an `INIT` off, so neither is a reason
    /// either: on real hardware such a processor halts until something it can
    /// take arrives.
    fn wakeable(&self, vcpu: &Vcpu) -> bool {
        // A directly queued exception lives in EVENTINJ rather than Pending.
        vcpu.primary_control().event_injection.valid()
            || self.interrupts.owed()
            || (!vlapic::running().unwrap_or(true) && inject::gif(vcpu, self.software_gif()))
            || (inject::interrupts_unmasked(vcpu, self.software_gif())
                && (vlapic::nominate().unwrap_or_default().deliverable.is_some()
                    || (vlapic::avic_accelerated(vcpu)
                        && vlapic::avic_deliverable().unwrap_or(false))))
    }

    /// The guest's global interrupt flag where it is kept in software, which is
    /// where its block keeps none and the guest may run guests of its own — or
    /// `None` where the guest cannot clear it at all.
    fn software_gif(&self) -> Option<bool> {
        self.nested.as_ref().map(|nested| nested.svm().gif())
    }

    /// Brings the control block's virtual task priority into agreement with the
    /// emulated register.
    ///
    /// The guest's task priority is one register reached through two doors: the
    /// control block's copy, which the processor answers a guest's `CR8` access
    /// from and compares an armed interrupt window against, and the emulated
    /// register the guest writes through the page or a model-specific register.
    /// Every CR8 write is intercepted while software delivers, so the model
    /// owns the complete byte. This mirrors its class before entry, giving
    /// native CR8 reads and interrupt windows the same priority as the model.
    ///
    /// Hardware delivery takes the class from its backing page, because AVIC
    /// also returns CR8 reads from `V_TPR`. The primary block may be stale
    /// after a shared-controller CR8 write by a nested guest updated only
    /// its own selected block. The actual primary delivery mode chooses the
    /// authority.
    ///
    /// Every primary entry mirrors it, including first entry, reset and return
    /// from a nested guest. An unchanged class leaves the clean group alone.
    ///
    /// Only the class is held in the control block, which is the upper nibble
    /// of the emulated byte — and [`vlapic::Priority::class`] is where that
    /// narrowing is written, because the processor compares this field against
    /// the class the interrupt window is armed with and the two have to be the
    /// same nibble of the same rule.
    fn mirror_task_priority(vcpu: &mut Vcpu) {
        let Ok(priority) = vlapic::held_task_priority(vlapic::avic_accelerated(vcpu)) else {
            return;
        };
        let class = priority.class();
        if vcpu.primary_control().interrupt_control.virtual_tpr() == class {
            return;
        }
        let control = vcpu.primary_control_mut();
        control.interrupt_control = control.interrupt_control.with_virtual_tpr(class);
        vcpu.soil_block(BlockId::Primary, CleanBits::INTERRUPT);
    }
}

/// Waits, halted, until `wakeable` says there is something to re-enter the
/// guest `vcpu` runs for — giving the TPM of the hypervisor's own the time in
/// between, in the image that has one.
///
/// Said to be away for the whole of the wait, and that is not decoration: a
/// processor delivering into this processor's controller only rings the
/// doorbell for one that has stopped watching, and without the flag it would
/// leave a request bit in a controller whose processor is asleep, or running
/// the TPM, and set nothing to wake it.
fn park(vcpu: &Vcpu, wakeable: impl Fn() -> bool) {
    if wakeable() {
        return;
    }
    let _ = vlapic::set_away(true);
    trace!("exits: the guest halted with nothing to take; waiting for something to give it");
    usb::halt(vcpu, &wakeable);
    let _ = vlapic::set_away(false);
}

/// Which authority delivers this processor's interrupts for the run about to
/// happen, and therefore what the entry does about them.
///
/// One term, taken from the control block, and the four questions below are all
/// of what an entry asks it. Written as a value because the term is the one
/// this loop had wrong. It used to ask the *controller* whether the
/// acceleration was permitted, which is what [`vlapic::avic_reconcile`] tries
/// to bring the block to and not what the block ends up carrying — and the two
/// disagree wherever a transition could not be performed, wherever another
/// processor demoted the machine a microsecond earlier, and on the boot
/// processor's first entry, where the activation state is published before any
/// block names a page.
///
/// What that produced was an entry that was half of each: the task priority the
/// processor really does honour left holding a stale value, so a wrong `CR8`
/// and an interrupt window judged against the wrong number; the window itself
/// withdrawn, so a vector the guest's own priority is holding back is armed
/// nowhere and the guest lowering that priority produces no exit; and the
/// running bit published for a block with the acceleration off, so a peer's
/// hardware deposits an interrupt in a page nothing on the software path reads.
/// One transient failure lost an interrupt and stranded another, and the next
/// entry did it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Driving {
    /// The hardware, which delivers out of the backing page and evaluates the
    /// priorities there without an exit.
    Hardware,
    /// The software, which delivers by injecting into the control block what
    /// the emulated controller nominates.
    Software,
}

impl Driving {
    /// Which of them the control block leaves driving.
    ///
    /// One term is enough because the two authorities own the same registers,
    /// one at a time: each question below belongs to exactly one of them,
    /// so every answer is this term or its complement and none of them may
    /// be decided from anything else.
    const fn of(accelerated: bool) -> Self {
        if accelerated {
            Self::Hardware
        } else {
            Self::Software
        }
    }

    /// Whether what the model is still holding crosses into the backing page,
    /// so that the hardware both delivers each vector and retires it.
    const fn hands_over(self) -> bool {
        matches!(self, Self::Hardware)
    }

    /// Whether CR8 writes must exit to update the model's complete byte.
    const fn intercepts_task_priority(self) -> bool {
        matches!(self, Self::Software)
    }

    /// Whether the vector the guest's own priority is holding back is armed, so
    /// that the guest lowering that priority produces an exit.
    const fn arms_a_window(self) -> bool {
        matches!(self, Self::Software)
    }

    /// Whether this processor says it is in the guest, so that a peer's
    /// hardware may deliver to it without an exit.
    const fn publishes_running(self) -> bool {
        matches!(self, Self::Hardware)
    }
}

/// The exit of a debug exception the guest raised.
const DEBUG_EXCEPTION: ExitCode = match ExitCode::exception(Vector::DEBUG) {
    Some(code) => code,
    None => panic!("a debug exception has an exit code"),
};

/// Why the exit loop stopped entering the guest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Left {
    /// An exit nothing here could answer for, which ends the guest.
    Stopped,
    /// The guest reset this processor. There is nothing wrong and nothing to
    /// report: the processor waits to be started again.
    Held,
}

/// Why the guest stopped.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum ExitError {
    /// The processor would not enter the control block, or would not enter it
    /// again.
    #[error(transparent)]
    Vcpu(#[from] VcpuError),
    /// An exit was one nothing here could answer for, so the guest was left
    /// rather than resumed on state the host had not fixed.
    #[error("guest execution stopped after an unhandled VM exit")]
    Stopped,
    /// This processor's emulated controller could not be reached, so nothing
    /// could say whether its guest should be running at all.
    #[error(transparent)]
    Vlapic(#[from] VlapicError),
}

#[cfg(test)]
mod tests {
    //! The one decision this loop makes that needs no guest: what an entry does
    //! about this processor's interrupts. Everything else here runs a control
    //! block, and a control block cannot be built on a host.

    use super::Driving;

    #[test]
    fn the_shape_of_an_entry_is_whatever_the_control_block_carries() {
        // Both rows, question by question, against the block's own answer.
        let hardware = Driving::of(true);
        assert_eq!(hardware, Driving::Hardware);
        assert!(hardware.hands_over());
        assert!(!hardware.intercepts_task_priority());
        assert!(!hardware.arms_a_window());
        assert!(hardware.publishes_running());

        let software = Driving::of(false);
        assert_eq!(software, Driving::Software);
        assert!(!software.hands_over());
        assert!(software.intercepts_task_priority());
        assert!(software.arms_a_window());
        assert!(!software.publishes_running());
    }

    #[test]
    fn every_decision_an_entry_makes_follows_the_one_term() {
        // The property that keeps the want and the have from being confused
        // again: not one of these four may be answered from anything but which
        // authority the block leaves driving, so each of them differs between the
        // two. One that stopped differing would be one decided elsewhere, and the
        // entry would once more be able to be half of each.
        let (hardware, software) = (Driving::Hardware, Driving::Software);
        assert_ne!(hardware.hands_over(), software.hands_over());
        assert_ne!(
            hardware.intercepts_task_priority(),
            software.intercepts_task_priority()
        );
        assert_ne!(hardware.arms_a_window(), software.arms_a_window());
        assert_ne!(hardware.publishes_running(), software.publishes_running());
    }
}
