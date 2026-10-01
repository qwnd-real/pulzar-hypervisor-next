//! Which bits of the two feature-switch registers this processor implements.
//!
//! `CR4` and the extended feature register turn the processor's optional
//! features on, and a bit for a feature the processor does not have is
//! reserved: setting it faults, and a control block whose guest state holds one
//! is refused at entry. Which bits those are is not a fixed mask — it is a
//! feature query per bit — so the answer is computed here, from `CPUID`, once.
//!
//! Only bits whose feature the architecture names a `CPUID` flag for are
//! implemented conditionally. The one bit with no flag, `CR4.PCE`, exists on
//! every processor that can run this image.

use raw_cpuid::{
    CpuId, ExtendedFeatureIdentification2, ExtendedFeatures, ExtendedProcessorFeatureIdentifiers,
    FeatureInfo, ProcessorCapacityAndFeatureInfo, native_cpuid::cpuid_count,
};
use spin::Once;
use x86_64::registers::{control::Cr4Flags, model_specific::EferFlags};

/// The bits of `CR4` and the extended feature register this processor
/// implements, which are the bits a guest may set in either.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Implemented {
    /// The bits of `CR4`.
    pub cr4: u64,
    /// The bits of the extended feature register.
    pub efer: u64,
}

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
                (
                    Cr4Flags::MACHINE_CHECK_EXCEPTION,
                    basic(FeatureInfo::has_mce),
                ),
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
                (
                    Cr4Flags::FSGSBASE,
                    structured(ExtendedFeatures::has_fsgsbase),
                ),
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
                (
                    MCOMMIT,
                    capacity(ProcessorCapacityAndFeatureInfo::has_mcommit),
                ),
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

/// The bits of `CR4` and the extended feature register this processor
/// implements.
#[must_use]
pub fn implemented() -> Implemented {
    *IMPLEMENTED.call_once(Implemented::read)
}

/// What the processor said, read on first use.
static IMPLEMENTED: Once<Implemented> = Once::new();

/// `always`, and every bit of `bits` whose feature is present.
fn granted(always: u64, bits: impl IntoIterator<Item = (u64, bool)>) -> u64 {
    bits.into_iter()
        .filter(|&(_, present)| present)
        .fold(always, |all, (bits, _)| all | bits)
}

/// The extended feature register's `MCOMMIT` bit, which enables the instruction
/// that waits for stores to become non-cancellable.
pub const MCOMMIT: u64 = 1 << 17;

/// Its `INTWB` bit, which makes cache writeback interruptible.
pub const INTERRUPTIBLE_WBINVD: u64 = 1 << 18;

/// Its `UAIE` bit, which leaves the upper address bits out of the canonical
/// check.
pub const UPPER_ADDRESS_IGNORE: u64 = 1 << 20;

/// Its `AIBRSE` bit, which keeps indirect branch prediction restricted in
/// supervisor mode without software asking each time.
pub const AUTOMATIC_IBRS: u64 = 1 << 21;

/// Its `EnhancedTlbi` bit, which adds operands to the broadcast invalidation
/// instructions. Announced by the virtualization extension's own leaf rather
/// than with the other features.
pub const ENHANCED_TLBI: u64 = 1 << 24;

/// The extended feature identifiers' `ECX` flag announcing the translation
/// cache extension, which `raw_cpuid` does not name.
const TCE_FLAG: u32 = 1 << 17;

/// The virtualization extension leaf's `ECX` flag announcing `EnhancedTlbi`.
const ENHANCED_TLBI_FLAG: u32 = 1 << 5;

/// The extended feature identifiers' `ECX`, for a processor known to have the
/// leaf.
fn extended_ecx() -> u32 {
    cpuid_count(EXTENDED_FEATURES_LEAF, 0).ecx
}

/// The virtualization extension leaf's `ECX`, for a processor known to have
/// the extension.
fn svm_ecx() -> u32 {
    cpuid_count(SVM_LEAF, 0).ecx
}

/// The leaf of the extended feature identifiers.
const EXTENDED_FEATURES_LEAF: u32 = 0x8000_0001;

/// The virtualization extension's leaf.
const SVM_LEAF: u32 = 0x8000_000A;

#[cfg(test)]
mod tests {
    //! The fold every mask is built with: what is always there, plus each bit
    //! whose feature is present and none whose feature is not.

    use super::granted;

    #[test]
    fn only_present_features_grant_their_bits() {
        assert_eq!(granted(1, [(2, true), (4, false), (8, true)]), 0b1011);
        assert_eq!(granted(0, [(2, false)]), 0);
        assert_eq!(granted(0x100, []), 0x100);
    }
}
