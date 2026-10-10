<<<OLD
    use descriptors::Vector;
    use processor::SvmFeatures;
    use svm::{
        CleanBits, ControlArea, Event, ExitCode, InterruptState, SaveArea, Vmcb,
        control::{
            CONTROL_AREA_BYTES, InterruptControl, NestedPagingControl, VirtualizationControl,
        },
        intercept::{ErapControl, Intercepts1, Intercepts2, Intercepts2Flags, TlbControl},
    };
    use x86_64::{
        PhysAddr,
        registers::{control::Cr0Flags, rflags::RFlags},
    };

    use super::{Context, merge};
===
    use core::ptr::NonNull;

    use descriptors::Vector;
    use processor::SvmFeatures;
    use svm::{
        CleanBits, ControlArea, Event, ExitCode, InterruptState, SaveArea, Vmcb, VmcbView,
        control::{
            CONTROL_AREA_BYTES, InterruptControl, NestedPagingControl, VirtualizationControl,
        },
        intercept::{ErapControl, Intercepts1, Intercepts2, Intercepts2Flags, TlbControl},
    };
    use x86_64::{
        PhysAddr,
        registers::{control::Cr0Flags, rflags::RFlags},
    };

    use super::{Context, Merged, REGISTERS, merge, registers};
>>>
<<<OLD
    /// A guest's block for a guest in protected mode at privilege three.
    fn guest() -> Vmcb {
===
    /// The guest's block `from`, read a field at a time.
    fn view(from: &mut Vmcb) -> VmcbView<'_> {
        // SAFETY: a block of the test's own, aligned as every block is and
        // alive for as long as the view borrows it.
        unsafe { VmcbView::new(NonNull::from(from)) }
    }

    /// Builds `vmcb02` out of the guest's block `from` and `context` as an
    /// entry reading every group of the guest's block does, answering what
    /// that produced besides the block, with every group either half changed.
    fn build(vmcb02: &mut Vmcb, from: &mut Vmcb, context: &Context) -> Merged {
        let nested_paging = from.control.nested_paging.enabled();
        let loaded = registers(&mut vmcb02.save, &view(from), REGISTERS, nested_paging);
        let merged = merge(vmcb02, &from.control, context);
        Merged {
            soiled: merged.soiled | loaded,
            ..merged
        }
    }

    /// A guest's block for a guest in protected mode at privilege three.
    fn guest() -> Vmcb {
>>>
<<<OLD
        let control = ControlArea::from_bytes(&[u8::MAX; CONTROL_AREA_BYTES]);
        let mut save = SaveArea::zeroed();
        save.as_bytes_mut().fill(u8::MAX);
===
        let mut from = Vmcb::zeroed();
        from.control = ControlArea::from_bytes(&[u8::MAX; CONTROL_AREA_BYTES]);
        from.save.as_bytes_mut().fill(u8::MAX);
        let (control, save) = (from.control, from.save);
>>>
<<<OLD
            let mut vmcb02 = Vmcb::zeroed();
            merge(&mut vmcb02, &control, &save, &context);
            only_carried_controls(&vmcb02.control, &control, told);
===
            let mut vmcb02 = Vmcb::zeroed();
            build(&mut vmcb02, &mut from, &context);
            only_carried_controls(&vmcb02.control, &control, told);
>>>
<<<OLD
    #[test]
    fn the_privilege_level_is_what_the_mode_forces() {
===
    #[test]
    fn a_group_left_out_keeps_what_the_built_block_holds() {
        let mut from = guest();
        let mut vmcb02 = Vmcb::zeroed();
        build(&mut vmcb02, &mut from, &CONTEXT);
        from.save.cr4 = 1 << 5;
        from.save.es.base = 0x8000;
        from.save.rip = 0x2000;
        let changed = registers(
            &mut vmcb02.save,
            &view(&mut from),
            REGISTERS.difference(CleanBits::CONTROL_REGISTERS),
            false,
        );
        assert_eq!(changed, CleanBits::SEGMENTS);
        assert_eq!(vmcb02.save.cr4, 0, "what the block was built with");
        assert_eq!(vmcb02.save.es.base, 0x8000);
        assert_eq!(vmcb02.save.rip, 0x2000, "cached by no group, so always read");
    }

    #[test]
    fn the_mode_forces_the_privilege_level_whichever_its_source() {
        let mut from = guest();
        let mut vmcb02 = Vmcb::zeroed();
        build(&mut vmcb02, &mut from, &CONTEXT);
        from.save.rflags = RFlags::VIRTUAL_8086_MODE.bits();
        from.save.cpl = 0;
        let changed = registers(
            &mut vmcb02.save,
            &view(&mut from),
            REGISTERS.difference(CleanBits::SEGMENTS),
            false,
        );
        assert_eq!(vmcb02.save.cpl, 3, "virtual-8086 mode, from the built block");
        assert_eq!(changed, CleanBits::empty(), "which was at three already");
    }

    #[test]
    fn the_guests_guests_own_attribute_table_is_read_where_it_has_one() {
        let mut from = guest();
        from.save.g_pat = 0x0606_0606_0606_0606;
        let mut vmcb02 = Vmcb::zeroed();
        let changed = registers(&mut vmcb02.save, &view(&mut from), REGISTERS, true);
        assert_eq!(vmcb02.save.g_pat, from.save.g_pat);
        assert!(changed.contains(CleanBits::NESTED_PAGING));
        let mut vmcb02 = Vmcb::zeroed();
        registers(&mut vmcb02.save, &view(&mut from), REGISTERS, false);
        assert_eq!(vmcb02.save.g_pat, 0, "the guest's own, put there by the rest");
    }

    #[test]
    fn the_privilege_level_is_what_the_mode_forces() {
>>>
