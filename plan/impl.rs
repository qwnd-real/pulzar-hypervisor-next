impl Implemented {
    /// Asks `CPUID` for the feature behind every bit.
    fn read() -> Self {
        let leaves = Leaves::read();
        Self {
            cr4: leaves.cr4(),
            efer: leaves.efer(),
        }
    }
}

/// The `CPUID` leaves the features behind the two registers' bits are
/// reported in.
///
/// An absent leaf answers `false` for everything it would have reported, which
/// is the correct reading: a processor that does not implement the leaf
/// describing a feature does not have the feature.
struct Leaves {
    basic: Option<FeatureInfo>,
    structured: Option<ExtendedFeatures>,
    extended: Option<ExtendedProcessorFeatureIdentifiers>,
    capacity: Option<ProcessorCapacityAndFeatureInfo>,
    identification: Option<ExtendedFeatureIdentification2>,
}

impl Leaves {
    /// Reads every leaf this module asks about.
    fn read() -> Self {
        let cpuid = CpuId::new();
        Self {
            basic: cpuid.get_feature_info(),
            structured: cpuid.get_extended_feature_info(),
            extended: cpuid.get_extended_processor_and_feature_identifiers(),
            capacity: cpuid.get_processor_capacity_feature_info(),
            identification: cpuid.get_extended_feature_identification_2(),
        }
    }

    /// The bits of `CR4` this processor implements.
    fn cr4(&self) -> u64 {
        let basic = |has: fn(&FeatureInfo) -> bool| self.basic.as_ref().is_some_and(has);
        let structured =
            |has: fn(&ExtendedFeatures) -> bool| self.structured.as_ref().is_some_and(has);
        granted(
            Cr4Flags::PERFORMANCE_MONITOR_COUNTER.bits(),
            [
                (
                    Cr4Flags::VIRTUAL_8086_MODE_EXTENSIONS
                        | Cr4Flags::PROTECTED_MODE_VIRTUAL_INTERRUPTS,
                    basic(FeatureInfo::has_vme),
                ),
                (Cr4Flags::TIMESTAMP_DISABLE, basic(FeatureInfo::has_tsc)),
                (Cr4Flags::DEBUGGING_EXTENSIONS, basic(FeatureInfo::has_de)),
                (Cr4Flags::PAGE_SIZE_EXTENSION, basic(FeatureInfo::has_pse)),
                (
                    Cr4Flags::PHYSICAL_ADDRESS_EXTENSION,
                    basic(FeatureInfo::has_pae),
                ),
                (Cr4Flags::MACHINE_CHECK_EXCEPTION, basic(FeatureInfo::has_mce)),
                (Cr4Flags::PAGE_GLOBAL, basic(FeatureInfo::has_pge)),
                (Cr4Flags::OSFXSR, basic(FeatureInfo::has_fxsave_fxstor)),
                (Cr4Flags::OSXMMEXCPT_ENABLE, basic(FeatureInfo::has_sse)),
                (
                    Cr4Flags::USER_MODE_INSTRUCTION_PREVENTION,
                    structured(ExtendedFeatures::has_umip),
                ),
                (Cr4Flags::L5_PAGING, structured(ExtendedFeatures::has_la57)),
                (
                    Cr4Flags::VIRTUAL_MACHINE_EXTENSIONS,
                    basic(FeatureInfo::has_vmx),
                ),
                (Cr4Flags::SAFER_MODE_EXTENSIONS, basic(FeatureInfo::has_smx)),
                (Cr4Flags::FSGSBASE, structured(ExtendedFeatures::has_fsgsbase)),
                (Cr4Flags::PCID, basic(FeatureInfo::has_pcid)),
                (Cr4Flags::OSXSAVE, basic(FeatureInfo::has_xsave)),
                (
                    Cr4Flags::SUPERVISOR_MODE_EXECUTION_PROTECTION,
                    structured(ExtendedFeatures::has_smep),
                ),
                (
                    Cr4Flags::SUPERVISOR_MODE_ACCESS_PREVENTION,
                    structured(ExtendedFeatures::has_smap),
                ),
                (
                    Cr4Flags::PROTECTION_KEY_USER,
                    structured(ExtendedFeatures::has_pku),
                ),
                (
                    Cr4Flags::CONTROL_FLOW_ENFORCEMENT,
                    structured(ExtendedFeatures::has_cet_ss),
                ),
            ]
            .map(|(flags, present)| (flags.bits(), present)),
        )
    }

    /// The bits of the extended feature register this processor implements.
    fn efer(&self) -> u64 {
        let extended = |has: fn(&ExtendedProcessorFeatureIdentifiers) -> bool| {
            self.extended.as_ref().is_some_and(has)
        };
        let capacity = |has: fn(&ProcessorCapacityAndFeatureInfo) -> bool| {
            self.capacity.as_ref().is_some_and(has)
        };
        let identification = |has: fn(&ExtendedFeatureIdentification2) -> bool| {
            self.identification.as_ref().is_some_and(has)
        };
        let long_mode = extended(ExtendedProcessorFeatureIdentifiers::has_64bit_mode);
        granted(
            0,
            [
                (
                    EferFlags::SYSTEM_CALL_EXTENSIONS.bits(),
                    extended(ExtendedProcessorFeatureIdentifiers::has_syscall_sysret),
                ),
                (
                    (EferFlags::LONG_MODE_ENABLE | EferFlags::LONG_MODE_ACTIVE).bits(),
                    long_mode,
                ),
                (
                    EferFlags::NO_EXECUTE_ENABLE.bits(),
                    extended(ExtendedProcessorFeatureIdentifiers::has_execute_disable),
                ),
                (
                    EferFlags::SECURE_VIRTUAL_MACHINE_ENABLE.bits(),
                    extended(ExtendedProcessorFeatureIdentifiers::has_svm),
                ),
                // The one bit whose flag says it is missing rather than present.
                (
                    EferFlags::LONG_MODE_SEGMENT_LIMIT_ENABLE.bits(),
                    long_mode
                        && !capacity(ProcessorCapacityAndFeatureInfo::has_unsupported_efer_lmsle),
                ),
                (
                    EferFlags::FAST_FXSAVE_FXRSTOR.bits(),
                    extended(ExtendedProcessorFeatureIdentifiers::has_fast_fxsave_fxstor),
                ),
                (
                    EferFlags::TRANSLATION_CACHE_EXTENSION.bits(),
                    self.extended.is_some() && extended_ecx() & TCE_FLAG != 0,
                ),
                (MCOMMIT, capacity(ProcessorCapacityAndFeatureInfo::has_mcommit)),
                (
                    INTERRUPTIBLE_WBINVD,
                    capacity(ProcessorCapacityAndFeatureInfo::has_int_wbinvd),
                ),
                (
                    UPPER_ADDRESS_IGNORE,
                    identification(ExtendedFeatureIdentification2::has_upper_address_ignore),
                ),
                (
                    AUTOMATIC_IBRS,
                    identification(ExtendedFeatureIdentification2::has_automatic_ibrs),
                ),
                (
                    ENHANCED_TLBI,
                    crate::svm().is_some() && svm_ecx() & ENHANCED_TLBI_FLAG != 0,
                ),
            ],
        )
    }
}

