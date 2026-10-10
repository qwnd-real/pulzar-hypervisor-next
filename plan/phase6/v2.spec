<<<OLD
    #[test]
    fn cr3_holds_a_32_bit_address_outside_long_mode() {
===
    #[test]
    fn the_rules_about_the_registers_alone_are_left_out_of_the_rest() {
        let mut vmcb = long_mode();
        vmcb.save.cr3 = 1 << BITS;
        assert_eq!(
            check(&vmcb.control, &vmcb.save, EVERYTHING),
            Some(Invalid::Cr3TooWide { bits: BITS })
        );
        assert_eq!(
            controls(&vmcb.control, &vmcb.save, EVERYTHING),
            None,
            "a rule about a register alone"
        );
        vmcb.control.event_injection = svm::Event::from_bits(INJECTED_BOUND_RANGE);
        assert_eq!(
            controls(&vmcb.control, &vmcb.save, EVERYTHING),
            Some(Invalid::EventImpossible { vector: 5 }),
            "a rule about an injection, which the registers' mode decides"
        );
    }

    #[test]
    fn cr3_holds_a_32_bit_address_outside_long_mode() {
>>>
