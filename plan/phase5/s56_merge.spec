<<<OLD
    #[test]
    fn the_registers_vmload_carries_are_not_copied() {
===
    #[test]
    fn of_a_block_with_every_bit_set_only_what_is_carried_arrives() {
        // Every field of the guest's block set, as a guest asking for every
        // feature there is would set it: what the built block holds is what
        // this hypervisor carries for what the guest was told of, and every
        // other bit is as the block was created.
        let control = ControlArea::from_bytes(&[u8::MAX; CONTROL_AREA_BYTES]);
        let mut save = SaveArea::zeroed();
        save.as_bytes_mut().fill(u8::MAX);
        let told_nothing = Context {
            pause_filter: SvmFeatures::empty(),
            virtualized: Virtualized::empty(),
            ..CONTEXT
        };
        let told_everything = Context {
            virtualized: Virtualized::GIF | Virtualized::NMI,
            ..CONTEXT
        };
        for (context, told) in [(told_nothing, false), (told_everything, true)] {
            let mut vmcb02 = Vmcb::zeroed();
            merge(&mut vmcb02, &control, &save, &context);
            let built = &vmcb02.control;

            assert!(
                built
                    .intercept_bitmap()
                    .difference(ACCEPTED.union(L0_REQUIRED))
                    .is_empty(),
                "no intercept of a feature the guest was not told of"
            );
            let filter = if told { u16::MAX } else { 0 };
            assert_eq!(
                (built.pause_filter_count, built.pause_filter_threshold),
                (filter, filter)
            );
            assert_eq!(built.tsc_offset, CONTEXT.tsc_offset.wrapping_add(u64::MAX));
            assert_eq!(built.asid, CONTEXT.asid);
            assert_eq!(
                (built.msr_permissions, built.io_permissions),
                (CONTEXT.maps.msr.as_u64(), CONTEXT.maps.io)
            );
            assert_eq!(built.tlb_control, TlbControl::DoNothing);
            assert_eq!(built.erap_control, ErapControl::CLEAR_RAP);

            let mut interrupts = InterruptControl::new()
                .with_virtual_tpr(0xF)
                .with_virtual_irq_pending(true)
                .with_virtual_priority(0xF)
                .with_ignore_virtual_tpr(true)
                .with_virtual_vector(u8::MAX)
                .with_intercept_interrupt_masking(true);
            if told {
                interrupts = interrupts
                    .with_virtual_gif_enable(true)
                    .with_virtual_gif(true)
                    .with_virtual_nmi_enable(true)
                    .with_virtual_nmi_pending(true)
                    .with_virtual_nmi_masked(true);
            }
            assert_eq!(built.interrupt_control, interrupts);
            assert_eq!(
                built.interrupt_state,
                InterruptState::new().with_interrupt_shadow(true)
            );
            assert_eq!(
                built.nested_paging,
                NestedPagingControl::new()
                    .with_enabled(true)
                    .with_invlpgb_enable(CONTEXT.invlpgb),
                "no encryption, execute trap, shadow-stack check or read-only tables"
            );
            assert_eq!(built.nested_cr3, CONTEXT.nested_cr3.as_u64());
            assert_eq!(built.event_injection, control.event_injection);
            assert_eq!(
                built.virtualization_control,
                VirtualizationControl::new(),
                "no branch records, VMSAVE virtualization, sampling or counters"
            );
            for (field, value) in [
                ("APIC bar", built.avic_apic_bar),
                ("GHCB", built.ghcb_gpa),
                ("backing page", built.avic_backing_page),
                ("logical table", built.avic_logical_table),
                ("physical table", built.avic_physical_table.into_bits()),
                ("VMSA", built.vmsa_pointer),
                ("VMGEXIT RAX", built.vmgexit_rax),
                ("allowed SEV features", built.allowed_sev_features),
                ("guest SEV features", built.guest_sev_features),
                ("bus-lock threshold", u64::from(built.bus_lock_threshold)),
                ("VMGEXIT CPL", u64::from(built.vmgexit_cpl)),
                ("IRR update", u64::from(built.update_irr)),
            ] {
                assert_eq!(value, 0, "{field}");
            }
            assert_eq!(built.requested_irr, [0; 8]);

            // The save area: the guest's guest's own registers, the guest's
            // page-attribute table and speculation controls, and nothing else
            // — no register `VMLOAD` carries, no branch record, no state of a
            // feature the block's guest was never given.
            let mut expected = SaveArea::zeroed();
            for (to, from) in [
                (&mut expected.cr0, save.cr0),
                (&mut expected.cr2, save.cr2),
                (&mut expected.cr3, save.cr3),
                (&mut expected.cr4, save.cr4),
                (&mut expected.efer, save.efer),
                (&mut expected.dr6, save.dr6),
                (&mut expected.dr7, save.dr7),
                (&mut expected.s_cet, save.s_cet),
                (&mut expected.ssp, save.ssp),
                (&mut expected.isst_addr, save.isst_addr),
                (&mut expected.rip, save.rip),
                (&mut expected.rsp, save.rsp),
                (&mut expected.rax, save.rax),
                (&mut expected.rflags, save.rflags),
                (&mut expected.g_pat, CONTEXT.pat),
                (&mut expected.spec_ctrl, CONTEXT.spec_ctrl),
            ] {
                *to = from;
            }
            expected.es = save.es;
            expected.cs = save.cs;
            expected.ss = save.ss;
            expected.ds = save.ds;
            for (to, from) in [
                (&mut expected.gdtr, save.gdtr),
                (&mut expected.idtr, save.idtr),
            ] {
                to.limit = from.limit;
                to.base = from.base;
            }
            expected.cpl = 3;
            assert!(
                vmcb02.save.as_bytes() == expected.as_bytes(),
                "the save area holds exactly the carried registers"
            );
        }
    }

    #[test]
    fn the_registers_vmload_carries_are_not_copied() {
>>>
<<<OLD
    use svm::{
        CleanBits, Event, ExitCode, SaveArea, Vmcb,
        intercept::{ErapControl, Intercepts1, Intercepts2, Intercepts2Flags, TlbControl},
    };
===
    use svm::{
        CleanBits, ControlArea, Event, ExitCode, InterruptState, SaveArea, Vmcb,
        control::{CONTROL_AREA_BYTES, InterruptControl, NestedPagingControl, VirtualizationControl},
        intercept::{ErapControl, Intercepts1, Intercepts2, Intercepts2Flags, TlbControl},
    };
>>>
<<<OLD
    use crate::{events::Virtualized, route::L0_REQUIRED, slot::Maps};
===
    use crate::{
        events::Virtualized,
        route::{ACCEPTED, L0_REQUIRED},
        slot::Maps,
    };
>>>
