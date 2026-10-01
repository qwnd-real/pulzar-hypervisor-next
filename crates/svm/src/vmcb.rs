//! The page a guest is described by, and the page the processor puts our own
//! state in while that guest runs.
//!
//! Entering a guest is a single instruction handed one physical address. From
//! that address the processor reads everything: which of the guest's actions
//! come back to us, what register state to give it, and — on the way out —
//! what it did. The whole conversation is this page.
//!
//! It has two halves that behave quite differently. The first kibibyte is
//! control: what we decide about the guest, almost all of it written by us and
//! read by the processor. The three kibibytes after it are the guest's own
//! architectural state, which the processor both loads from and writes back to,
//! so it is as much an output as an input.
//!
//! # Why these are types and not addresses
//!
//! Both pages must be page-aligned, and the processor is given their physical
//! addresses with the low twelve bits ignored — so an unaligned block is not
//! slightly wrong, it is a different block. Making the alignment part of the
//! type means the compiler places these correctly wherever one is put, and no
//! allocation site has to remember. What a caller still owns is getting the
//! *physical* address of one, since these are described to the hardware by
//! physical address while we reach them through a virtual mapping.
//!
//! # A control block someone else is writing
//!
//! A guest that runs guests of its own builds their control blocks in its own
//! memory, and nothing stops it — or another of its processors — from writing
//! one while the hypervisor reads it. [`VmcbView`] is how such a block is read:
//! never through a reference, which would let the compiler read a field twice
//! and act on two different values, but one volatile load per field.

use core::{marker::PhantomData, ptr::NonNull};

use crate::{
    ControlArea, Event, InterruptState, PAGE_BYTES, SaveArea, Segment,
    avic::AvicPhysicalTable,
    clean::CleanBits,
    control::{HOST_BYTES, InterruptControl, NestedPagingControl, VirtualizationControl},
    exit::ExitCode,
    intercept::{
        ControlRegisterIntercepts, DebugRegisterIntercepts, ErapControl, ExceptionIntercepts,
        Intercepts1, Intercepts2, Intercepts3, TlbControl,
    },
    save::{LBR_STACK_ENTRIES, LbrEntry},
};

/// Everything the processor is told about one guest.
///
/// The architecture recommends zeroing a newly allocated one, because unused
/// bytes must be zero and are reserved for meanings a later processor may
/// give them. [`Vmcb::zeroed`] is that, and it is the only way to make one —
/// a caller then assigns to the public fields of either half.
#[derive(Clone, Copy, Debug)]
#[repr(C, align(4096))]
pub struct Vmcb {
    /// How the guest runs: what is intercepted, what the processor should
    /// cache, and where it reports what happened.
    pub control: ControlArea,
    /// The register state the guest runs with, loaded on entry and written
    /// back on exit.
    pub save: SaveArea,
}

impl Vmcb {
    /// A control block with every byte zero.
    ///
    /// Not a runnable guest — the intercepts a guest may not run without are
    /// the caller's to set, and an all-zero block names no address space. It is
    /// the correct *starting* point, which is a different claim: every
    /// reserved byte is zero as the architecture requires, and every clean bit
    /// is clear, which is what a control block the processor has never seen
    /// must say.
    #[must_use]
    pub const fn zeroed() -> Self {
        Self {
            control: ControlArea::zeroed(),
            save: SaveArea::zeroed(),
        }
    }
}

layout! {
    Vmcb, size = PAGE_BYTES,
    0x000 => control,
    0x400 => save,
}

/// Where the processor saves our own state while a guest runs.
///
/// Entering a guest is a swap, and this is the other side of it: the processor
/// writes the host's state here on the way in and restores it on the way out.
/// Its address is given once per processor through a model-specific register
/// rather than per guest, because it belongs to the processor rather than to
/// anything running on it.
///
/// The state itself is in the same format and at the same offset as a guest's,
/// which is why this holds a [`SaveArea`] a kibibyte in rather than at the
/// start. Nothing reads the kibibyte before it — this page has no control half
/// — but the offset is architectural, so it is spelled out here rather than
/// left to a caller to remember.
///
/// Its contents are the processor's business, not ours. Software allocates the
/// page, zeroes it and hands over the address; reading the fields back is not
/// how any of this is meant to be used.
#[derive(Clone, Copy, Debug)]
#[repr(C, align(4096))]
pub struct HostSavePage {
    /// Where a guest's control area would be. Nothing uses it here.
    reserved_0x000: [u8; 0x400],
    /// The host state itself, written and restored by the processor.
    save: SaveArea,
}

impl HostSavePage {
    /// A host save page with every byte zero, which is what software is
    /// expected to hand the processor before the first entry into a guest.
    #[must_use]
    pub const fn zeroed() -> Self {
        Self {
            reserved_0x000: [0; 0x400],
            save: SaveArea::zeroed(),
        }
    }
}

layout! {
    HostSavePage, size = PAGE_BYTES,
    0x000 => reserved_0x000,
    0x400 => save,
}

/// A control block that another processor may be writing while it is read.
///
/// Every accessor reads its field exactly once, with a volatile load, so each
/// value acted on is one the block really held at some instant — even where the
/// block as a whole never held all of them at once, which is the most a reader
/// racing a writer can be promised and all that validating one field at a time
/// needs. Nothing here writes: what is decided from a field is decided from
/// the copy the accessor returned.
///
/// The lifetime is that of the mapping the block is read through, not of any
/// borrow of its contents — there is no reference to the contents anywhere.
#[derive(Clone, Copy, Debug)]
pub struct VmcbView<'a> {
    vmcb: NonNull<Vmcb>,
    mapping: PhantomData<&'a Vmcb>,
}

impl VmcbView<'_> {
    /// A view of the control block at `vmcb`.
    ///
    /// # Safety
    ///
    /// `vmcb` must be aligned for a [`Vmcb`], and the whole page it addresses
    /// must stay mapped and readable for as long as the view is used. Its
    /// contents may change at any moment; that is what the view is for.
    #[must_use]
    pub const unsafe fn new(vmcb: NonNull<Vmcb>) -> Self {
        Self {
            vmcb,
            mapping: PhantomData,
        }
    }
}

/// An accessor on [`VmcbView`] for each named field of one half of the block,
/// reading it with one volatile load.
///
/// Written once rather than per field because the reasoning that makes the
/// load sound is the same for every field, and a field whose stated type
/// disagreed with the structure's would not compile.
macro_rules! volatile_fields {
    ($half:ident: $area:ident { $($field:ident: $type:ty),* $(,)? }) => {
        impl VmcbView<'_> {
            $(
                #[doc = concat!(
                    "[`", stringify!($area), "::", stringify!($field), "`], read once."
                )]
                #[must_use]
                pub fn $field(&self) -> $type {
                    // SAFETY: `VmcbView::new`'s caller keeps the whole page
                    // mapped and readable while the view is used and the block
                    // aligned, so the field is inside it at its own alignment.
                    // The place is reached without a reference to anything, and
                    // a volatile load of plain data is defined whatever another
                    // processor writes there meanwhile.
                    unsafe { (&raw const (*self.vmcb.as_ptr()).$half.$field).read_volatile() }
                }
            )*
        }
    };
}

volatile_fields!(control: ControlArea {
    intercept_control_registers: ControlRegisterIntercepts,
    intercept_debug_registers: DebugRegisterIntercepts,
    intercept_exceptions: ExceptionIntercepts,
    intercept_1: Intercepts1,
    intercept_2: Intercepts2,
    intercept_3: Intercepts3,
    pause_filter_threshold: u16,
    pause_filter_count: u16,
    io_permissions: u64,
    msr_permissions: u64,
    tsc_offset: u64,
    asid: u32,
    tlb_control: TlbControl,
    erap_control: ErapControl,
    interrupt_control: InterruptControl,
    interrupt_state: InterruptState,
    exit_code: ExitCode,
    exit_info_1: u64,
    exit_info_2: u64,
    exit_interrupt_info: Event,
    nested_paging: NestedPagingControl,
    avic_apic_bar: u64,
    ghcb_gpa: u64,
    event_injection: Event,
    nested_cr3: u64,
    virtualization_control: VirtualizationControl,
    clean: CleanBits,
    next_rip: u64,
    fetched_bytes: u8,
    instruction_bytes: [u8; 15],
    avic_backing_page: u64,
    avic_logical_table: u64,
    avic_physical_table: AvicPhysicalTable,
    vmsa_pointer: u64,
    vmgexit_rax: u64,
    vmgexit_cpl: u8,
    bus_lock_threshold: u16,
    update_irr: u32,
    allowed_sev_features: u64,
    guest_sev_features: u64,
    requested_irr: [u32; 8],
    host: [u8; HOST_BYTES],
});

volatile_fields!(save: SaveArea {
    es: Segment,
    cs: Segment,
    ss: Segment,
    ds: Segment,
    fs: Segment,
    gs: Segment,
    gdtr: Segment,
    ldtr: Segment,
    idtr: Segment,
    tr: Segment,
    cpl: u8,
    efer: u64,
    perf_ctl0: u64,
    perf_ctr0: u64,
    perf_ctl1: u64,
    perf_ctr1: u64,
    perf_ctl2: u64,
    perf_ctr2: u64,
    perf_ctl3: u64,
    perf_ctr3: u64,
    perf_ctl4: u64,
    perf_ctr4: u64,
    perf_ctl5: u64,
    perf_ctr5: u64,
    cr4: u64,
    cr3: u64,
    cr0: u64,
    dr7: u64,
    dr6: u64,
    rflags: u64,
    rip: u64,
    instructions_retired: u64,
    performance_status: u64,
    performance_control: u32,
    rsp: u64,
    s_cet: u64,
    ssp: u64,
    isst_addr: u64,
    rax: u64,
    star: u64,
    lstar: u64,
    cstar: u64,
    sfmask: u64,
    kernel_gs_base: u64,
    sysenter_cs: u64,
    sysenter_esp: u64,
    sysenter_eip: u64,
    cr2: u64,
    g_pat: u64,
    dbgctl: u64,
    br_from: u64,
    br_to: u64,
    last_excp_from: u64,
    last_excp_to: u64,
    dbgextnctl: u64,
    spec_ctrl: u64,
    lbr_stack: [LbrEntry; LBR_STACK_ENTRIES],
    lbr_select: u64,
    ibs_fetch_ctl: u64,
    ibs_fetch_linear_address: u64,
    ibs_op_ctl: u64,
    ibs_op_rip: u64,
    ibs_op_data: u64,
    ibs_op_data2: u64,
    ibs_op_data3: u64,
    ibs_dc_linear_address: u64,
    ibs_branch_target_rip: u64,
    ibs_fetch_extended_ctl: u64,
});

#[cfg(test)]
mod tests {
    //! The view is only as good as the place each accessor reaches, and the
    //! macro writing them could name the right field of the wrong half — so a
    //! block with a distinct value in fields of both halves is read back
    //! through it.

    use core::ptr::NonNull;

    use super::{Vmcb, VmcbView};
    use crate::{ExitCode, Segment, SegmentAttributes, intercept::Intercepts1};

    #[test]
    fn every_accessor_reads_its_own_field() {
        let mut vmcb = Vmcb::zeroed();
        vmcb.control.intercept_1 = Intercepts1::HLT;
        vmcb.control.asid = 7;
        vmcb.control.exit_code = ExitCode::CPUID;
        vmcb.control.next_rip = 0x1234;
        vmcb.control.instruction_bytes[14] = 0xCC;
        vmcb.control.host[0] = 0x5A;
        vmcb.save.fs = Segment {
            selector: 0x10,
            attributes: SegmentAttributes::new().with_present(true),
            limit: 0xFFFF,
            base: 0xFFFF_8000_0000_0000,
        };
        vmcb.save.cpl = 3;
        vmcb.save.rip = 0x4000;
        vmcb.save.sysenter_eip = 0x8000;
        vmcb.save.ibs_fetch_extended_ctl = 0x9000;

        // SAFETY: the block is a local that outlives the view and is aligned
        // by its type.
        let view = unsafe { VmcbView::new(NonNull::from(&mut vmcb)) };
        assert_eq!(view.intercept_1(), Intercepts1::HLT);
        assert_eq!(view.asid(), 7);
        assert_eq!(view.exit_code(), ExitCode::CPUID);
        assert_eq!(view.next_rip(), 0x1234);
        assert_eq!(view.instruction_bytes()[14], 0xCC);
        assert_eq!(view.host()[0], 0x5A);
        assert_eq!(view.fs().base, 0xFFFF_8000_0000_0000);
        assert_eq!(view.fs().limit, 0xFFFF);
        assert_eq!(view.cpl(), 3);
        assert_eq!(view.rip(), 0x4000);
        assert_eq!(view.sysenter_eip(), 0x8000);
        assert_eq!(view.ibs_fetch_extended_ctl(), 0x9000);
        assert_eq!(view.rax(), 0);
    }
}
