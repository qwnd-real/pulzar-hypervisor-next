exec(open('.tmp/phase6/lib_edit.py').read())
V = 'crates/nested/src/vmrun.rs'
edit(V, [(
"""        match self.judged(vcpu, partition, block, handed)? {
            Ok(accepted) => {
                self.run(vcpu, partition, &accepted, address, next_rip)?;
                self.census.vmrun(true);
                Ok(Performed::Entered)
            }
            Err(refusal) => {""",
"""        // Before the block is read at all: whatever is in it, nothing is
        // entered for a guest still running on firmware's services.
        let located = if handed {
            self.located(vcpu, partition, block)?
                .ok_or(Refusal::NotMemory)
        } else {
            Err(Refusal::BeforeHandover)
        };
        let judged = match located {
            Ok((slot, vmcb12)) => {
                // Read once, whole, and judged and used as read: the guest may
                // be writing the block on another of its processors meanwhile,
                // and what is entered has to be exactly what was judged. Kept
                // here and only lent from here on, because every move of it
                // copies a kilobyte.
                let mut bytes = [0; CONTROL_AREA_BYTES];
                vmcb12.read(self.window, 0, &mut bytes)?;
                let mut control = ControlArea::from_bytes(&bytes);
                validate::mask(&mut control, self.view.features());
                let judged = self.judged(vcpu, partition, slot, vmcb12, &control)?;
                if let Ok(asid) = judged {
                    self.run(vcpu, partition, Accepted { slot, asid }, &control, address, next_rip)?;
                }
                judged.map(|_| ())
            }
            Err(refusal) => Err(refusal),
        };
        match judged {
            Ok(()) => {
                self.census.vmrun(true);
                Ok(Performed::Entered)
            }
            Err(refusal) => {"""), (
"""    /// The guest's block at `block` as it was read, or the first rule it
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
        // The registers each read once as well, into the block that runs them,""",
"""    /// The identifier the processor tags the guest's guest's translations
    /// with, for the guest's block `vmcb12` with `control` held in `slot` — or
    /// the first rule the block breaks.
    ///
    /// The block's registers are loaded into the block of the slot, which is
    /// the one selected from here on where the block keeps every rule — and
    /// the guest's own, as it was, where it breaks one.
    fn judged(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        slot: AuxiliarySlot,
        vmcb12: Vmcb12,
        control: &ControlArea,
    ) -> Result<Result<u32, Refusal>, NestedError> {
        // The registers each read once as well, into the block that runs them,"""), (
"""        vcpu.soil(loaded);
        let judged = self.judge(vcpu, partition, &control, reread)?;
        if judged.is_err() {
            // What was loaded is nothing a guest's guest ran with, and is not
            // to be taken for what the guest's block held at the next entry.
            self.slots.slot_mut(slot).set_registers(CleanBits::empty());
            vcpu.select(BlockId::Primary)?;
        }
        Ok(judged.map(|asid| Accepted {
            slot,
            asid,
            control,
        }))
    }""",
"""        vcpu.soil(loaded);
        let judged = self.judge(vcpu, partition, control, reread)?;
        if judged.is_err() {
            // What was loaded is nothing a guest's guest ran with, and is not
            // to be taken for what the guest's block held at the next entry.
            self.slots.slot_mut(slot).set_registers(CleanBits::empty());
            vcpu.select(BlockId::Primary)?;
        }
        Ok(judged)
    }"""), (
"""    /// Enters the guest's guest `accepted` describes, whose registers the
    /// selected block was loaded with: builds the rest of that block out of the
    /// guest's, and makes it the one the processor runs next.""",
"""    /// Enters the guest's guest `accepted` describes, whose block has
    /// `control` and whose registers the selected block was loaded with:
    /// builds the rest of that block out of the guest's, and makes it the one
    /// the processor runs next."""), (
"""        partition: &Partition,
        accepted: &Accepted,
        address: u64,
        next_rip: u64,
    ) -> Result<(), NestedError> {
        let slot = accepted.slot;
        let maps = self.maps(partition, slot, &accepted.control)?;""",
"""        partition: &Partition,
        accepted: Accepted,
        control: &ControlArea,
        address: u64,
        next_rip: u64,
    ) -> Result<(), NestedError> {
        let slot = accepted.slot;
        let maps = self.maps(partition, slot, control)?;"""), (
"""        let (nested_cr3, pat) = match self.paging(vcpu, partition, slot, &accepted.control)? {""",
"""        let (nested_cr3, pat) = match self.paging(vcpu, partition, slot, control)? {"""), (
"""        self.flush_at_entry(partition, slot, &accepted.control)?;
        let virtualized = Virtualized::of(accepted.control.interrupt_control, self.view.features());""",
"""        self.flush_at_entry(partition, slot, control)?;
        let virtualized = Virtualized::of(control.interrupt_control, self.view.features());"""), (
"""        let merged = merge::merge(vcpu.block_mut(), &accepted.control, &context);""",
"""        let merged = merge::merge(vcpu.block_mut(), control, &context);"""), (
"""        let gate = Gate::of(
            accepted
                .control
                .interrupt_control
                .intercept_interrupt_masking(),
            interruptible,
        );""",
"""        let gate = Gate::of(
            control.interrupt_control.intercept_interrupt_masking(),
            interruptible,
        );"""), (
"""        held.begin(
            accepted.control.event_injection,
            gate,
            Intercepted::of(accepted.control.intercept_1),
            virtualized,
        );""",
"""        held.begin(
            control.event_injection,
            gate,
            Intercepted::of(control.intercept_1),
            virtualized,
        );"""), (
"""/// A control block of the guest's that keeps every rule, as it was read, and
/// what it is run with.
struct Accepted {
    /// The slot its guest is run in.
    slot: AuxiliarySlot,
    /// The processor's identifier for the one the block names.
    asid: u32,
    /// The block's control area.
    control: ControlArea,
}""",
"""/// Where a control block of the guest's that keeps every rule is run.
#[derive(Clone, Copy)]
struct Accepted {
    /// The slot its guest is run in.
    slot: AuxiliarySlot,
    /// The processor's identifier for the one the block names.
    asid: u32,
}""")])

D = 'crates/nested/src/validate.rs'
s = open(D, encoding='utf-8').read()
head, tests = s.split("#[cfg(test)]", 1)
import re
tests = re.sub(r"validate\(\s*&vmcb\.control,\s*&vmcb\.save,\s*(true|false),\s*(SvmFeatures::\w+\(\)|SvmFeatures::\w+),\s*LIMITS,\s*(true|false),?\s*\)",
               r"judged(&vmcb, \1, \2, \3)", tests)
s = head + "#[cfg(test)]" + tests
open(D, 'w', encoding='utf-8', newline='').write(s)
edit(D, [(
"""/// The first rule the control block with `control` and `save` breaks, judged
/// against `limits` for a guest that was told of `features` and runs with
/// paging on where `paging` says so.
///""",
"""/// The first rule the control block with `control` and `save` breaks, judged
/// against `limits` for a guest that was told of `features` and runs with
/// paging on where `paging` says so.
///
/// `control` is judged as [`mask`] leaves it: the enables of features the
/// guest was not told of cleared, as the processor of the machine it is shown
/// would ignore them.
///"""), (
"""    let control = masked(control, features);
    let invalid = if registers {
        vcpu::check(&control, save, limits)
    } else {
        vcpu::controls(&control, save, limits)
    };""",
"""    let invalid = if registers {
        vcpu::check(control, save, limits)
    } else {
        vcpu::controls(control, save, limits)
    };"""), (
"""/// `control` with the enable bits of features the guest was not told of
/// cleared, as a processor without them ignores them.
fn masked(control: &ControlArea, features: SvmFeatures) -> ControlArea {
    let mut masked = *control;
    let mut interrupts = control
        .interrupt_control
        .with_avic_enable(false)
        .with_x2avic_enable(false);
    if !features.contains(SvmFeatures::VNMI) {
        interrupts = interrupts.with_virtual_nmi_enable(false);
    }
    if !features.contains(SvmFeatures::VGIF) {
        interrupts = interrupts.with_virtual_gif_enable(false);
    }
    masked.interrupt_control = interrupts;
    masked
}""",
"""/// Clears in `control` the enable bits of features the guest was not told of,
/// of all it was told of `features`, as a processor without them ignores them.
///
/// In place, and before anything else reads the block: nothing that follows
/// owes such a feature anything either.
pub fn mask(control: &mut ControlArea, features: SvmFeatures) {
    let mut interrupts = control
        .interrupt_control
        .with_avic_enable(false)
        .with_x2avic_enable(false);
    if !features.contains(SvmFeatures::VNMI) {
        interrupts = interrupts.with_virtual_nmi_enable(false);
    }
    if !features.contains(SvmFeatures::VGIF) {
        interrupts = interrupts.with_virtual_gif_enable(false);
    }
    control.interrupt_control = interrupts;
}"""), (
"""    /// What `validate` says of `vmcb` for a paging guest told of nothing.
    fn verdict(vmcb: &Vmcb) -> Result<(), Refusal> {
        validate(
            &vmcb.control,
            &vmcb.save,
            true,
            SvmFeatures::empty(),
            LIMITS,
            true,
        )
    }""",
"""    /// What `validate` says of `vmcb` for a paging guest told of nothing.
    fn verdict(vmcb: &Vmcb) -> Result<(), Refusal> {
        judged(vmcb, true, SvmFeatures::empty(), true)
    }

    /// What `validate` says of `vmcb`, masked for a guest told of `features`,
    /// running with paging where `paging` says so and judged on its registers
    /// where `registers` does.
    fn judged(
        vmcb: &Vmcb,
        paging: bool,
        features: SvmFeatures,
        registers: bool,
    ) -> Result<(), Refusal> {
        let mut control = vmcb.control;
        mask(&mut control, features);
        validate(&control, &vmcb.save, paging, features, LIMITS, registers)
    }""")])
