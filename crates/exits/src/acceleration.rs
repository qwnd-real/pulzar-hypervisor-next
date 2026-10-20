//! The two exits a guest raises while the hardware drives its interrupt
//! controller.
//!
//! One says the hardware started delivering an interrupt between the guest's
//! own processors and could not finish; the other says the guest touched a
//! controller register the hardware does not implement. The incomplete delivery
//! is finished in whichever way its failure's rule says, and the unaccelerated
//! access is either bookkept — the hardware completed it before it exited — or
//! performed at whichever of the controller's two faces the guest reached the
//! register through.
//!
//! Which of those an access is turns on the face the control block was
//! entered with, which is [`avic::face`]: a trap has already stepped the guest
//! past the access, so answering one as a fault would decode and perform the
//! instruction after it.

use avic::{Access, Register, Unaccelerated};
use emulate::Outcome;
use inject::Pending;
use log::{error, trace};
use partition::Partition;
use svm::{
    avic::{IncompleteIpiExit, UnacceleratedAccessExit},
    exit::NestedPageFault,
};
use vcpu::{Flow, Vcpu};
use x86_64::PhysAddr;

use crate::{census::Census, npf};

/// Whether the hardware completes writes to the extended local vector table
/// entries before exiting, on this machine.
fn extended_lvt_traps() -> bool {
    avic::machine().is_some_and(avic::Machine::extended_lvt_traps)
}

/// Answers an interrupt the hardware could not finish delivering between the
/// guest's processors.
///
/// The exit is trap-like — the processor has already stepped the guest past
/// the request — and the finishing is [`vlapic`]'s, keyed by the failure the
/// hardware reported. Always resumes: every rule either completes the interrupt
/// in software, wakes whoever the hardware already delivered to, or discards a
/// command the architecture refuses outright, and a failure of any of the three
/// is logged rather than visited on the guest, which keeps running on whichever
/// path still works.
pub(crate) fn incomplete_ipi(vcpu: &Vcpu, census: &mut Census) -> Flow {
    let control = vcpu.primary_control();
    let exit = IncompleteIpiExit::from_exit_info(control.exit_info_1, control.exit_info_2);
    census.incomplete_ipi(exit.reported());
    trace!(
        "exits: an interrupt the hardware delivers stopped: {:?} (identifier {}), icr {:#018x}, \
         index {:#x}",
        exit.cause(),
        exit.reported(),
        exit.icr(),
        exit.index()
    );
    if let Err(error) = vlapic::avic_incomplete_ipi(exit) {
        error!("exits: an incomplete IPI could not be completed: {error}");
    }
    Flow::Resume
}

/// Answers an access to a controller register the hardware does not
/// accelerate.
///
/// Three classes, and [`avic::unaccelerated`] is what tells them apart. A trap
/// is an access the hardware completed before it exited: the guest is past it,
/// the value is in the register page, and what is owed is the bookkeeping the
/// register asks for beyond the store — the logical table an LDR write moves,
/// the acknowledgement a level EOI owes real hardware, the timer a count write
/// starts. A fault is an access the hardware never performed: the guest is
/// still at the instruction, and what is owed is the access itself. Which door
/// the guest reached the register through decides where that access is
/// performed, because the exit reports the same offset either way and only one
/// of the two faces put anything on the memory bus.
pub(crate) fn unaccelerated_access(
    vcpu: &mut Vcpu,
    partition: &Partition,
    interrupts: &mut Pending,
    census: &mut Census,
) -> Flow {
    let control = vcpu.primary_control();
    let exit = UnacceleratedAccessExit::from_exit_info(control.exit_info_1, control.exit_info_2);
    census.noaccel(exit.offset());
    trace!(
        "exits: the guest touched a controller register the hardware does not accelerate: \
         offset {:#x}, {}",
        exit.offset(),
        if exit.is_write() { "write" } else { "read" }
    );
    let access = Register::at(u64::from(exit.offset())).map_or(Access::Fault, |register| {
        avic::access(register, exit.is_write(), extended_lvt_traps())
    });
    match avic::unaccelerated(avic::face(vcpu), access) {
        Unaccelerated::Bookkeeping => {
            if let Err(error) = vlapic::avic_unaccelerated_trap(exit) {
                error!(
                    "exits: the bookkeeping for an unaccelerated access at {:#x} failed: {error}",
                    exit.offset()
                );
            }
            Flow::Resume
        }
        Unaccelerated::Registers => {
            if let Err(error) = vlapic::avic_unaccelerated_refused(exit) {
                error!("exits: an access the hardware refused could not be answered: {error}");
            }
            Flow::Resume
        }
        Unaccelerated::Memory => emulate(vcpu, partition, interrupts, exit),
    }
}

/// Performs an access the hardware did not, against the device that answers
/// the register page.
///
/// The instruction is emulated exactly the way a nested fault in the page is
/// answered — decoded, validated against what the exit reported, and
/// performed against the same device, which advances the guest past it or
/// gives it the fault it earned. Nothing here knows which register the
/// access named: the device does, and its answer is the same answer the
/// access would have had without the acceleration.
///
/// Only for an access the guest really made through that page. The provenance
/// check is what requires it: the decoded instruction has to be a move whose
/// operand accounts for the address the exit reported, and a guest reaching its
/// controller through model-specific registers executed neither — see
/// [`avic::Unaccelerated::Registers`].
fn emulate(
    vcpu: &mut Vcpu,
    partition: &Partition,
    interrupts: &mut Pending,
    exit: UnacceleratedAccessExit,
) -> Flow {
    // The access as the hardware would have reported it had the page faulted
    // instead of exiting: final, present, and in the direction the exit
    // names — which is all the emulator's provenance check asks of it.
    let cause = NestedPageFault::new()
        .with_present(true)
        .with_write(exit.is_write())
        .with_final_address(true);
    let gpa = PhysAddr::new(vlapic::apic_page().as_u64() + u64::from(exit.offset()));
    let Some(region) = partition.region(gpa) else {
        // The register page is a region of the guest whether or not the nested
        // tables trap it, so an address inside it that is in no region means the
        // guest was entered before its own memory was described, and resuming
        // would exit here for ever.
        error!(
            "exits: no region of the guest holds the unaccelerated access at offset {:#x}",
            exit.offset()
        );
        return Flow::Leave;
    };
    let performed = partition.dispatch(vcpu, region.tag, gpa, cause, None);
    if let Ok(outcome) = &performed {
        crate::instruction::performed(vcpu, outcome);
    }
    match performed {
        Ok(Outcome::Stepped | Outcome::Repeating) => Flow::Resume,
        Ok(Outcome::DebugTrap { .. }) => crate::instruction::debug_trap(vcpu, interrupts),
        Ok(Outcome::Faulted(fault)) => npf::raise(vcpu, fault, interrupts),
        Err(error) => npf::unserviceable(vcpu, partition, gpa, error, None, interrupts),
    }
}
