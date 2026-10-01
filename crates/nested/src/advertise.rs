//! What the guest is told the virtualization extension can do.
//!
//! A guest that runs guests of its own learns what it may put in their control
//! blocks from `CPUID`, and it will use everything it is told of. So the answer
//! is not the machine's: it is the features this hypervisor carries out for the
//! guest's guests in full, of those the machine has. A feature left out is one
//! the guest must be able to live without, which is a far better failure than a
//! feature it was told of and does not get.
//!
//! The answer is computed once, from the machine's own, and depends on nothing
//! that changes while the guest runs.

use processor::{CpuidResult, Svm, SvmFeatures};

/// The features of the extension the guest may be told of, where the machine
/// has them.
///
/// The address of the instruction after an intercepted one, the control block's
/// clean field, flushing one address space at a time, and the decode assists:
/// each describes fields of a control block the processor fills in for the
/// guest's guests exactly as it would for the guest, and that this hypervisor
/// carries across in both directions.
pub const ADVERTISABLE: SvmFeatures = SvmFeatures::NEXT_RIP
    .union(SvmFeatures::VMCB_CLEAN)
    .union(SvmFeatures::FLUSH_BY_ASID)
    .union(SvmFeatures::DECODE_ASSISTS);

/// The `CPUID` leaf describing the extension.
pub const SVM_LEAF: u32 = 0x8000_000A;

/// The `CPUID` leaf of extended processor features, which announces the
/// extension and the measured launch beside it.
pub const EXTENDED_FEATURES_LEAF: u32 = 0x8000_0001;

/// The measured-launch bit of [`EXTENDED_FEATURES_LEAF`]'s `ECX`, which the
/// guest is never told of: the launch hands the machine to a measured image,
/// which no guest may do.
pub const SKINIT: u32 = 1 << 12;

/// The guest's view of the extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Advertised {
    revision: u8,
    asids: u32,
    features: SvmFeatures,
}

impl Advertised {
    /// The view of a machine whose extension is `host`, with `asids` address
    /// space identifiers for the guest's guests — the guest's own counted
    /// among them, as the processor counts the host's.
    #[must_use]
    pub const fn new(host: &Svm, asids: u32) -> Self {
        Self {
            revision: host.revision,
            asids,
            features: host.features.intersection(ADVERTISABLE),
        }
    }

    /// The features the guest is told of.
    #[must_use]
    pub const fn features(&self) -> SvmFeatures {
        self.features
    }

    /// How many address space identifiers the guest is told of.
    #[must_use]
    pub const fn asids(&self) -> u32 {
        self.asids
    }

    /// Rewrites the machine's answer to `CPUID` leaf `leaf` into the guest's.
    ///
    /// The extension's own leaf is replaced whole: the machine's revision, the
    /// guest's identifier count, no feature in its count register — the
    /// extended interrupt controller's and the ones that follow it are not
    /// offered — and the guest's features in its feature register. The
    /// extended features lose the measured launch. Every other leaf is left
    /// as the machine answered it.
    pub fn answer(&self, leaf: u32, answer: &mut CpuidResult) {
        match leaf {
            SVM_LEAF => {
                *answer = CpuidResult {
                    eax: u32::from(self.revision),
                    ebx: self.asids,
                    ecx: 0,
                    edx: feature_word(self.features),
                };
            }
            EXTENDED_FEATURES_LEAF => answer.ecx &= !SKINIT,
            _ => {}
        }
    }
}

/// The extension leaf's feature register for `features`.
///
/// Every advertisable feature is a bit of that register, below the one feature
/// of the count register the processor's feature set carries above it.
#[expect(
    clippy::cast_possible_truncation,
    reason = "every advertisable feature is in the low half, which is the feature register"
)]
const fn feature_word(features: SvmFeatures) -> u32 {
    features.bits() as u32
}

const _: () = assert!(
    ADVERTISABLE.bits() >> u32::BITS == 0,
    "every feature the guest may be told of is one of the leaf's feature register",
);

#[cfg(test)]
mod tests {
    //! The view against a machine with every feature and one with none, and
    //! the two leaves it rewrites against the ones it leaves alone.

    use processor::{CpuidResult, MemoryEncryption, Svm, SvmFeatures};

    use super::{ADVERTISABLE, Advertised, EXTENDED_FEATURES_LEAF, SKINIT, SVM_LEAF};

    /// A machine with revision 1, 32 768 identifiers and these features.
    fn machine(features: SvmFeatures) -> Svm {
        Svm {
            revision: 1,
            asids: 0x8000,
            features,
            encryption: MemoryEncryption::empty(),
        }
    }

    /// A raw answer with every bit set.
    const FULL: CpuidResult = CpuidResult {
        eax: u32::MAX,
        ebx: u32::MAX,
        ecx: u32::MAX,
        edx: u32::MAX,
    };

    #[test]
    fn the_guest_is_told_of_the_advertisable_features_the_machine_has() {
        assert_eq!(
            Advertised::new(&machine(SvmFeatures::all()), 16).features(),
            ADVERTISABLE
        );
        assert_eq!(
            Advertised::new(&machine(SvmFeatures::empty()), 16).features(),
            SvmFeatures::empty()
        );
        let some = SvmFeatures::NEXT_RIP | SvmFeatures::AVIC | SvmFeatures::NESTED_PAGING;
        assert_eq!(
            Advertised::new(&machine(some), 16).features(),
            SvmFeatures::NEXT_RIP
        );
    }

    #[test]
    fn the_extension_leaf_is_replaced_whole() {
        let advertised = Advertised::new(&machine(SvmFeatures::all()), 16);
        let mut answer = FULL;
        advertised.answer(SVM_LEAF, &mut answer);
        assert_eq!(
            answer,
            CpuidResult {
                eax: 1,
                ebx: 16,
                ecx: 0,
                edx: (1 << 3) | (1 << 5) | (1 << 6) | (1 << 7),
            }
        );
    }

    #[test]
    fn the_measured_launch_is_withheld_and_other_leaves_are_untouched() {
        let advertised = Advertised::new(&machine(SvmFeatures::all()), 16);
        let mut answer = FULL;
        advertised.answer(EXTENDED_FEATURES_LEAF, &mut answer);
        assert_eq!(answer.ecx, !SKINIT);
        assert_eq!(
            (answer.eax, answer.ebx, answer.edx),
            (u32::MAX, u32::MAX, u32::MAX)
        );

        let mut answer = FULL;
        advertised.answer(1, &mut answer);
        assert_eq!(answer, FULL);
    }
}
