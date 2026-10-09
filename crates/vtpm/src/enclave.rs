//! The TPM's guest, run a slice at a time on whichever processor has time for
//! it.
//!
//! There is one guest and it runs on one processor at a time: a processor that
//! wants to run it takes it, and one that finds it taken leaves it to the
//! processor that has it. A slice is one stretch of it on one processor, in
//! the place of the guest that processor was running, which by then has
//! exited and is parked exactly as it left the processor.
//!
//! # What a slice swaps
//!
//! The guest's extended state is set aside for the TPM's around the whole
//! slice, because the cryptography uses the vector registers and the guest's
//! are still in them. The registers `VMLOAD` and `VMSAVE` carry are the TPM's
//! own control block's, so the guest's segments and system-call registers are
//! never touched. Everything else a world switch moves is moved by it.
//!
//! # What ends a slice
//!
//! The guest halting, which is how it says it has answered the request in its
//! mailbox and has nothing left to do; the caller's condition, asked before
//! every entry; or an exit the guest was never meant to make, which is the
//! guest failing. A physical interrupt stops the guest too, and its handler
//! has run by the time the slice asks the caller whether to go on — which is
//! how the caller learns that the processor is wanted back.

use core::fmt;

use paging::{DirectMap, Frames};
use spin::Mutex;
use svm::ExitCode;
use tpm_guest::layout::call;
use vcpu::{
    Flow, RunPhase, Service, Vcpu,
    xstate::{self, Area, Mask},
};

use crate::{Memory, VtpmError, block, mailbox::Mailbox};

/// The TPM's guest, ready to run.
#[derive(Debug)]
pub struct Enclave {
    /// What a processor running the guest holds for as long as it does.
    running: Mutex<Running>,
    /// The mailbox the guest is talked to through.
    mailbox: Mailbox,
}

/// What a processor running the TPM's guest holds.
#[derive(Debug)]
struct Running {
    /// The guest's control block and registers.
    service: Service,
    /// Where the extended state of the guest the processor was running is set
    /// aside to for the slice.
    guest: Area,
    /// The TPM's guest's extended state, between slices.
    own: Area,
}

/// How a slice ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The guest halted: it has answered the request in its mailbox and has
    /// nothing left to do until it is given another.
    Idle,
    /// The caller's condition said to stop before the guest halted.
    Stopped,
    /// Another processor is running the guest.
    Busy,
}

/// An exit the TPM's guest was never meant to make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault {
    /// Why it exited.
    pub code: ExitCode,
    /// What the processor reported with it.
    pub info: [u64; 2],
    /// Where the guest was.
    pub rip: u64,
}

impl fmt::Display for Fault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "exit {:#x} ({:#x}, {:#x}) at {:#x}",
            self.code.bits(),
            self.info[0],
            self.info[1],
            self.rip
        )
    }
}

impl Enclave {
    /// Loads the TPM's guest and builds what running it takes: its control
    /// block, tagged with an identifier of the machine's supply, and the areas
    /// extended state is set aside to.
    ///
    /// The areas hold the components of AVX-512 where the processor has them
    /// and of AVX2 otherwise. That is everything the cryptography can touch on
    /// this processor whichever generation of it the guest chooses, since the
    /// guest chooses one only from what the processor has.
    ///
    /// # Errors
    ///
    /// As [`Memory::load`] and [`block::create`], or
    /// [`VtpmError::Partition`] if no identifier is left, or
    /// [`VtpmError::Vcpu`] if the processor cannot set extended state aside.
    pub fn create(frames: &mut Frames, window: DirectMap) -> Result<Self, VtpmError> {
        let memory = Memory::load(frames, window)?;
        let asid = partition::asids()?.take()?;
        let service = block::create(frames, window, &memory, asid)?;
        let own = Area::new(Mask::Avx512).or_else(|_| Area::new(Mask::Avx2))?;
        let guest = Area::new(own.mask())?;
        Ok(Self {
            running: Mutex::new(Running {
                service,
                guest,
                own,
            }),
            mailbox: Mailbox::at(window, memory.mailbox())?,
        })
    }

    /// Runs the TPM's guest on the processor `on` runs on, for as long as
    /// `go_on` says to and the guest has something to do.
    ///
    /// `go_on` is asked before every entry, the first included, with the
    /// global interrupt flag clear: an interrupt arriving after it answered
    /// stops the guest at once rather than being missed, and `go_on` must not
    /// wait for one. Whether a physical interrupt stops the guest at all is
    /// the ordinary interrupt flag's to say, as the caller has it.
    ///
    /// # Errors
    ///
    /// [`VtpmError::Faulted`] if the guest made an exit it was never meant to
    /// make, or [`VtpmError::Vcpu`] if the processor refused its control
    /// block.
    ///
    /// # Safety
    ///
    /// [`xstate::enable`] has run on the calling processor.
    pub unsafe fn run_slice(
        &self,
        on: &Vcpu,
        mut go_on: impl FnMut() -> bool,
    ) -> Result<Ended, VtpmError> {
        let Some(mut running) = self.running.try_lock() else {
            return Ok(Ended::Busy);
        };
        let Running {
            service,
            guest,
            own,
        } = &mut *running;
        // What the slice comes to unless the guest's exit says otherwise.
        let mut ended = Ok(Ended::Stopped);
        let mut answer = |service: &mut Service, phase: RunPhase| match phase {
            RunPhase::Enter if go_on() => Flow::Resume,
            RunPhase::Enter => Flow::Leave,
            RunPhase::Exit => match self.exited(service) {
                Ok(None) => Flow::Resume,
                Ok(Some(slice)) => {
                    ended = Ok(slice);
                    Flow::Leave
                }
                Err(fault) => {
                    ended = Err(VtpmError::Faulted(fault));
                    Flow::Leave
                }
            },
        };
        let run = || {
            // SAFETY: the guest is the TPM's, whose control block this crate
            // built over memory of its own and whose every exit beyond
            // computing is intercepted.
            unsafe { service.run(on, &mut answer) }
        };
        // SAFETY: the caller guarantees `enable` ran here. Nothing the slice
        // runs writes `XCR0`: the guest's `XSETBV` exits and is a fault, and
        // the hypervisor never writes it. Nothing on this processor but the
        // guest depends on the vector registers, because this image is built
        // for a target without them, the interrupt handlers that run between
        // the guest's exits included.
        unsafe { xstate::exchange(guest, own, run) }??;
        ended
    }

    /// Answers an exit of the guest: `None` to enter it again, the way the
    /// slice ended, or the fault the exit was.
    fn exited(&self, service: &mut Service) -> Result<Option<Ended>, Fault> {
        let control = service.control();
        match control.exit_code {
            // The handler has run; the slice's condition says whether the
            // processor is wanted back.
            ExitCode::INTR | ExitCode::NMI | ExitCode::SMI | ExitCode::INIT => Ok(None),
            ExitCode::HLT => {
                service.skip(HLT_BYTES);
                Ok(Some(Ended::Idle))
            }
            ExitCode::VMMCALL if service.save().rax == call::LOG => {
                self.mailbox.log();
                service.skip(VMMCALL_BYTES);
                Ok(None)
            }
            code => Err(Fault {
                code,
                info: [control.exit_info_1, control.exit_info_2],
                rip: service.save().rip,
            }),
        }
    }
}

/// Bytes of `HLT`, as the image's code has it.
const HLT_BYTES: u64 = 1;

/// Bytes of `VMMCALL`, as the image's code has it.
const VMMCALL_BYTES: u64 = 3;
