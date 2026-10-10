<<<OLD
/// A vector as a dump carries one, which is [`ABSENT`] where there is none.
===
/// Writes what the calling processor holds for its guest's guests into the
/// buffer the caller named.
///
/// `nested` is that processor's share of them, where the guest may run guests
/// at all; where it may not, only the header is written, naming no section.
/// What is read is read before the guest's memory is reached, as for every
/// dump.
fn nested_dump(
    vcpu: &Vcpu,
    partition: &Partition,
    tables: Option<NestedTables>,
    nested: Option<&Nested>,
    request: Request,
) -> Status {
    let mut dump = NestedDump::zeroed();
    let mut present = NestedPresent::empty();
    if let Some(nested) = nested {
        dump.guest = nested_guest(vcpu, partition, nested);
        present |= NestedPresent::GUEST;
        // Only where the caller is the guest's guest: the guest's own call is
        // made with no guest of its running here, and no slot or block is the
        // one it runs in.
        if let Some(slot) = nested.inner() {
            dump.slot = nested_slot(partition, nested, slot);
            present |= NestedPresent::SLOT;
            if vcpu.selected() == nested.slot(slot).block() {
                dump.block = nested_block(vcpu.control());
                present |= NestedPresent::BLOCK;
            }
        }
        let counts = nested.counts();
        dump.counts = nested_counts(counts);
        dump.codes = counts.codes;
        present |= NestedPresent::COUNTS;
    }
    let header = header::<NestedDump>(vcpu, present);
    copy_out(
        vcpu,
        partition,
        tables,
        request,
        size_of::<NestedDump>(),
        |buffer| {
            for (flag, offset, bytes) in [
                (
                    NestedPresent::GUEST,
                    offset_of!(NestedDump, guest),
                    dump.guest.wire(),
                ),
                (
                    NestedPresent::SLOT,
                    offset_of!(NestedDump, slot),
                    dump.slot.wire(),
                ),
                (
                    NestedPresent::BLOCK,
                    offset_of!(NestedDump, block),
                    dump.block.wire(),
                ),
                (
                    NestedPresent::COUNTS,
                    offset_of!(NestedDump, counts),
                    dump.counts.wire(),
                ),
                (
                    NestedPresent::COUNTS,
                    offset_of!(NestedDump, codes),
                    dump.codes.wire(),
                ),
            ] {
                if present.contains(flag) {
                    buffer.section(offset, bytes)?;
                }
            }
            buffer.section(offset_of!(NestedDump, header), header.wire())
        },
    )
}

/// The guest's own state as a hypervisor on this processor.
fn nested_guest(vcpu: &Vcpu, partition: &Partition, nested: &Nested) -> NestedGuest {
    let svm = nested.svm();
    let mut flags = GuestFlags::empty();
    flags.set(GuestFlags::SVME, svm.enabled());
    flags.set(GuestFlags::GIF, svm.gif());
    flags.set(GuestFlags::COMPOSER, partition.composing().is_some());
    flags.set(GuestFlags::INNER, nested.inner().is_some());
    let own = vcpu.primary_control();
    let block = partition.l2_asids();
    NestedGuest {
        flags,
        host_save: svm.host_save(),
        nested_cr3: own.nested_cr3,
        asid: own.asid,
        asid_base: block.map_or(UNKNOWN, |block| block.base()),
        asid_count: block.map_or(UNKNOWN, |block| block.count()),
        asids_advertised: nested.asids().advertised(),
    }
}

/// What this hypervisor keeps for the guest's guest running in `slot`.
fn nested_slot(partition: &Partition, nested: &Nested, slot: AuxiliarySlot) -> NestedSlot {
    let held = nested.slot(slot);
    let paging = held.paging();
    let composed = paging
        .zip(partition.composing())
        .and_then(|(paging, composing)| composing.root_address(paging.root));
    let mut flags = SlotFlags::empty();
    for (holds, flag) in [
        (held.vmcb12().is_some(), SlotFlags::HELD),
        (paging.is_some(), SlotFlags::NESTED_PAGING),
        (
            paging.is_some_and(|paging| paging.tables.nxe),
            SlotFlags::NXE,
        ),
        (composed.is_some(), SlotFlags::COMPOSED),
        (held.asid12().is_some(), SlotFlags::ASID12),
        (held.svme(), SlotFlags::SVME),
        (held.gif(), SlotFlags::GIF),
        (held.parked(), SlotFlags::PARKED),
        (held.injected().is_some(), SlotFlags::INJECTED),
        (held.has_interrupted(), SlotFlags::INTERRUPTED),
    ] {
        flags.set(flag, holds);
    }
    NestedSlot {
        flags,
        vmcb12: held.vmcb12().map_or(0, |vmcb12| vmcb12.gpa().as_u64()),
        guest_nested_cr3: paging.map_or(0, |paging| paging.tables.root),
        composed_root: address(composed),
        msrpm12: held.msrpm12().as_u64(),
        reflect: held.route().reflected().words(),
        decide: held.route().decided().words(),
        index: slot as u32,
        format: paging.map_or(UNKNOWN, |paging| format(paging.tables.format).word()),
        asid12: held.asid12().unwrap_or(0),
        physical_bits: paging.map_or(0, |paging| u32::from(paging.tables.physical_bits)),
    }
}

/// The block the processor runs the guest's guest with, as `control` holds it.
fn nested_block(control: &ControlArea) -> NestedBlock {
    NestedBlock {
        intercepts: control.intercept_bitmap().words(),
        nested_cr3: control.nested_cr3,
        nested_paging: control.nested_paging.into_bits(),
        interrupt_control: control.interrupt_control.into_bits(),
        virtualization_control: control.virtualization_control.into_bits(),
        msr_permissions: control.msr_permissions,
        io_permissions: control.io_permissions,
        asid: control.asid,
        tlb_control: u32::from(control.tlb_control.into_bits()),
    }
}

/// What this processor has counted of its guest's guests' exits.
fn nested_counts(counts: &nested::census::Counts) -> NestedCounts {
    let [reflected, answered, unanswered] = counts.outcomes;
    let [faults_described, faults_handed, faults_served] = counts.faults;
    NestedCounts {
        exits: counts.exits,
        reflected,
        answered,
        unanswered,
        synthesized: counts.synthesized,
        entered: counts.entered,
        refused: counts.refused,
        faults_described,
        faults_handed,
        faults_served,
        flush_points: counts.flush_points,
        page_faults: counts.page_faults,
        others: counts.others,
    }
}

/// The format of a guest's nested tables, as the interface names it.
fn format(format: NptFormat) -> NestedFormat {
    match format {
        NptFormat::Legacy2 { pse: false } => NestedFormat::Legacy,
        NptFormat::Legacy2 { pse: true } => NestedFormat::LegacyLarge,
        NptFormat::Pae3 => NestedFormat::Pae,
        NptFormat::Long4 => NestedFormat::Long4,
        NptFormat::Long5 => NestedFormat::Long5,
    }
}

/// The header of a dump `D` naming the sections in `present`, for the
/// processor this runs on and a caller at the privilege level `vcpu` was at.
///
/// The processor is found by the identifier its own controller answers to,
/// looked up in the roster firmware published; whatever of that cannot be read
/// is [`UNKNOWN`] rather than a processor it is not.
fn header<D: Dump>(vcpu: &Vcpu, present: D::Present) -> DumpHeader<D::Present> {
    let apic_id = apic::local().ok().map(LocalApic::id);
    let roster = cpu::roster().ok();
    let cpu_index = apic_id
        .zip(roster)
        .and_then(|(apic_id, roster)| roster.find(apic_id))
        .map_or(UNKNOWN, |entry| count(entry.index().get()));
    DumpHeader::new::<D>(
        present,
        cpu_index,
        apic_id.map_or(UNKNOWN, cpu::ApicId::get),
        u32::from(vcpu.save().cpl),
        roster.map_or(UNKNOWN, |roster| count(roster.count())),
    )
}

/// A vector as a dump carries one, which is [`ABSENT`] where there is none.
>>>
