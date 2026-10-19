//! The address spaces the guest loads.
//!
//! Which process a guest is running is its kernel's business, and the one
//! place the host can see it change is the register that holds the page table:
//! every write of `CR3` loads another address space. Once a tool has told the
//! host where the kernel keeps its processes ([`ntos::initialize`]) and asked
//! it to follow them ([`ntos::track`]), the host intercepts those writes — at
//! the level the tool ran at, and no other — and this is where each is
//! performed and shown to [`ntos`]. Until then, and after [`ntos::untrack`],
//! none is intercepted: [`arm`] says so at every entry.
//!
//! # Performing the write
//!
//! An intercepted write has not happened, so it is done here as the processor
//! would have done it: a value with a bit set above the physical addresses the
//! machine has is a general-protection fault, the translations the guest cached
//! of its old address space are discarded unless the value says to keep them,
//! and the guest is stepped over the instruction.
//!
//! # A guest's guest
//!
//! Where the kernel is the guest's guest, the guest may intercept its writes of
//! `CR3` or ask for the switch by hypercall, and neither reaches this host as
//! anything to perform: it goes to the guest. Both are looked at on their way
//! there ([`reflected`], [`switched`]), and the guest's `VMRUN` is looked at
//! for the address space it enters with ([`entered`]). A write the guest did
//! not ask to be told of is intercepted here for the host's own sake and
//! performed as above, for the guest's guest, which sees nothing of it.
//!
//! Nothing here ever stops the guest: an address space that could not be looked
//! at is a count in [`ntos`], and the guest runs on.

use descriptors::Vector;
use hypercall::{NtosLevel, NtosSource};
use memory::NestedTables;
use nested::Nested;
use ntos::Cpu;
use partition::{Addressing, Partition};
use svm::{CleanBits, Event, ExitCode, exit::MovCr, intercept::TlbControl};
use vcpu::{Flow, Vcpu};
use x86_64::registers::control::Cr4Flags;

use crate::{
    deliver::Deliver,
    instruction::{self, Completion},
};

/// The write intercepted while the guest's address spaces are followed.
pub(crate) const WRITE: ExitCode = ExitCode::write_control_register(3);

/// The bit of a `CR3` value, where process-context identifiers are enabled,
/// that asks for the translations of the address space to be kept.
const KEEP_TRANSLATIONS: u64 = 1 << 63;

/// The widest a physical address is on any processor.
const MAX_PHYSICAL_BITS: u8 = 52;

/// Intercepts the writes of `CR3` of whichever level is followed, and none of
/// the other's, for the entry that is about to happen.
///
/// Every entry says it, because the level followed changes when a tool says so
/// on any processor, and what an entry that changes nothing pays is one load
/// and two comparisons.
pub(crate) fn arm(vcpu: &mut Vcpu, nested: Option<&mut Nested>) {
    let target = ntos::target();
    vcpu.intercept_address_space_loads(target == Some(NtosLevel::Guest));
    if let Some(nested) = nested {
        nested.intercept_address_space_loads(vcpu, target == Some(NtosLevel::Inner));
    }
}

/// Performs a write of `CR3` that was intercepted, and shows the address space
/// to `tracker` where the level `at` is the one followed.
///
/// `running` is the guest's tables for its guest where the guest that exited is
/// that guest, as for every answer that reads the guest's memory.
pub(crate) fn exit(
    vcpu: &mut Vcpu,
    partition: &Partition,
    running: Option<NestedTables>,
    at: NtosLevel,
    tracker: &mut Cpu,
    deliver: &mut impl Deliver,
    completed: Completion,
) -> Flow {
    let register = match operand(vcpu, partition, running) {
        Ok(Some(register)) => register,
        // The instruction changed after the exit; retry its current bytes.
        Ok(None) => return Flow::Resume,
        Err(error) => return instruction::failed(vcpu, error, deliver),
    };
    let addressing = Addressing::from_vcpu(vcpu);
    let value = narrowed(vcpu.gpr(register), addressing.long_mode());
    match load(vcpu, value) {
        Ok(()) => {
            // Through the tables the guest had before the write, which are the
            // ones the structures read are reached through.
            partition.with_running_memory(running, addressing, |guest| {
                tracker.observe(at, &guest, NtosSource::Intercept, value);
            });
            completed.apply(vcpu, deliver);
        }
        Err(fault) => deliver.exception(vcpu, fault, None),
    }
    Flow::Resume
}

/// Shows `tracker` the address space the guest's guest wrote to `CR3`, which
/// the guest asked to be told of and is about to be.
pub(crate) fn reflected(
    vcpu: &Vcpu,
    partition: &Partition,
    running: Option<NestedTables>,
    tracker: &mut Cpu,
) {
    if ntos::target() != Some(NtosLevel::Inner) {
        return;
    }
    let Ok(Some(register)) = operand(vcpu, partition, running) else {
        return;
    };
    let addressing = Addressing::from_vcpu(vcpu);
    let value = narrowed(vcpu.gpr(register), addressing.long_mode());
    partition.with_running_memory(running, addressing, |guest| {
        tracker.observe(NtosLevel::Inner, &guest, NtosSource::Reflected, value);
    });
}

/// Shows `tracker` the hypercall the guest's guest made, which the guest
/// asked to be told of and is about to be.
pub(crate) fn switched(
    vcpu: &Vcpu,
    partition: &Partition,
    running: Option<NestedTables>,
    tracker: &mut Cpu,
) {
    if ntos::target() != Some(NtosLevel::Inner) {
        return;
    }
    let registers = vcpu.registers();
    partition.with_running_memory(running, Addressing::from_vcpu(vcpu), |guest| {
        tracker.hypercall(NtosLevel::Inner, &guest, registers.rcx, registers.rdx);
    });
}

/// Shows `tracker` the address space the guest's guest has been entered with.
pub(crate) fn entered(
    vcpu: &Vcpu,
    partition: &Partition,
    running: Option<NestedTables>,
    tracker: &mut Cpu,
) {
    if ntos::target() != Some(NtosLevel::Inner) {
        return;
    }
    partition.with_running_memory(running, Addressing::from_vcpu(vcpu), |guest| {
        tracker.entered(NtosLevel::Inner, &guest, vcpu.save().cr3);
    });
}

/// Lets `tracker` look again at an address space it could not read the process
/// of, if the level `at` is still in it.
pub(crate) fn retry(
    vcpu: &Vcpu,
    partition: &Partition,
    running: Option<NestedTables>,
    at: NtosLevel,
    tracker: &mut Cpu,
) {
    partition.with_running_memory(running, Addressing::from_vcpu(vcpu), |guest| {
        tracker.retry(at, &guest, vcpu.save().cr3);
    });
}

/// The register an intercepted write of `CR3` moved, out of the exit or out of
/// the instruction where the processor reports none.
fn operand(
    vcpu: &Vcpu,
    partition: &Partition,
    running: Option<NestedTables>,
) -> Result<Option<u8>, emulate::EmulateError> {
    let reported = MovCr::from_bits(vcpu.control().exit_info_1);
    if reported.is_mov() {
        return Ok(Some(reported.register()));
    }
    partition.with_running_memory(running, Addressing::from_vcpu(vcpu), |guest| {
        emulate::address_space_operand(vcpu, guest)
    })
}

/// The value after narrowing the source to the instruction's width.
///
/// A move to a control register is a 32-bit move outside 64-bit code, whatever
/// the register held above that.
fn narrowed(value: u64, long_mode: bool) -> u64 {
    if long_mode {
        value
    } else {
        value & u64::from(u32::MAX)
    }
}

/// Loads `value` as the guest's `CR3`, or answers the fault the processor
/// would have raised for it.
fn load(vcpu: &mut Vcpu, value: u64) -> Result<(), Event> {
    let pcid = Cr4Flags::from_bits_retain(vcpu.save().cr4).contains(Cr4Flags::PCID);
    let keeps = pcid && value & KEEP_TRANSLATIONS != 0;
    // Without identifiers the top bit is an address bit like any other, and the
    // processor refuses it with the rest.
    let loaded = if pcid {
        value & !KEEP_TRANSLATIONS
    } else {
        value
    };
    if reserved(loaded, processor::physical_address_bits()) {
        return Err(Event::exception_with_code(Vector::GENERAL_PROTECTION, 0));
    }
    vcpu.save_mut().cr3 = loaded;
    vcpu.soil(CleanBits::CONTROL_REGISTERS);
    if !keeps {
        // The guest's own translations of its old address space are tagged the
        // same as the new one's. Everything of it that is not global goes.
        let selected = vcpu.selected();
        vcpu.flush_block(selected, TlbControl::FlushGuestNonGlobal);
    }
    Ok(())
}

/// Whether `value` has a bit set above the physical addresses the machine has.
fn reserved(value: u64, physical_bits: u8) -> bool {
    value >> physical_bits.min(MAX_PHYSICAL_BITS) != 0
}

#[cfg(test)]
mod tests {
    //! What the processor would refuse of a value written to `CR3`, and the
    //! width an instruction moves it at.

    use super::{narrowed, reserved};

    #[test]
    fn a_value_with_a_bit_above_the_physical_addresses_is_refused() {
        assert!(!reserved(0x1234_5000, 48));
        assert!(!reserved((1 << 48) - 1, 48));
        assert!(reserved(1 << 48, 48));
        assert!(reserved(1 << 63, 48));
        // Wider than any processor's, whatever this one reports.
        assert!(reserved(1 << 52, 64));
        assert!(!reserved((1 << 52) - 1, 64));
    }

    #[test]
    fn outside_64_bit_code_only_the_low_half_is_moved() {
        assert_eq!(narrowed(0xDEAD_BEEF_0000_1000, false), 0x1000);
        assert_eq!(narrowed(0xDEAD_BEEF_0000_1000, true), 0xDEAD_BEEF_0000_1000);
    }
}
