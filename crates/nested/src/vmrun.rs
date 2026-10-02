//! The guest's `VMRUN`.
//!
//! Everything the processor does before a guest's guest runs a single
//! instruction, in its order: the instruction's own faults, the control block
//! found in the guest's memory and read once, and every rule the block has to
//! keep, judged against the machine the guest is shown. What follows is the
//! exit a refused block gets, `VMEXIT_INVALID`, which no guest's guest is
//! entered for — and as yet every block gets it: a block that keeps every rule
//! is refused the same way, because running one is not offered.
//!
//! # What the exit leaves
//!
//! Of the block, its exit code and nothing else. The guest resumes as a
//! hypervisor does after any exit of its guest: after its `VMRUN`, with the
//! block's address in the accumulator, every breakpoint disabled and its global
//! interrupt flag clear. Everything else of its own state is what it was,
//! because the guest's own control block is the host state the exit restores
//! and nothing touched it.

use core::mem::offset_of;

use descriptors::Vector;
use log::trace;
use partition::Partition;
use svm::{CleanBits, ControlArea, Event, ExitCode, SaveArea, Vmcb, control::CONTROL_AREA_BYTES};
use vcpu::{BlockId, Vcpu};
use x86_64::{PhysAddr, registers::control::Cr0Flags};

use crate::{
    Nested, NestedError,
    slot::Vmcb12,
    svm_insn::{Performed, control_block, read, write},
    validate::{self, Refusal},
};

impl Nested {
    /// Performs the guest's `VMRUN` of the control block at `address`, the
    /// guest being past the firmware's hand-over where `handed` says so.
    ///
    /// # Errors
    ///
    /// [`NestedError`] if the guest's memory could not be reached for a reason
    /// other than what the guest named not being ordinary memory.
    pub(crate) fn vmrun(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        address: u64,
        handed: bool,
    ) -> Result<Performed, NestedError> {
        let block = match control_block(address) {
            Ok(block) => block,
            Err(fault) => return Ok(Performed::Raised(fault)),
        };
        // A guest that never said where its own state goes while its guest
        // runs has given the instruction nothing to swap through.
        if self.svm.host_save() == 0 {
            return Ok(Performed::Raised(Event::exception_with_code(
                Vector::GENERAL_PROTECTION,
                0,
            )));
        }
        match self.refusal(vcpu, partition, block, handed)? {
            Some(refusal) => {
                trace!("nested: the guest's VMRUN of {block:#x} is refused: {refusal}");
            }
            None => {
                trace!(
                    "nested: the guest's VMRUN of {block:#x} breaks no rule; its guest is not run"
                );
            }
        }
        self.invalid(vcpu, partition, block)?;
        Ok(Performed::Completed)
    }

    /// The first rule the guest's `VMRUN` of the block at `block` breaks, or
    /// `None` if it breaks none.
    fn refusal(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        block: PhysAddr,
        handed: bool,
    ) -> Result<Option<Refusal>, NestedError> {
        // Before the block is read at all: whatever is in it, nothing is
        // entered for a guest still running on firmware's services.
        if !handed {
            return Ok(Some(Refusal::BeforeHandover));
        }
        let Some(vmcb12) = self.located(vcpu, partition, block)? else {
            return Ok(Some(Refusal::NotMemory));
        };
        // Read once, whole, and judged and used as read: the guest may be
        // writing the block on another of its processors meanwhile, and what
        // is entered has to be exactly what was judged.
        let mut bytes = [0; CONTROL_AREA_BYTES];
        vmcb12.read(self.window, 0, &mut bytes)?;
        let control = ControlArea::from_bytes(&bytes);
        let mut save = SaveArea::zeroed();
        vmcb12.read(self.window, offset_of!(Vmcb, save), save.as_bytes_mut())?;
        let paging = Cr0Flags::from_bits_retain(vcpu.primary_save().cr0).contains(Cr0Flags::PAGING);
        if let Err(refusal) =
            validate::validate(&control, &save, paging, self.view.features(), self.limits)
        {
            return Ok(Some(refusal));
        }
        let Some(table) = validate::pdpt(&control, &save) else {
            return Ok(None);
        };
        let mut entries = [0; PDPT_BYTES];
        read(partition, table, &mut entries)?;
        let entries = core::array::from_fn(|index| {
            let mut entry = [0; 8];
            entry.copy_from_slice(&entries[index * 8..index * 8 + 8]);
            u64::from_le_bytes(entry)
        });
        Ok(vcpu::pdpes(entries, self.limits.physical_bits).map(Refusal::from))
    }

    /// Where the guest's control block at `gpa` is, held from here on by the
    /// slot its guest is run with — or `None` where `gpa` is not ordinary
    /// memory of the guest's, which takes no slot.
    ///
    /// Looked up again only where the slot's answer can no longer be believed.
    fn located(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        gpa: PhysAddr,
    ) -> Result<Option<Vmcb12>, NestedError> {
        let held = self
            .slots
            .holding(gpa)
            .and_then(|slot| self.slots.slot(slot).vmcb12())
            .filter(|held| held.current(partition));
        let vmcb12 = match held {
            Some(held) => held,
            None => match Vmcb12::find(partition, gpa)? {
                Some(found) => found,
                None => return Ok(None),
            },
        };
        let slot = self.slots.take(vcpu, gpa);
        self.slots.slot_mut(slot).hold(vmcb12);
        Ok(Some(vmcb12))
    }

    /// Ends the guest's `VMRUN` of the block at `block` the way a refused
    /// entry ends: with `VMEXIT_INVALID` in the block's exit code and the guest
    /// resuming as a hypervisor does after an exit of its guest.
    ///
    /// The instruction pointer is the caller's to move past the instruction,
    /// as for any instruction that completed.
    fn invalid(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        block: PhysAddr,
    ) -> Result<(), NestedError> {
        // Through the guest's own view of its memory, so that a block it could
        // not have written is not written either.
        write(
            partition,
            block + EXIT_CODE,
            &ExitCode::INVALID.bits().to_le_bytes(),
        )?;
        let save = vcpu.primary_save_mut();
        save.rax = block.as_u64();
        save.dr7 = BREAKPOINTS_DISABLED;
        vcpu.soil_block(BlockId::Primary, CleanBits::DEBUG_REGISTERS);
        self.set_gif(vcpu, false);
        Ok(())
    }
}

/// Where in a control block its exit code is.
const EXIT_CODE: u64 = offset_of!(ControlArea, exit_code) as u64;

/// The debug control register with every breakpoint disabled, which is what
/// an exit leaves a hypervisor with.
const BREAKPOINTS_DISABLED: u64 = 0x400;

/// Bytes in the four page-directory-pointer entries.
const PDPT_BYTES: usize = 32;
