<<<OLD
    #[test]
    fn the_processors_rules_are_judged_against_the_guests_machine() {
===
    #[test]
    fn no_enable_of_a_feature_the_guest_was_not_told_of_refuses_a_block() {
        // Every enable the guest may set for a feature it was not told of,
        // each of which the processor would judge if it were carried: none of
        // them is, so none of them is judged.
        let mut vmcb = valid();
        vmcb.control.interrupt_control = vmcb
            .control
            .interrupt_control
            .with_avic_enable(true)
            .with_x2avic_enable(true)
            .with_virtual_nmi_enable(true)
            .with_virtual_gif_enable(true);
        vmcb.control.nested_paging = NestedPagingControl::new()
            .with_guest_mode_execute_trap(true)
            .with_supervisor_shadow_stack_check(true)
            .with_read_only_guest_page_tables(true)
            .with_invlpgb_enable(true);
        vmcb.control.virtualization_control = VirtualizationControl::new()
            .with_last_branch_record(true)
            .with_vmsave_vmload(true)
            .with_instruction_based_sampling(true)
            .with_performance_counters(true);
        vmcb.control.intercept_3 = Intercepts3::all();
        vmcb.control.erap_control = ErapControl::all();
        vmcb.control.pause_filter_count = u16::MAX;
        vmcb.control.pause_filter_threshold = u16::MAX;
        vmcb.control.bus_lock_threshold = u16::MAX;
        vmcb.control.vmsa_pointer = u64::MAX;
        vmcb.control.ghcb_gpa = u64::MAX;
        vmcb.control.avic_apic_bar = u64::MAX;
        vmcb.control.avic_backing_page = u64::MAX;
        vmcb.control.allowed_sev_features = u64::MAX;
        vmcb.control.guest_sev_features = u64::MAX;
        assert_eq!(verdict(&vmcb), Ok(()));
        assert_eq!(supported(&vmcb.control, SvmFeatures::empty()), Ok(()));
    }

    #[test]
    fn the_processors_rules_are_judged_against_the_guests_machine() {
>>>
<<<OLD
    use svm::{
        Vmcb,
        control::NestedPagingControl,
        intercept::{Intercepts1, Intercepts2, Intercepts2Flags},
    };
===
    use svm::{
        Vmcb,
        control::{NestedPagingControl, VirtualizationControl},
        intercept::{ErapControl, Intercepts1, Intercepts2, Intercepts2Flags, Intercepts3},
    };
>>>
