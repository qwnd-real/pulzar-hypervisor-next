//! How the guest discovers the interface: the hypervisor leaves of `CPUID`.
//!
//! The hypervisor-present bit of leaf 1 sends software to leaf `0x4000_0000`,
//! which names the vendor and the highest leaf, and to `0x4000_0001`, whose
//! interface signature is what every decision is to be made on. "Hv#1" says
//! the leaves up to `0x4000_00FF` mean what this specification says, and that
//! the guest identity, hypercall and processor index registers exist.
//!
//! What the rest say is what this hypervisor carries out, and nothing more: a
//! privilege announces registers that are answered, a recommendation is one
//! that holds on this machine, and a nested enlightenment is one the guest's
//! guests are run with. A hypervisor told of a feature uses it, and one it is
//! not told of it does without.
//!
//! # What is recommended, and why
//!
//! Every processor of the guest is a processor of the machine, running nothing
//! else, so the guest is never descheduled behind its own back:
//!
//! - No core sharing beyond what the topology says: the guest's processors are
//!   the machine's, with the machine's topology.
//! - Never to notify a long spin: there is no other guest to give the time to.
//!
//! Nothing that replaces an instruction with a call is recommended. The
//! guest's interrupts are delivered by hardware where it can, and an
//! interprocessor interrupt to a running processor then costs no exit, where a
//! call to send it, or to flush the translations it would have flushed, would.

use processor::CpuidResult;

/// The first leaf of the range the interface answers.
pub const FIRST: u32 = 0x4000_0000;

/// The last leaf of that range.
pub const LAST: u32 = 0x4000_00FF;

/// The leaf naming the vendor and the highest leaf.
pub const VENDOR_AND_MAXIMUM: u32 = FIRST;

/// The leaf naming the interface.
pub const INTERFACE: u32 = 0x4000_0001;

/// The leaf naming the hypervisor's version.
pub const VERSION: u32 = 0x4000_0002;

/// The leaf of the guest's privileges and the features they reach.
pub const FEATURES: u32 = 0x4000_0003;

/// The leaf of what the guest is recommended to do.
pub const RECOMMENDATIONS: u32 = 0x4000_0004;

/// The leaf of the implementation's limits.
pub const LIMITS: u32 = 0x4000_0005;

/// The leaf of the machine's features the hypervisor uses.
pub const HARDWARE: u32 = 0x4000_0006;

/// The leaf of the enlightenments a nested hypervisor is offered, which is
/// the highest leaf answered.
pub const NESTED: u32 = 0x4000_000A;

/// The vendor the first leaf names.
///
/// This hypervisor's own: the interface signature is what software decides
/// on, and the vendor is for reports.
pub const VENDOR: [u8; 12] = *b"Pulzar Hv\0\0\0";

/// The interface signature, "Hv#1".
pub const SIGNATURE: u32 = u32::from_le_bytes(*b"Hv#1");

/// The spin count that means a long spin is never to be notified.
pub const NEVER_NOTIFY: u32 = u32::MAX;

bitflags::bitflags! {
    /// The guest's privileges: which of the interface's registers and calls
    /// it may use. The low half is the feature leaf's accumulator, the high
    /// half its base register.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Privileges: u64 {
        /// The local interrupt controller's end-of-interrupt, command and task
        /// priority registers, and the processor assist page.
        const APIC_MSRS = 1 << 4;
        /// The guest identity and hypercall registers.
        const HYPERCALL_MSRS = 1 << 5;
        /// The processor index register.
        const VP_INDEX = 1 << 6;
        /// The timestamp counter's and the local timer's frequencies.
        const FREQUENCY_MSRS = 1 << 11;
        /// The migration notification and timestamp counter emulation
        /// registers.
        const REENLIGHTENMENT = 1 << 13;
        /// The register that says whether the timestamp counter is reported
        /// invariant.
        const TSC_INVARIANT = 1 << 15;
    }
}

bitflags::bitflags! {
    /// What the feature leaf's data register says is available.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Features: u32 {
        /// The two frequency registers.
        const FREQUENCY_MSRS = 1 << 8;
    }
}

bitflags::bitflags! {
    /// What the guest is recommended to do: the recommendation leaf's
    /// accumulator.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Recommendations: u32 {
        /// Watchdogs that rely on timely interrupts are to be relaxed.
        const RELAXED_TIMING = 1 << 5;
        /// The reporting hypervisor runs within another hypervisor's partition.
        const NESTED = 1 << 12;
        /// No two processors share a core unless the topology says they are
        /// threads of one.
        const NO_NONARCHITECTURAL_CORE_SHARING = 1 << 18;
    }
}

bitflags::bitflags! {
    /// The machine's features the hypervisor uses: the hardware leaf's
    /// accumulator.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Hardware: u32 {
        /// Register permission maps.
        const MSR_BITMAPS = 1 << 1;
        /// Nested page tables.
        const SECOND_LEVEL_TRANSLATION = 1 << 3;
    }
}

bitflags::bitflags! {
    /// The enlightenments a nested hypervisor is offered: the nested leaf's
    /// accumulator. No enlightened control structure version is in its low
    /// half, which is Intel's alone.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Nested: u32 {
        /// Its guests' calls that flush their translations are answered
        /// underneath it.
        const DIRECT_FLUSH = 1 << 17;
        /// The calls that flush its guests' nested translations.
        const GUEST_MAPPING_FLUSH = 1 << 18;
        /// The register permission map is unchanged where a clean bit says so.
        const MSR_BITMAP = 1 << 19;
        /// Flushing an address space identifier flushes only the translations
        /// of its linear addresses; the nested ones are flushed by call.
        const ENLIGHTENED_TLB = 1 << 22;
    }
}

/// What the answers depend on of the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Machine {
    /// How many processors the guest has.
    pub processors: u32,
    /// The machine's physical address width, in bits.
    pub physical_bits: u8,
    /// Whether the timestamp counter's and the local timer's frequencies are
    /// known, and so whether their registers are offered.
    pub frequencies: bool,
}

/// Whether `leaf` is one this interface answers.
#[must_use]
pub const fn claims(leaf: u32) -> bool {
    leaf >= FIRST && leaf <= LAST
}

/// The answer to leaf `leaf` of the range, on `machine`.
///
/// Every leaf of the range above [`NESTED`] is answered with zeroes, as are
/// the ones below it that describe nothing offered here.
#[must_use]
pub fn answer(leaf: u32, machine: &Machine) -> CpuidResult {
    let [eax, ebx, ecx, edx] = match leaf {
        VENDOR_AND_MAXIMUM => {
            let [b0, b1, b2, b3, c0, c1, c2, c3, d0, d1, d2, d3] = VENDOR;
            [
                NESTED,
                u32::from_le_bytes([b0, b1, b2, b3]),
                u32::from_le_bytes([c0, c1, c2, c3]),
                u32::from_le_bytes([d0, d1, d2, d3]),
            ]
        }
        INTERFACE => [SIGNATURE, 0, 0, 0],
        VERSION => [0, (version(MAJOR) << u16::BITS) | version(MINOR), 0, 0],
        FEATURES => {
            let privileges = privileges(machine);
            let features = if machine.frequencies {
                Features::FREQUENCY_MSRS
            } else {
                Features::empty()
            };
            let [a0, a1, a2, a3, b0, b1, b2, b3] = privileges.bits().to_le_bytes();
            [
                u32::from_le_bytes([a0, a1, a2, a3]),
                u32::from_le_bytes([b0, b1, b2, b3]),
                0,
                features.bits(),
            ]
        }
        RECOMMENDATIONS => [
            Recommendations::NO_NONARCHITECTURAL_CORE_SHARING.bits(),
            NEVER_NOTIFY,
            u32::from(machine.physical_bits) & PHYSICAL_BITS,
            0,
        ],
        LIMITS => [machine.processors, machine.processors, 0, 0],
        HARDWARE => [
            (Hardware::MSR_BITMAPS | Hardware::SECOND_LEVEL_TRANSLATION).bits(),
            0,
            0,
            0,
        ],
        // Diagnostic: no direct flush, which needs the processor assist
        // page the controller privilege is withheld with.
        NESTED => [
            (Nested::GUEST_MAPPING_FLUSH | Nested::MSR_BITMAP | Nested::ENLIGHTENED_TLB).bits(),
            0,
            0,
            0,
        ],
        _ => [0; 4],
    };
    CpuidResult { eax, ebx, ecx, edx }
}

/// Removes the nesting indicator, depth and relaxed-timing recommendation from
/// a guest hypervisor's answer to its own guest, preserving every capability
/// and other recommendation.
#[must_use]
pub const fn without_nesting(leaf: u32, mut answer: CpuidResult) -> CpuidResult {
    match leaf {
        RECOMMENDATIONS => {
            answer.eax &= !Recommendations::NESTED
                .union(Recommendations::RELAXED_TIMING)
                .bits();
        }
        HARDWARE => answer.eax &= !HYPERVISOR_LEVEL,
        _ => {}
    }
    answer
}

/// The guest's privileges on `machine`.
#[must_use]
pub fn privileges(machine: &Machine) -> Privileges {
    // Diagnostic: the controller registers and the assist page withheld.
    let mut privileges = Privileges::HYPERCALL_MSRS
        | Privileges::VP_INDEX
        | Privileges::REENLIGHTENMENT
        | Privileges::TSC_INVARIANT;
    if machine.frequencies {
        privileges |= Privileges::FREQUENCY_MSRS;
    }
    privileges
}

/// The bits of the recommendation leaf's count register the physical address
/// width takes.
const PHYSICAL_BITS: u32 = 0x7F;

/// The hardware leaf's accumulator bits that encode the hypervisor's depth.
const HYPERVISOR_LEVEL: u32 = 0xF << 10;

/// This hypervisor's major version, as the version leaf reports it.
const MAJOR: &str = env!("CARGO_PKG_VERSION_MAJOR");

/// Its minor version.
const MINOR: &str = env!("CARGO_PKG_VERSION_MINOR");

/// The sixteen-bit version field a version number spells, or zero for one
/// that does not fit.
fn version(digits: &str) -> u32 {
    digits.parse::<u16>().map_or(0, u32::from)
}

#[cfg(test)]
mod tests {
    //! Every leaf of the range, against a machine with and without known
    //! frequencies.

    use super::{
        FEATURES, FIRST, HARDWARE, INTERFACE, LAST, LIMITS, Machine, NESTED, NEVER_NOTIFY,
        Privileges, RECOMMENDATIONS, Recommendations, SIGNATURE, VENDOR, VENDOR_AND_MAXIMUM,
        answer, claims, version, without_nesting,
    };

    const MACHINE: Machine = Machine {
        processors: 16,
        physical_bits: 48,
        frequencies: true,
    };

    #[test]
    fn the_range_is_claimed_and_nothing_around_it() {
        assert!(claims(FIRST) && claims(LAST) && claims(NESTED));
        assert!(!claims(FIRST - 1) && !claims(LAST + 1));
    }

    #[test]
    fn discovery_names_the_vendor_the_maximum_and_hv1() {
        let vendor = answer(VENDOR_AND_MAXIMUM, &MACHINE);
        assert_eq!(vendor.eax, NESTED);
        let mut named = [0; 12];
        named[..4].copy_from_slice(&vendor.ebx.to_le_bytes());
        named[4..8].copy_from_slice(&vendor.ecx.to_le_bytes());
        named[8..].copy_from_slice(&vendor.edx.to_le_bytes());
        assert_eq!(named, VENDOR);
        assert_eq!(answer(INTERFACE, &MACHINE).eax, 0x3123_7648);
        assert_eq!(SIGNATURE, 0x3123_7648);
    }

    #[test]
    fn the_interface_registers_are_offered_without_controller_privileges() {
        for frequencies in [false, true] {
            let machine = Machine {
                frequencies,
                ..MACHINE
            };
            let features = answer(FEATURES, &machine);
            let privileges = Privileges::from_bits_retain(
                u64::from(features.eax) | (u64::from(features.ebx) << 32),
            );
            assert!(privileges.contains(
                Privileges::HYPERCALL_MSRS
                    | Privileges::VP_INDEX
                    | Privileges::REENLIGHTENMENT
                    | Privileges::TSC_INVARIANT
            ));
            assert!(!privileges.contains(Privileges::APIC_MSRS));
            assert_eq!(privileges.contains(Privileges::FREQUENCY_MSRS), frequencies);
            assert_eq!(features.edx & (1 << 8) != 0, frequencies);
            assert_eq!(features.ebx, 0, "no partition privilege of any kind");
            assert_eq!(
                features.edx & (1 << 4),
                0,
                "no fast input in vector registers"
            );
        }
    }

    #[test]
    fn recommendations_replace_no_instruction_with_a_call() {
        let recommended = answer(RECOMMENDATIONS, &MACHINE);
        assert_eq!(recommended.eax, 1 << 18);
        assert_eq!(recommended.eax & Recommendations::RELAXED_TIMING.bits(), 0);
        assert_eq!(recommended.ebx, NEVER_NOTIFY);
        assert_eq!(recommended.ecx, 48);
        assert_eq!(recommended.eax & (1 << 14), 0, "no enlightened VMCS on AMD");
    }

    #[test]
    fn limits_hardware_and_nested_enlightenments() {
        let limits = answer(LIMITS, &MACHINE);
        assert_eq!((limits.eax, limits.ebx), (16, 16));
        assert_eq!(answer(HARDWARE, &MACHINE).eax, (1 << 1) | (1 << 3));
        let nested = answer(NESTED, &MACHINE);
        assert_eq!(nested.eax, (1 << 18) | (1 << 19) | (1 << 22));
        assert_eq!(nested.eax & (1 << 17), 0, "no direct flush");
        assert_eq!(nested.eax & 0xFFFF, 0, "no enlightened VMCS version");
    }

    #[test]
    fn leaves_past_the_maximum_are_empty() {
        for leaf in [0x4000_0007, 0x4000_0009, NESTED + 1, LAST] {
            let empty = answer(leaf, &MACHINE);
            assert_eq!([empty.eax, empty.ebx, empty.ecx, empty.edx], [0; 4]);
        }
    }

    #[test]
    fn versions_are_read_as_decimal() {
        assert_eq!(version("0"), 0);
        assert_eq!(version("17"), 17);
        assert_eq!(version("70000"), 0, "wider than the field");
    }

    #[test]
    fn nesting_and_relaxed_timing_are_removed_without_changing_capabilities() {
        for (leaf, original, expected) in [
            (RECOMMENDATIONS, 0x0094_1D3C, 0x0094_0D1C),
            (RECOMMENDATIONS, 0x0094_0D3C, 0x0094_0D1C),
            (HARDWARE, 0x081E_040E, 0x081E_000E),
            (FEATURES, u32::MAX, u32::MAX),
        ] {
            let original = processor::CpuidResult {
                eax: original,
                ebx: 0x1234_5678,
                ecx: 0x8765_4321,
                edx: u32::MAX,
            };
            let expected = processor::CpuidResult {
                eax: expected,
                ..original
            };
            assert_eq!(without_nesting(leaf, original), expected);
            assert_eq!(without_nesting(leaf, expected), expected);
        }
    }

    #[test]
    fn only_nesting_and_relaxed_timing_are_removed_across_the_interface() {
        for leaf in FIRST..=LAST {
            let mask = match leaf {
                RECOMMENDATIONS => (1 << 12) | (1 << 5),
                HARDWARE => 0xF << 10,
                _ => 0,
            };
            for bit in 0..u32::BITS {
                let original = processor::CpuidResult {
                    eax: 1 << bit,
                    ebx: u32::MAX,
                    ecx: u32::MAX,
                    edx: u32::MAX,
                };
                assert_eq!(
                    without_nesting(leaf, original),
                    processor::CpuidResult {
                        eax: original.eax & !mask,
                        ..original
                    }
                );
            }
        }
    }
}
