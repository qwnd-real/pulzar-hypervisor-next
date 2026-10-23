//! The hypervisor interface the guest is shown, where the image shows it one:
//! its registers, and the calls the guest makes for its guests and its guests
//! make for themselves.
//!
//! What the interface is lives in [`tlfs`], and what it changes about running
//! the guest's guests in [`nested::enlightened`]. This is where the exits that
//! reach it are answered.
//!
//! # The guest's calls
//!
//! A `VMMCALL` of the guest that is neither one of this hypervisor's own nor
//! one of the portal's notifications is one of the interface's once the guest
//! has enabled its hypercall page. Of those,
//! the two that flush the nested translations of the guest's guests are
//! answered; any other is answered as a call that does not exist, which is
//! what the interface says of a call it does not offer.
//!
//! # The guest's guests' calls
//!
//! A flush call of a guest's guest that the decision about its exit took to
//! be answered here is answered here: every processor that may hold what it
//! names flushes it, the call returns success, and the guest's guest goes on —
//! or, where the guest holds its guests' translations in use, the guest is
//! told with an exit of its guest it did not otherwise see.

use clock::Kind;
use descriptors::Vector;
use log::{error, trace};
use nested::{Nested, NestedError, reflect::ExitInfo};
use partition::Partition;
use svm::{Event, ExitCode, permissions::MsrAccess};
use tlfs::{
    cpuid::Machine,
    enlightenments::{EXIT_CODE, TRAP_AFTER_FLUSH},
    flush::guest_physical_flush,
    hypercall::{self, Code, Input, Status},
    registers::{HYPERCALL_CODE, PageRegister, Register, TSC_EMULATION_IDLE},
};
use vcpu::{AuxiliarySlot, Flow, Vcpu};
use vlapic::{Synthetic, VlapicError};
use x86_64::registers::{control::Cr0Flags, model_specific::EferFlags};

use crate::{deliver::Deliver, instruction::Completion, msr};

/// What the interface's discovery leaves depend on of this machine.
pub(crate) fn machine() -> Machine {
    Machine {
        processors: cpu::roster()
            .ok()
            .and_then(|roster| u32::try_from(roster.count()).ok())
            .unwrap_or(1),
        physical_bits: processor::physical_address_bits(),
        frequencies: timestamp_hertz().is_some() && timer_hertz().is_some(),
    }
}

/// Answers an access to one of the interface's registers, `register`.
pub(crate) fn register(
    vcpu: &mut Vcpu,
    partition: &Partition,
    nested: &mut Nested,
    register: Register,
    deliver: &mut impl Deliver,
    completed: Completion,
) -> Flow {
    let Some(enlightened) = nested.enlightened_mut() else {
        return msr::refuse(vcpu, deliver);
    };
    let interface = enlightened.shared().interface();
    let answered = match MsrAccess::from_exit_info(vcpu.control().exit_info_1) {
        MsrAccess::Read => match register {
            Register::GuestOsId => Ok(Some(interface.guest_os_id())),
            Register::Hypercall => Ok(Some(interface.hypercall_page().into_bits())),
            Register::VpIndex => Ok(u64::try_from(enlightened.index()).ok()),
            Register::TscFrequency => Ok(timestamp_hertz()),
            Register::ApicFrequency => Ok(timer_hertz()),
            Register::EndOfInterrupt => vlapic::read_synthetic(Synthetic::EndOfInterrupt).map(Some),
            Register::InterruptCommand => vlapic::read_synthetic(Synthetic::Command).map(Some),
            Register::TaskPriority => vlapic::read_synthetic(Synthetic::TaskPriority).map(Some),
            Register::VpAssistPage => Ok(Some(enlightened.assist_page().into_bits())),
            Register::TscInvariantControl => Ok(Some(interface.tsc_invariant())),
            Register::ReenlightenmentControl => Ok(Some(interface.reenlightenment())),
            Register::TscEmulationControl => Ok(Some(interface.tsc_emulation())),
            Register::TscEmulationStatus => Ok(Some(TSC_EMULATION_IDLE)),
        }
        .map(|value| {
            value.map(|value| {
                vcpu.save_mut().rax = value & u64::from(u32::MAX);
                vcpu.registers_mut().rdx = value >> u32::BITS;
            })
        }),
        MsrAccess::Write => {
            let value =
                (vcpu.registers().rdx << u32::BITS) | (vcpu.save().rax & u64::from(u32::MAX));
            match register {
                Register::GuestOsId => {
                    interface.set_guest_os_id(value);
                    Ok(Some(()))
                }
                Register::Hypercall => Ok(interface
                    .write_hypercall_page(value, |page| fill(partition, page))
                    .then_some(())),
                Register::VpAssistPage => {
                    // The page's first doubleword is the end-of-interrupt
                    // assist, whose bit says an interrupt needs no
                    // acknowledgement; nothing here ever sets it, so a page
                    // reused with it set would have the guest skip one.
                    let page = PageRegister::from_bits(value);
                    if !page.enabled() || clear_assist(partition, page.address()) {
                        enlightened.set_assist_page(value);
                        Ok(Some(()))
                    } else {
                        Ok(None)
                    }
                }
                Register::TscInvariantControl => {
                    Ok(interface.set_tsc_invariant(value).then_some(()))
                }
                Register::ReenlightenmentControl => {
                    Ok(interface.set_reenlightenment(value).then_some(()))
                }
                Register::TscEmulationControl => {
                    Ok(interface.set_tsc_emulation(value).then_some(()))
                }
                // Clearing what never was set is all a write may do.
                Register::TscEmulationStatus => Ok((value == TSC_EMULATION_IDLE).then_some(())),
                Register::EndOfInterrupt => {
                    vlapic::write_synthetic(Synthetic::EndOfInterrupt, value).map(Some)
                }
                Register::InterruptCommand => {
                    vlapic::write_synthetic(Synthetic::Command, value).map(Some)
                }
                Register::TaskPriority => {
                    vlapic::write_synthetic(Synthetic::TaskPriority, value).map(Some)
                }
                Register::VpIndex | Register::TscFrequency | Register::ApicFrequency => Ok(None),
            }
        }
    };
    match answered {
        Ok(Some(())) => {
            completed.apply(vcpu, deliver);
            Flow::Resume
        }
        Ok(None) | Err(VlapicError::Fault) => {
            trace!("exits: refusing the guest's access to interface register {register:?}");
            msr::refuse(vcpu, deliver)
        }
        Err(error) => {
            error!("exits: the guest's controller could not answer for {register:?}: {error}");
            Flow::Leave
        }
    }
}

/// Answers a `VMMCALL` of the guest's that is a call of the interface's, or
/// says that it is not one: the guest has not enabled its hypercall page.
pub(crate) fn hypercall(
    vcpu: &mut Vcpu,
    partition: &Partition,
    nested: &mut Nested,
    deliver: &mut impl Deliver,
    completed: Completion,
) -> Option<Flow> {
    if !nested
        .enlightened()?
        .shared()
        .interface()
        .hypercalls_enabled()
    {
        return None;
    }
    let save = vcpu.save();
    let protected = Cr0Flags::from_bits_retain(save.cr0).contains(Cr0Flags::PROTECTED_MODE_ENABLE);
    if save.cpl != 0 || !protected {
        deliver.exception(vcpu, Event::exception(Vector::INVALID_OPCODE), None);
        return Some(Flow::Resume);
    }
    let long = save.efer & EferFlags::LONG_MODE_ACTIVE.bits() != 0 && save.cs.attributes.long();
    let registers = vcpu.registers();
    let (control, first, second) = if long {
        (registers.rcx, registers.rdx, registers.r8)
    } else {
        (
            joined(registers.rdx, save.rax),
            joined(registers.rbx, registers.rcx),
            joined(registers.rdi, registers.rsi),
        )
    };
    let input = Input::from_bits(control);
    let code = Code::of(input);
    let result = if code == Code::FLUSH_GUEST_PHYSICAL_ADDRESS_SPACE
        || code == Code::FLUSH_GUEST_PHYSICAL_ADDRESS_LIST
    {
        match flush_guest_physical(partition, nested, input, (first, second)) {
            Ok(result) => result,
            Err(error) => {
                error!(
                    "exits: the guest's flush of its guests' nested translations failed: {error}"
                );
                return Some(Flow::Leave);
            }
        }
    } else {
        trace!(
            "exits: the guest made call {:#x}, which is not offered",
            input.code()
        );
        hypercall::result(Status::InvalidHypercallCode, 0)
    };
    if long {
        vcpu.save_mut().rax = result;
    } else {
        vcpu.save_mut().rax = result & u64::from(u32::MAX);
        vcpu.registers_mut().rdx = result >> u32::BITS;
    }
    completed.apply(vcpu, deliver);
    Some(Flow::Resume)
}

/// Answers the flush call of the guest's guest in `slot` the decision about
/// its exit took to be answered here, with the instruction already found to
/// complete as `completed` says.
pub(crate) fn flushed(
    vcpu: &mut Vcpu,
    partition: &Partition,
    nested: &mut Nested,
    slot: AuxiliarySlot,
    deliver: &mut impl Deliver,
    completed: Completion,
) -> Flow {
    let answered = nested.flush_claimed(partition, slot).and_then(|claimed| {
        vcpu.save_mut().rax = claimed.result();
        completed.apply(vcpu, deliver);
        if !nested.translations_held(partition, slot)? {
            return Ok(());
        }
        // The guest's guest is past its call and has its answer, and the
        // guest is told after it as of an exit of its guest's.
        let exit = ExitInfo::synthesized(
            ExitCode::from_bits(EXIT_CODE),
            TRAP_AFTER_FLUSH,
            0,
            Event::none(),
        );
        nested.reflect(vcpu, partition, slot, exit)
    });
    match answered {
        Ok(()) => Flow::Resume,
        Err(error) => {
            error!("exits: the guest's guest's flush could not be answered: {error}");
            Flow::Leave
        }
    }
}

/// Answers the guest's call `input` to flush the nested translations of its
/// guests, whose two input registers are `registers`, with its result value.
///
/// # Errors
///
/// [`NestedError`] if the guest's memory could not be reached, or a processor
/// did not leave the guest.
fn flush_guest_physical(
    partition: &Partition,
    nested: &mut Nested,
    input: Input,
    (first, second): (u64, u64),
) -> Result<u64, NestedError> {
    let code = Code::of(input);
    if let Err(status) = hypercall::judge(code, input) {
        return Ok(hypercall::result(status, 0));
    }
    let mut words = [first, second];
    if !input.fast() {
        let listed = u64::from(input.rep_count()) * ELEMENT_BYTES;
        if let Err(status) = hypercall::placed(first, HEADER_BYTES as u64 + listed) {
            return Ok(hypercall::result(status, 0));
        }
        let mut header = [0; HEADER_BYTES];
        Nested::read_guest(partition, first, &mut header)?;
        let (space, flags) = header.split_at(size_of::<u64>());
        words = [quadword(space), quadword(flags)];
    }
    let flush = match guest_physical_flush(input, &words) {
        Ok(flush) => flush,
        Err(status) => return Ok(hypercall::result(status, 0)),
    };
    nested.flush_guest_physical(partition, flush.address_space)?;
    Ok(hypercall::result(Status::Success, flush.reps))
}

/// Writes the hypercall page's code into the guest's page at `page`,
/// answering whether the page is one the guest may have written it to.
fn fill(partition: &Partition, page: u64) -> bool {
    Nested::write_guest(partition, page, &HYPERCALL_CODE).unwrap_or_else(|error| {
        error!("exits: the guest's hypercall page at {page:#x} could not be written: {error}");
        false
    })
}

/// Clears the end-of-interrupt assist of the guest's processor assist page
/// at `page`, answering whether the page is one the guest may write.
fn clear_assist(partition: &Partition, page: u64) -> bool {
    Nested::write_guest(partition, page, &[0; 4]).unwrap_or_else(|error| {
        error!(
            "exits: the guest's processor assist page at {page:#x} could not be written: {error}"
        );
        false
    })
}

/// The timestamp counter's frequency, where the clock counts by it.
fn timestamp_hertz() -> Option<u64> {
    clock::source()
        .filter(|source| source.kind() == Kind::Tsc)
        .map(|source| source.frequency().hz())
}

/// This processor's local timer's frequency before division, where it was
/// measured.
fn timer_hertz() -> Option<u64> {
    vlapic::timer_frequency().ok().filter(|&hertz| hertz != 0)
}

/// A 64-bit value carried in two registers' low halves, `high` above `low`.
const fn joined(high: u64, low: u64) -> u64 {
    (high << u32::BITS) | (low & LOW_HALF)
}

/// The little-endian quadword in `bytes`, which is eight long.
fn quadword(bytes: &[u8]) -> u64 {
    let mut quad = [0; 8];
    quad.copy_from_slice(bytes);
    u64::from_le_bytes(quad)
}

/// The low half of a register.
const LOW_HALF: u64 = (1 << u32::BITS) - 1;

/// Bytes of a nested flush's fixed input: the root and the flags.
const HEADER_BYTES: usize = 16;

/// Bytes of one element of a nested flush's list.
const ELEMENT_BYTES: u64 = 8;

#[cfg(test)]
mod tests {
    //! Joining the halves of a 32-bit caller's registers.

    use super::joined;

    #[test]
    fn a_32_bit_value_pair_is_high_over_low_halves() {
        assert_eq!(joined(0x1234, 0xFFFF_FFFF_ABCD), 0x1234_FFFF_ABCD);
        assert_eq!(joined(0, u64::MAX), 0xFFFF_FFFF);
    }
}
