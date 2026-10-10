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
@@@@
    /// Performs the guest's `VMRUN` of the control block at `address`, the
    /// guest resuming at `next_rip` once its guest exits to it and being past
    /// the firmware's hand-over where `handed` says so.
    ///
    /// # Errors
    ///
    /// [`NestedError`] if the guest's memory could not be reached for a reason
    /// other than what the guest named not being ordinary memory, or the block
    /// its guest runs with could not be selected.
    pub(crate) fn vmrun(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        address: u64,
        next_rip: u64,
        handed: bool,
    ) -> Result<Performed, NestedError> {
@@@@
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
@@@@
        match self.judged(vcpu, partition, block, handed)? {
            Ok(accepted) => {
                self.run(vcpu, partition, &accepted, address, next_rip)?;
                Ok(Performed::Entered)
            }
            Err(refusal) => {
                trace!("nested: the guest's VMRUN of {block:#x} is refused: {refusal}");
                self.invalid(vcpu, partition, block)?;
                Ok(Performed::Completed)
            }
        }
    }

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
@@@@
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
@@@@
        let paging = Cr0Flags::from_bits_retain(vcpu.primary_save().cr0).contains(Cr0Flags::PAGING);
        let judged = validate::validate(&control, &save, paging, self.view.features(), self.limits)
            .and_then(|()| validate::supported(&control));
        if let Err(refusal) = judged {
            return Ok(Err(refusal));
        }
        if let Some(table) = validate::pdpt(&control, &save) {
            let mut entries = [0; PDPT_BYTES];
            read(partition, table, &mut entries)?;
            let entries = core::array::from_fn(|index| {
                let mut entry = [0; 8];
                entry.copy_from_slice(&entries[index * 8..index * 8 + 8]);
                u64::from_le_bytes(entry)
            });
            if let Some(invalid) = vcpu::pdpes(entries, self.limits.physical_bits) {
                return Ok(Err(invalid.into()));
            }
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

    /// Enters the guest's guest `accepted` describes: builds the block it runs
    /// with out of the guest's, and makes it the one the processor runs next.
    ///
    /// The guest's `VMRUN` is not complete until its guest exits to it, so
    /// what it resumes with then — the block's address, as named in its
    /// accumulator, and the instruction after its `VMRUN` — is kept, with
    /// whether the guest could be interrupted, which is what decides whether
    /// an interrupt of its own may end its guest's run.
    fn run(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        accepted: &Accepted,
        address: u64,
        next_rip: u64,
    ) -> Result<(), NestedError> {
        let slot = accepted.slot;
        let maps = self.maps(partition, slot, &accepted.control)?;
        let guest = vcpu.primary_save();
        let context = Context {
            tsc_offset: vcpu.primary_control().tsc_offset,
            pat: guest.g_pat,
            spec_ctrl: guest.spec_ctrl,
            nested_cr3: partition.nested_cr3(),
            asid: accepted.asid,
            maps,
            invlpgb: self.invlpgb,
            tlbsync: self.view.features().contains(SvmFeatures::INVLPGB_TLBSYNC),
            clear_rap: self.clear_rap,
        };
        let interruptible = RFlags::from_bits_retain(guest.rflags).contains(RFlags::INTERRUPT_FLAG);
        let block = self.slots.slot(slot).block();
        vcpu.select(block)?;
        let merged = merge::merge(vcpu.block_mut(), &accepted.control, &accepted.save, &context);
        vcpu.soil(merged.soiled);
        vcpu.flush_block(block, merged.flush);
        let held = self.slots.slot_mut(slot);
        held.set_route(merged.route);
        held.begin(accepted.control.event_injection);
        // Spent: the guest has run since its guest last exited to it.
        let own = vcpu.primary_control_mut();
        own.erap_control = own.erap_control.difference(ErapControl::CLEAR_RAP);
        self.host = Host {
            vmcb12: address,
            next_rip,
            interruptible,
        };
        self.level = Level::Inner(slot);
        Ok(())
    }
@@@@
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
@@@@
    /// The slot the guest's guest with the control block at `gpa` is run in,
    /// which holds where the block is from here on — or `None` where `gpa` is
    /// not ordinary memory of the guest's, which takes no slot.
    ///
    /// Looked up again only where the slot's answer can no longer be believed.
    fn located(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        gpa: PhysAddr,
    ) -> Result<Option<(AuxiliarySlot, Vmcb12)>, NestedError> {
@@@@
        let slot = self.slots.take(vcpu, gpa);
        self.slots.slot_mut(slot).hold(vmcb12);
        Ok(Some(vmcb12))
    }
@@@@
        let slot = self.slots.take(vcpu, gpa);
        self.slots.slot_mut(slot).hold(vmcb12);
        Ok(Some((slot, vmcb12)))
    }
@@@@
/// Where in a control block its exit code is.
@@@@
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

/// Where in a control block its exit code is.
