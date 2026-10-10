<<<OLD
//! - the guest's block, read once at the guest's `VMRUN`, for the guest's
//!   guest's own state and for what the guest asked of it;
===
//! - the guest's block, each field read once at the guest's `VMRUN`, for the
//!   guest's guest's own state and for what the guest asked of it;
>>>
<<<OLD
//! # A group at a time
//!
//! Fields are written in the groups the processor's clean field caches them by,
//! and a group is marked for reading again only where something in it changed:
//! a guest entering the same guest with an unchanged block costs the processor
//! nothing it has cached.
===
//! # A group at a time
//!
//! Fields are written in the groups the processor's clean field caches them by,
//! and a group is marked for reading again only where something in it changed:
//! a guest entering the same guest with an unchanged block costs the processor
//! nothing it has cached.
//!
//! The guest's own clean field is honoured the same way for its guest's
//! registers ([`registers`]). Where it says a group is unchanged and the block
//! built from the guest's still holds that group as the guest's block had it at
//! the last entry — or as the processor left it at the last exit, which is
//! what was written back — the group is not read again, and the built block
//! keeps it: what a processor caching the guest's block would do, and all a
//! guest that leaves a bit set over a field it changed is owed. Everything
//! else is read whole at every entry: the control area, whose fields are
//! either cached by no group or are ones this hypervisor composes into
//! something else, and the registers no group caches.
>>>
<<<OLD
use processor::SvmFeatures;
use svm::{
    CleanBits, ControlArea, InterruptState, SaveArea, Segment, Vmcb,
    control::{InterruptControl, NestedPagingControl},
    intercept::{ErapControl, Intercepts1, TlbControl},
};
===
use processor::SvmFeatures;
use svm::{
    CleanBits, ControlArea, InterruptState, SaveArea, Segment, Vmcb, VmcbView,
    control::{InterruptControl, NestedPagingControl},
    intercept::{ErapControl, Intercepts1, TlbControl},
};
>>>
<<<OLD
/// Builds `vmcb02`, the block a guest's guest runs with, out of the guest's
/// block for it — `control` and `save`, as they were read — and `context`.
///
/// `vmcb02` holds whatever it was last built from, so only what differs from
/// that is reported soiled.
pub fn merge(
    vmcb02: &mut Vmcb,
    control: &ControlArea,
    save: &SaveArea,
    context: &Context,
) -> Merged {
===
/// The groups the guest's guest's registers are cached in: every group of the
/// state-save area but nested paging's, whose page-attribute table is not
/// always the guest's guest's own.
pub const REGISTERS: CleanBits = CleanBits::CONTROL_REGISTERS
    .union(CleanBits::DEBUG_REGISTERS)
    .union(CleanBits::DESCRIPTOR_TABLES)
    .union(CleanBits::SEGMENTS)
    .union(CleanBits::FAULT_ADDRESS)
    .union(CleanBits::CONTROL_FLOW);

/// Loads the guest's guest's registers into `vmcb02`, the state-save area of
/// the block it runs with, out of the guest's block `from`: those of every
/// group in `groups`, and every register no group caches — and its own
/// page-attribute table where the guest gives it `nested_paging`. Answers the
/// groups that changed.
///
/// A group left out keeps what `vmcb02` holds. The privilege level is the
/// block's except where the mode decides it, whichever of the two its source
/// is.
pub fn registers(
    vmcb02: &mut SaveArea,
    from: &VmcbView<'_>,
    groups: CleanBits,
    nested_paging: bool,
) -> CleanBits {
    let mut changed = Changed(CleanBits::empty());
    let group = CleanBits::CONTROL_REGISTERS;
    if groups.contains(group) {
        changed.put(group, &mut vmcb02.cr0, from.cr0());
        changed.put(group, &mut vmcb02.cr3, from.cr3());
        changed.put(group, &mut vmcb02.cr4, from.cr4());
        changed.put(group, &mut vmcb02.efer, from.efer());
    }
    let group = CleanBits::DEBUG_REGISTERS;
    if groups.contains(group) {
        changed.put(group, &mut vmcb02.dr6, from.dr6());
        changed.put(group, &mut vmcb02.dr7, from.dr7());
    }
    let group = CleanBits::DESCRIPTOR_TABLES;
    if groups.contains(group) {
        changed.put(group, &mut vmcb02.gdtr, table(from.gdtr()));
        changed.put(group, &mut vmcb02.idtr, table(from.idtr()));
    }
    let group = CleanBits::SEGMENTS;
    let cpl = if groups.contains(group) {
        changed.put(group, &mut vmcb02.es, from.es());
        changed.put(group, &mut vmcb02.cs, from.cs());
        changed.put(group, &mut vmcb02.ss, from.ss());
        changed.put(group, &mut vmcb02.ds, from.ds());
        from.cpl()
    } else {
        vmcb02.cpl
    };
    let group = CleanBits::FAULT_ADDRESS;
    if groups.contains(group) {
        changed.put(group, &mut vmcb02.cr2, from.cr2());
    }
    let group = CleanBits::CONTROL_FLOW;
    if groups.contains(group) {
        changed.put(group, &mut vmcb02.s_cet, from.s_cet());
        changed.put(group, &mut vmcb02.ssp, from.ssp());
        changed.put(group, &mut vmcb02.isst_addr, from.isst_addr());
    }
    if nested_paging {
        changed.put(CleanBits::NESTED_PAGING, &mut vmcb02.g_pat, from.g_pat());
    }
    vmcb02.rip = from.rip();
    vmcb02.rsp = from.rsp();
    vmcb02.rax = from.rax();
    vmcb02.rflags = from.rflags();
    let cpl = privilege(vmcb02.cr0, vmcb02.rflags, cpl);
    changed.put(CleanBits::SEGMENTS, &mut vmcb02.cpl, cpl);
    changed.0
}

/// Builds the rest of `vmcb02`, the block a guest's guest runs with, out of the
/// guest's block for it — `control`, as it was read — and `context`, once its
/// registers are in place.
///
/// `vmcb02` holds whatever it was last built from, so only what differs from
/// that is reported soiled.
pub fn merge(vmcb02: &mut Vmcb, control: &ControlArea, context: &Context) -> Merged {
>>>
<<<OLD
    nested_paging(vmcb02, context, &mut changed);
    registers(&mut vmcb02.save, save, &mut changed);
    uncached(vmcb02, control, save, context);
    Merged {
===
    nested_paging(vmcb02, context, &mut changed);
    uncached(vmcb02, control, context);
    Merged {
>>>
<<<OLD
/// The guest's guest's registers, group by group.
fn registers(vmcb02: &mut SaveArea, save: &SaveArea, changed: &mut Changed) {
    let group = CleanBits::CONTROL_REGISTERS;
    changed.put(group, &mut vmcb02.cr0, save.cr0);
    changed.put(group, &mut vmcb02.cr3, save.cr3);
    changed.put(group, &mut vmcb02.cr4, save.cr4);
    changed.put(group, &mut vmcb02.efer, save.efer);

    let group = CleanBits::DEBUG_REGISTERS;
    changed.put(group, &mut vmcb02.dr6, save.dr6);
    changed.put(group, &mut vmcb02.dr7, save.dr7);

    let group = CleanBits::DESCRIPTOR_TABLES;
    changed.put(group, &mut vmcb02.gdtr, table(save.gdtr));
    changed.put(group, &mut vmcb02.idtr, table(save.idtr));

    let group = CleanBits::SEGMENTS;
    changed.put(group, &mut vmcb02.es, save.es);
    changed.put(group, &mut vmcb02.cs, save.cs);
    changed.put(group, &mut vmcb02.ss, save.ss);
    changed.put(group, &mut vmcb02.ds, save.ds);
    changed.put(group, &mut vmcb02.cpl, privilege(save));

    changed.put(CleanBits::FAULT_ADDRESS, &mut vmcb02.cr2, save.cr2);

    let group = CleanBits::CONTROL_FLOW;
    changed.put(group, &mut vmcb02.s_cet, save.s_cet);
    changed.put(group, &mut vmcb02.ssp, save.ssp);
    changed.put(group, &mut vmcb02.isst_addr, save.isst_addr);
}

/// The fields the processor caches under no group, which it reads afresh at
/// every entry.
///
/// The event the guest is injecting into its guest goes with the address after
/// the instruction that raised it, where that is how it is delivered.
fn uncached(vmcb02: &mut Vmcb, control: &ControlArea, save: &SaveArea, context: &Context) {
===
/// The fields of the control area the processor caches under no group, which
/// it reads afresh at every entry, and the speculation controls.
///
/// The event the guest is injecting into its guest goes with the address after
/// the instruction that raised it, where that is how it is delivered.
fn uncached(vmcb02: &mut Vmcb, control: &ControlArea, context: &Context) {
>>>
<<<OLD
    into.erap_control = if context.clear_rap {
        ErapControl::CLEAR_RAP
    } else {
        ErapControl::empty()
    };
    let into = &mut vmcb02.save;
    into.rip = save.rip;
    into.rsp = save.rsp;
    into.rax = save.rax;
    into.rflags = save.rflags;
    into.spec_ctrl = context.spec_ctrl;
}
===
    into.erap_control = if context.clear_rap {
        ErapControl::CLEAR_RAP
    } else {
        ErapControl::empty()
    };
    vmcb02.save.spec_ctrl = context.spec_ctrl;
}
>>>
<<<OLD
/// The privilege level the guest's guest runs at, which is the block's except
/// where the mode decides it: zero in real mode, three in virtual-8086 mode.
///
/// What the processor would force anyway, applied here so that an exit made
/// before the guest's guest ever ran reports what the processor would have.
fn privilege(save: &SaveArea) -> u8 {
    if !Cr0Flags::from_bits_retain(save.cr0).contains(Cr0Flags::PROTECTED_MODE_ENABLE) {
        REAL_MODE_PRIVILEGE
    } else if RFlags::from_bits_retain(save.rflags).contains(RFlags::VIRTUAL_8086_MODE) {
        VIRTUAL_8086_PRIVILEGE
    } else {
        save.cpl & PRIVILEGE_BITS
    }
}
===
/// The privilege level a guest's guest with `cr0` and `rflags` runs at, which
/// is `cpl` except where the mode decides it: zero in real mode, three in
/// virtual-8086 mode.
///
/// What the processor would force anyway, applied here so that an exit made
/// before the guest's guest ever ran reports what the processor would have.
fn privilege(cr0: u64, rflags: u64, cpl: u8) -> u8 {
    if !Cr0Flags::from_bits_retain(cr0).contains(Cr0Flags::PROTECTED_MODE_ENABLE) {
        REAL_MODE_PRIVILEGE
    } else if RFlags::from_bits_retain(rflags).contains(RFlags::VIRTUAL_8086_MODE) {
        VIRTUAL_8086_PRIVILEGE
    } else {
        cpl & PRIVILEGE_BITS
    }
}
>>>
