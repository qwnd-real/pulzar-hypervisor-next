//! What this processor's performance monitoring offers, read once.
//!
//! Every processor of the machine is the same model, so one description serves
//! all of them; it is read on the processor that installs this crate, before
//! any guest runs.

use bitflags::bitflags;
use processor::SvmFeatures;
use spin::Once;

use crate::hardware::{self, Register};

/// The most core counters the architecture defines: six with the extended
/// set, and six bits of the global registers.
pub(crate) const COUNTERS: usize = 6;

/// The counters there are without the extended set.
const LEGACY_COUNTERS: usize = 4;

bitflags! {
    /// The parts of performance monitoring a machine may or may not have.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct Facilities: u8 {
        /// The extended set of selects and counters, which is where the fifth
        /// and sixth live and which the first four alias.
        const EXTENDED = 1 << 0;
        /// The global control and status registers.
        const GLOBAL = 1 << 1;
        /// The retired-instructions counter.
        const INSTRUCTIONS = 1 << 2;
        /// The processor keeping a guest's counters in its control block.
        const VIRTUALIZED = 1 << 3;
    }
}

/// What the machine's performance monitoring is.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Machine {
    /// How many core counters there are.
    pub(crate) counters: usize,
    /// Which parts of it there are.
    pub(crate) facilities: Facilities,
    /// The largest count a counter holds: one more overflows it.
    pub(crate) limit: u64,
}

impl Machine {
    /// Whether the extended set of selects and counters exists.
    pub(crate) const fn extended(&self) -> bool {
        self.facilities.contains(Facilities::EXTENDED)
    }

    /// Whether the global control and status registers exist.
    pub(crate) const fn global(&self) -> bool {
        self.facilities.contains(Facilities::GLOBAL)
    }

    /// Whether the retired-instructions counter exists.
    pub(crate) const fn instructions(&self) -> bool {
        self.facilities.contains(Facilities::INSTRUCTIONS)
    }

    /// Whether the processor keeps a guest's counters in its control block.
    pub(crate) const fn virtualized(&self) -> bool {
        self.facilities.contains(Facilities::VIRTUALIZED)
    }

    /// The counter indices this machine has.
    pub(crate) fn indices(&self) -> core::ops::Range<usize> {
        0..self.counters
    }

    /// The global registers' bits for every counter this machine has.
    pub(crate) fn all(&self) -> u64 {
        (1 << self.counters) - 1
    }
}

/// The description, once read.
static MACHINE: Once<Machine> = Once::new();

/// The description, read on first use.
pub(crate) fn machine() -> &'static Machine {
    MACHINE.call_once(read)
}

/// Reads what the processor reports.
fn read() -> Machine {
    let extended_limit = processor::cpuid(EXTENDED_LIMIT, 0).eax;
    let leaf = |leaf: u32| (extended_limit >= leaf).then(|| processor::cpuid(leaf, 0));
    let extended =
        leaf(EXTENDED_FEATURES).is_some_and(|result| result.ecx & PERF_CTR_EXT_CORE != 0);
    let monitoring = leaf(PERFORMANCE_MONITORING);
    let global = monitoring.is_some_and(|result| result.eax & PERF_MON_V2 != 0);
    let counters = match monitoring {
        // The leaf's count, where it gives one, never past what the global
        // registers can name.
        Some(result) if global && result.ebx & NUM_PERF_CTR_CORE != 0 => {
            (result.ebx & NUM_PERF_CTR_CORE) as usize
        }
        _ if extended => COUNTERS,
        _ => LEGACY_COUNTERS,
    }
    .min(COUNTERS);
    let instructions = leaf(ADDRESS_SIZES).is_some_and(|result| result.ebx & INST_RET_CNT_MSR != 0);
    let virtualized =
        processor::svm().is_some_and(|svm| svm.features.contains(SvmFeatures::PMC_VIRTUALIZATION));
    let mut facilities = Facilities::empty();
    facilities.set(Facilities::EXTENDED, extended);
    facilities.set(Facilities::GLOBAL, global);
    facilities.set(Facilities::INSTRUCTIONS, instructions);
    facilities.set(Facilities::VIRTUALIZED, virtualized);
    let mut machine = Machine {
        counters,
        facilities,
        limit: 0,
    };
    machine.limit = limit(&machine);
    machine
}

/// What the first counter keeps of a write of all ones, which is the largest
/// count it holds.
///
/// The architecture leaves a counter's width to the implementation, so it is
/// asked of the counter itself — and put back as it was, because firmware may
/// have left it counting.
fn limit(machine: &Machine) -> u64 {
    let counter = Register::Counter(0);
    let kept = hardware::read(machine, counter);
    hardware::write(machine, counter, u64::MAX);
    let limit = hardware::read(machine, counter);
    hardware::write(machine, counter, kept);
    limit
}

/// The leaf reporting the highest extended leaf.
const EXTENDED_LIMIT: u32 = 0x8000_0000;

/// The extended feature leaf.
const EXTENDED_FEATURES: u32 = 0x8000_0001;

/// `CPUID Fn8000_0001_ECX[PerfCtrExtCore]`.
const PERF_CTR_EXT_CORE: u32 = 1 << 23;

/// The leaf that reports the address sizes, and with them the
/// retired-instructions counter.
const ADDRESS_SIZES: u32 = 0x8000_0008;

/// `CPUID Fn8000_0008_EBX[InstRetCntMsr]`.
const INST_RET_CNT_MSR: u32 = 1 << 1;

/// The performance-monitoring leaf.
const PERFORMANCE_MONITORING: u32 = 0x8000_0022;

/// `CPUID Fn8000_0022_EAX[PerfMonV2]`.
const PERF_MON_V2: u32 = 1 << 0;

/// `CPUID Fn8000_0022_EBX[NumPerfCtrCore]`.
const NUM_PERF_CTR_CORE: u32 = 0xF;
