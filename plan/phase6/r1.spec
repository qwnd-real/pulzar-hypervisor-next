<<<OLD
//! Everything the processor does before a guest's guest runs a single
//! instruction, in its order: the instruction's own faults, the control block
//! found in the guest's memory and read once, and every rule the block has to
//! keep, judged against the machine the guest is shown. A block that keeps
//! them all is built into the block its guest runs with, in the slot that
//! holds it, and that block is what the processor enters next.
===
//! Everything the processor does before a guest's guest runs a single
//! instruction, in its order: the instruction's own faults, the control block
//! found in the guest's memory and read once, and every rule the block has to
//! keep, judged against the machine the guest is shown. A block that keeps
//! them all is built into the block its guest runs with, in the slot that
//! holds it, and that block is what the processor enters next.
//!
//! The guest's guest's registers are read straight into that block, and judged
//! there: a group of them the guest's clean field says is unchanged, and that
//! the block still holds as the guest's block had it, is neither read nor
//! judged again ([`crate::merge::registers`]).
>>>
<<<OLD
use svm::{
    CleanBits, ControlArea, Event, ExitCode, SaveArea, Vmcb, control::CONTROL_AREA_BYTES,
    intercept::ErapControl,
};
===
use svm::{
    CleanBits, ControlArea, Event, ExitCode, Vmcb, control::CONTROL_AREA_BYTES,
    intercept::ErapControl,
};
>>>
<<<OLD
    /// The guest's block at `block` as it was read, or the first rule it
    /// breaks.
    fn judged(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        block: PhysAddr,
        handed: bool,
    ) -> Result<Result<Accepted, Refusal>, NestedError> {
        // Before the block is read at all: whatever is in it, nothing is
        // entered for a guest still running on firmware's services.
        if !handed {
            return Ok(Err(Refusal::BeforeHandover));
        }
        let Some((slot, vmcb12)) = self.located(vcpu, partition, block)? else {
            return Ok(Err(Refusal::NotMemory));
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
        let judged = validate::validate(&control, &save, paging, self.view.features(), self.limits)
            .and_then(|()| validate::supported(&control, self.view.features()));
        if let Err(refusal) = judged {
            return Ok(Err(refusal));
        }
        if let Some(table) = validate::pdpt(&control, &save) {
===
    /// The guest's block at `block` as it was read, or the first rule it
    /// breaks.
    ///
    /// The block's registers are loaded into the block of the slot that holds
    /// it, which is the one selected from here on where the block keeps every
    /// rule — and the guest's own, as it was, where it breaks one.
    fn judged(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        block: PhysAddr,
        handed: bool,
    ) -> Result<Result<Accepted, Refusal>, NestedError> {
        // Before the block is read at all: whatever is in it, nothing is
        // entered for a guest still running on firmware's services.
        if !handed {
            return Ok(Err(Refusal::BeforeHandover));
        }
        let Some((slot, vmcb12)) = self.located(vcpu, partition, block)? else {
            return Ok(Err(Refusal::NotMemory));
        };
        // Read once, whole, and judged and used as read: the guest may be
        // writing the block on another of its processors meanwhile, and what
        // is entered has to be exactly what was judged.
        let mut bytes = [0; CONTROL_AREA_BYTES];
        vmcb12.read(self.window, 0, &mut bytes)?;
        let control = ControlArea::from_bytes(&bytes);
        // The registers each read once as well, into the block that runs them,
        // where they are judged: so what is judged is what is entered there
        // too.
        let held = self.slots.slot(slot);
        let reread = held.stale(control.clean);
        vcpu.select(held.block())?;
        let loaded = merge::registers(
            &mut vcpu.block_mut().save,
            &vmcb12.view(self.window)?,
            reread,
            control.nested_paging.enabled(),
        );
        vcpu.soil(loaded);
        let judged = self.judge(vcpu, partition, &control, reread)?;
        if judged.is_err() {
            // What was loaded is nothing a guest's guest ran with, and is not
            // to be taken for what the guest's block held at the next entry.
            self.slots
                .slot_mut(slot)
                .set_registers(CleanBits::empty());
            vcpu.select(BlockId::Primary)?;
        }
        Ok(judged.map(|asid| Accepted {
            slot,
            asid,
            control,
        }))
    }

    /// The identifier the processor tags the guest's guest's translations
    /// with, for the guest's block with `control` and the registers the
    /// selected block was loaded with — or the first rule the two break.
    ///
    /// The rules about the registers alone are judged only where `reread`
    /// names a group that has them: the rest of the registers were judged at
    /// an earlier entry, or are what the processor left at the guest's
    /// guest's last exit.
    fn judge(
        &self,
        vcpu: &Vcpu,
        partition: &Partition,
        control: &ControlArea,
        reread: CleanBits,
    ) -> Result<Result<u32, Refusal>, NestedError> {
        let save = vcpu.save();
        let paging = Cr0Flags::from_bits_retain(vcpu.primary_save().cr0).contains(Cr0Flags::PAGING);
        let judged = validate::validate(
            control,
            save,
            paging,
            self.view.features(),
            self.limits,
            reread.intersects(validate::RULED),
        )
        .and_then(|()| validate::supported(control, self.view.features()));
        if let Err(refusal) = judged {
            return Ok(Err(refusal));
        }
        if let Some(table) = validate::pdpt(control, save) {
>>>
<<<OLD
        // The register is the guest's own whichever level runs: neither entry
        // swaps it, and the processor checks it at its guest's entry as it is.
        // A machine refusing the read has no shadow stacks to enable.
        if let Some(invalid) = vcpu::user_shadow_stack(&save, || probe::read(U_CET).unwrap_or(0)) {
            return Ok(Err(invalid.into()));
        }
        // Inside the block the guest was told of, which the rules above
        // already hold the identifier to.
        let Some(asid) = self.asids.translated(control.asid) else {
            return Ok(Err(Refusal::Invalid(Invalid::AsidTooLarge {
                asid: control.asid,
                limit: self.asids.advertised(),
            })));
        };
        Ok(Ok(Accepted {
            slot,
            asid,
            control,
            save,
        }))
    }
===
        // The register is the guest's own whichever level runs: neither entry
        // swaps it, and the processor checks it at its guest's entry as it is.
        // A machine refusing the read has no shadow stacks to enable.
        if let Some(invalid) = vcpu::user_shadow_stack(save, || probe::read(U_CET).unwrap_or(0)) {
            return Ok(Err(invalid.into()));
        }
        // Inside the block the guest was told of, which the rules above
        // already hold the identifier to.
        Ok(self
            .asids
            .translated(control.asid)
            .ok_or(Refusal::Invalid(Invalid::AsidTooLarge {
                asid: control.asid,
                limit: self.asids.advertised(),
            })))
    }
>>>
<<<OLD
    /// Enters the guest's guest `accepted` describes: builds the block it runs
    /// with out of the guest's, and makes it the one the processor runs next.
===
    /// Enters the guest's guest `accepted` describes, whose registers the
    /// selected block was loaded with: builds the rest of that block out of the
    /// guest's, and makes it the one the processor runs next.
>>>
<<<OLD
        // With nested paging of the guest's, its guest runs on the tree
        // composed from the guest's tables, with a page-attribute table of its
        // own; without, on the guest's memory, with the guest's.
        let (nested_cr3, pat) = match self.paging(vcpu, partition, slot, &accepted.control)? {
            Some(paging) => (
                partition
                    .composing()
                    .and_then(|composing| composing.root_address(paging.root))
                    .ok_or(NestedError::Uncomposed)?,
                accepted.save.g_pat,
            ),
            None => (partition.nested_cr3(), vcpu.primary_save().g_pat),
        };
===
        // With nested paging of the guest's, its guest runs on the tree
        // composed from the guest's tables, with a page-attribute table of its
        // own, loaded with its registers; without, on the guest's memory, with
        // the guest's.
        let (nested_cr3, pat) = match self.paging(vcpu, partition, slot, &accepted.control)? {
            Some(paging) => (
                partition
                    .composing()
                    .and_then(|composing| composing.root_address(paging.root))
                    .ok_or(NestedError::Uncomposed)?,
                vcpu.save().g_pat,
            ),
            None => (partition.nested_cr3(), vcpu.primary_save().g_pat),
        };
>>>
<<<OLD
        let block = self.slots.slot(slot).block();
        vcpu.select(block)?;
        let merged = merge::merge(
            vcpu.block_mut(),
            &accepted.control,
            &accepted.save,
            &context,
        );
===
        let block = self.slots.slot(slot).block();
        let merged = merge::merge(vcpu.block_mut(), &accepted.control, &context);
>>>
<<<OLD
        let held = self.slots.slot_mut(slot);
        held.set_route(merged.route);
===
        let held = self.slots.slot_mut(slot);
        held.set_registers(merge::REGISTERS);
        held.set_route(merged.route);
>>>
<<<OLD
/// A control block of the guest's that keeps every rule, as it was read, and
/// what it is run with.
struct Accepted {
    /// The slot its guest is run in.
    slot: AuxiliarySlot,
    /// The processor's identifier for the one the block names.
    asid: u32,
    /// The block's control area.
    control: ControlArea,
    /// The block's state-save area.
    save: SaveArea,
}
===
/// A control block of the guest's that keeps every rule, as it was read, and
/// what it is run with.
struct Accepted {
    /// The slot its guest is run in.
    slot: AuxiliarySlot,
    /// The processor's identifier for the one the block names.
    asid: u32,
    /// The block's control area.
    control: ControlArea,
}
>>>
