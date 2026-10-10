exec(open('.tmp/phase6/lib_edit.py').read())
F = 'crates/svm/src/vmcb.rs'
edit(F, [(
"""//! one while the hypervisor reads it. [`VmcbView`] is how such a block is read:
//! never through a reference, which would let the compiler read a field twice
//! and act on two different values, but one volatile load per field.""",
"""//! one while the hypervisor reads it. [`VmcbView`] is how such a block is read:
//! never through a reference, which would let the compiler read a field twice
//! and act on two different values, but one volatile load per field. And
//! [`VmcbPlace`] is how the fields an exit writes are written into one, for a
//! hypervisor telling the guest of an exit of its guest: one volatile store per
//! field, through a place found once."""), (
"""/// An accessor on [`VmcbView`] for each named field of one half of the block,
/// reading it with one volatile load.""",
"""/// A control block that another processor may be reading or writing while the
/// fields an exit writes are written into it.
///
/// Every setter stores its field exactly once, with a volatile store, and
/// touches no byte beside it — so a field the exit does not write, and the
/// parts of a field the processor keeps no state in, stay as the block's
/// owner left them. Reading goes through [`VmcbPlace::view`].
///
/// The lifetime is that of the mapping the block is reached through, as for
/// [`VmcbView`].
#[derive(Clone, Copy, Debug)]
pub struct VmcbPlace<'a> {
    vmcb: NonNull<Vmcb>,
    mapping: PhantomData<&'a mut Vmcb>,
}

impl VmcbPlace<'_> {
    /// A place for the control block at `vmcb`.
    ///
    /// # Safety
    ///
    /// As [`VmcbView::new`], and the whole page must also stay writable, and
    /// be the caller's to write, for as long as the place is used.
    #[must_use]
    pub const unsafe fn new(vmcb: NonNull<Vmcb>) -> Self {
        Self {
            vmcb,
            mapping: PhantomData,
        }
    }

    /// The same block, to read.
    #[must_use]
    pub const fn view(&self) -> VmcbView<'_> {
        VmcbView {
            vmcb: self.vmcb,
            mapping: PhantomData,
        }
    }
}

/// A setter on [`VmcbPlace`] for each named field, or part of a field, of the
/// block, storing it with one volatile store.
///
/// Written once for the reason [`volatile_fields`] is.
macro_rules! volatile_stores {
    ($($name:ident: $half:ident.$field:ident$(.$part:ident)?: $type:ty),* $(,)?) => {
        impl VmcbPlace<'_> {
            $(
                #[doc = concat!(
                    "Stores `", stringify!($half), ".", stringify!($field),
                    $(".", stringify!($part),)? "`, once."
                )]
                pub fn $name(&self, value: $type) {
                    // SAFETY: `VmcbPlace::new`'s caller keeps the whole page
                    // mapped and writable while the place is used and the block
                    // aligned, so the field is inside it at its own alignment.
                    // The place is reached without a reference to anything, and
                    // a volatile store of plain data is defined whatever another
                    // processor does there meanwhile.
                    unsafe {
                        (&raw mut (*self.vmcb.as_ptr()).$half.$field$(.$part)?)
                            .write_volatile(value);
                    }
                }
            )*
        }
    };
}

volatile_stores! {
    set_interrupt_control: control.interrupt_control: InterruptControl,
    set_interrupt_state: control.interrupt_state: InterruptState,
    set_exit_code: control.exit_code: ExitCode,
    set_exit_info_1: control.exit_info_1: u64,
    set_exit_info_2: control.exit_info_2: u64,
    set_exit_interrupt_info: control.exit_interrupt_info: Event,
    set_event_injection: control.event_injection: Event,
    set_next_rip: control.next_rip: u64,
    set_fetched_bytes: control.fetched_bytes: u8,
    set_instruction_bytes: control.instruction_bytes: [u8; 15],
    set_es: save.es: Segment,
    set_cs: save.cs: Segment,
    set_ss: save.ss: Segment,
    set_ds: save.ds: Segment,
    set_gdtr_limit: save.gdtr.limit: u32,
    set_gdtr_base: save.gdtr.base: u64,
    set_idtr_limit: save.idtr.limit: u32,
    set_idtr_base: save.idtr.base: u64,
    set_cpl: save.cpl: u8,
    set_efer: save.efer: u64,
    set_cr4: save.cr4: u64,
    set_cr3: save.cr3: u64,
    set_cr0: save.cr0: u64,
    set_dr7: save.dr7: u64,
    set_dr6: save.dr6: u64,
    set_rflags: save.rflags: u64,
    set_rip: save.rip: u64,
    set_rsp: save.rsp: u64,
    set_s_cet: save.s_cet: u64,
    set_ssp: save.ssp: u64,
    set_isst_addr: save.isst_addr: u64,
    set_rax: save.rax: u64,
    set_cr2: save.cr2: u64,
    set_g_pat: save.g_pat: u64,
}

/// An accessor on [`VmcbView`] for each named field of one half of the block,
/// reading it with one volatile load."""), (
"""    use super::{Vmcb, VmcbView};
    use crate::{ExitCode, Segment, SegmentAttributes, intercept::Intercepts1};""",
"""    use super::{Vmcb, VmcbPlace, VmcbView};
    use crate::{ExitCode, Segment, SegmentAttributes, intercept::Intercepts1};

    #[test]
    fn every_setter_writes_its_own_field_and_nothing_beside_it() {
        let mut vmcb = Vmcb::zeroed();
        vmcb.save.gdtr.selector = 0x1234;
        vmcb.save.gdtr.limit = 0xFF;
        // SAFETY: the block is a local that outlives the place and is aligned
        // by its type.
        let place = unsafe { VmcbPlace::new(NonNull::from(&mut vmcb)) };
        place.set_gdtr_limit(0xFFFF);
        place.set_gdtr_base(0x8000);
        place.set_exit_code(ExitCode::CPUID);
        place.set_instruction_bytes([0xCC; 15]);
        place.set_rax(0x1000);
        assert_eq!(place.view().exit_code(), ExitCode::CPUID);
        assert_eq!(vmcb.save.gdtr.limit, 0xFFFF);
        assert_eq!(vmcb.save.gdtr.base, 0x8000);
        assert_eq!(
            vmcb.save.gdtr.selector, 0x1234,
            "a part of a field leaves the rest of it"
        );
        assert_eq!(vmcb.control.instruction_bytes, [0xCC; 15]);
        assert_eq!(vmcb.control.fetched_bytes, 0, "and its neighbours");
        assert_eq!(vmcb.save.rax, 0x1000);
        assert_eq!(vmcb.save.rsp, 0);
    }""")])
edit('crates/svm/src/lib.rs', [(
"""    vmcb::{HostSavePage, Vmcb, VmcbView},""",
"""    vmcb::{HostSavePage, Vmcb, VmcbPlace, VmcbView},""")])
