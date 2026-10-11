//! The machine's own numbers, as they travel to a reader at either level.
//!
//! How long the hypervisor has been running and by what clock, how many exits
//! the calling processor has taken and of which kind, how many hypercalls have
//! been answered and how, how many exits the guest's own guests have taken on
//! the same processor, and how much of the physical memory reserved for the
//! hypervisor is in use.
//!
//! # Whose numbers
//!
//! The exit counts are the calling processor's own. Each processor counts its
//! exits in state only its own exit path touches, which is what keeps the
//! count off every other processor's cache lines, and is also why no other
//! processor's count can be read here without stopping it. The header says
//! which processor answered, so a reader that wants the machine runs the call
//! once on each.
//!
//! The hypercall counts are the machine's: they are kept where every
//! processor's calls are counted together, because nothing about a call
//! belongs to the processor it happened to arrive on.
//!
//! So is the memory. The chunk the hypervisor owns is one region and the
//! allocator over it is one allocator, so every processor's call answers the
//! same numbers.

use bitflags::bitflags;

use crate::{
    Dump, STATUSES, Wire,
    dump::{DumpHeader, UNKNOWN},
};

/// The machine's own numbers.
///
/// The answer to [`Command::MACHINE_DUMP`](crate::Command::MACHINE_DUMP).
#[derive(Debug)]
#[repr(C)]
pub struct MachineDump {
    /// What this is, and which of the sections below hold anything.
    pub header: DumpHeader<MachinePresent>,
    /// How long the hypervisor has been running, by what clock.
    pub time: Time,
    /// How many exits the calling processor's guest has taken.
    pub exits: Exits,
    /// How the machine's hypercalls have been answered.
    pub hypercalls: Hypercalls,
    /// How many exits the guest's own guests have taken on the calling
    /// processor.
    pub nested: NestedExits,
    /// How much of the physical memory reserved for the hypervisor is in use.
    pub memory: Memory,
    /// The calling processor's exits by the code they report, for every code
    /// below [`MACHINE_CODES`], indexed by the code.
    pub codes: [u64; MACHINE_CODES],
    /// Its exits reporting a code at or above that, each beside its code, as
    /// many as [`Exits::sparse_entries`] says.
    pub sparse: [SparseCount; SPARSE_CODES],
}

impl MachineDump {
    /// A buffer with nothing in it, which is what a caller passes in.
    ///
    /// Zeroed for the reasons [`ApicDump::zeroed`](crate::ApicDump::zeroed)
    /// is.
    #[must_use]
    pub fn zeroed() -> Self {
        Self {
            header: DumpHeader::default(),
            time: Time::default(),
            exits: Exits::default(),
            hypercalls: Hypercalls::default(),
            nested: NestedExits::default(),
            memory: Memory::default(),
            codes: [0; MACHINE_CODES],
            sparse: [SparseCount::default(); SPARSE_CODES],
        }
    }
}

impl Dump for MachineDump {
    type Present = MachinePresent;

    /// `"PULZMACH"`.
    const MAGIC: u64 = u64::from_le_bytes(*b"PULZMACH");

    fn header(&self) -> &DumpHeader<MachinePresent> {
        &self.header
    }
}

impl Wire for DumpHeader<MachinePresent> {}

/// How long the hypervisor has been running, and by what clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Time {
    /// What is true of the clock.
    pub flags: TimeFlags,
    /// Nanoseconds since the clock was installed, measured from the reading
    /// the installing processor took.
    pub uptime_nanos: u64,
    /// Nanoseconds since the Unix epoch, where [`TimeFlags::WALL`]: firmware's
    /// reading at boot, counted forward.
    pub wall_nanos: u64,
    /// The calling processor's own timestamp counter, read as the call was
    /// answered, in the machine's domain rather than any guest's.
    pub timestamp: u64,
    /// How fast the clock's counter counts, in ticks per second.
    pub frequency: u64,
    /// Which counter the clock keeps time with, as [`ClockSource`] encodes
    /// it.
    pub source: u32,
    /// How many bits of that counter advance, and so where it wraps.
    pub bits: u32,
}

impl Wire for Time {}

/// How many exits the calling processor's guest has taken since that
/// processor entered it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Exits {
    /// Every exit, of every code.
    pub total: u64,
    /// How many of [`MachineDump::sparse`] hold a code.
    pub sparse_entries: u64,
}

impl Wire for Exits {}

/// How the machine's hypercalls have been answered, by the status each was
/// answered with.
///
/// Every processor's calls, at either level of guest. A `VMMCALL` that is not
/// this interface's is not a hypercall and is counted nowhere here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Hypercalls {
    /// How many were answered with each [`Status`](crate::Status), indexed by
    /// the status's word: the first is the calls served, and every other one a
    /// kind of refusal.
    pub answered: [u64; STATUSES],
}

impl Wire for Hypercalls {}

/// How many exits the guest's own guests have taken on the calling processor
/// since it started, and where they went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct NestedExits {
    /// Every exit of a guest's guest.
    pub total: u64,
    /// Of those, handed to the guest.
    pub reflected: u64,
    /// Answered by this hypervisor.
    pub answered: u64,
    /// Answered by nothing.
    pub unanswered: u64,
}

impl Wire for NestedExits {}

/// How much of the physical memory reserved for the hypervisor is in use.
///
/// The hypervisor owns one region of physical memory — the chunk firmware
/// reserved for it — and everything it allocates for itself, for the
/// description of a guest's memory and for the structures a guest's guests run
/// with comes out of that region. So how much of it has been handed out is the
/// whole of what says how close the hypervisor is to having nowhere to put
/// anything.
///
/// The four counts always sum: what is reserved is the metadata at the front of
/// the chunk, which the frame allocator never has, plus what it has handed out,
/// plus what it has not. A reader that finds them disagreeing is reading a dump
/// this build did not write.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Memory {
    /// Bytes of physical memory reserved for the hypervisor.
    pub reserved_bytes: u64,
    /// Of them, the bytes of metadata at the front of the chunk.
    pub metadata_bytes: u64,
    /// Of them, the bytes of frames the allocator has handed out.
    pub allocated_bytes: u64,
    /// Of them, the bytes of frames it has not.
    pub free_bytes: u64,
}

impl Wire for Memory {}

/// One exit code above the dense range, and how often it was reported.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct SparseCount {
    /// The exit code, whole.
    pub code: u64,
    /// How many exits reported it.
    pub count: u64,
}

impl Wire for [SparseCount; SPARSE_CODES] {}

bitflags! {
    /// Which sections of a machine dump hold anything.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct MachinePresent: u64 {
        /// The clock was installed and read.
        const TIME = 1 << 0;
        /// The calling processor's exit counts, by code, were read.
        const EXITS = 1 << 1;
        /// The machine's hypercall counts were read.
        const HYPERCALLS = 1 << 2;
        /// The guest may run guests of its own, and their exit counts on the
        /// calling processor were read.
        const NESTED = 1 << 3;
        /// The memory reserved for the hypervisor was read.
        const MEMORY = 1 << 4;
    }

    /// What is true of the clock.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct TimeFlags: u64 {
        /// Firmware reported the time at boot, so there is a wall clock.
        const WALL = 1 << 0;
    }
}

/// Which counter the hypervisor keeps time with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum ClockSource {
    /// The processor's own timestamp counter, measured against a reference
    /// once at boot.
    Tsc = 0,
    /// The main counter of a high precision event timer.
    Hpet = 1,
    /// The ACPI power management timer.
    PmTimer = 2,
}

impl ClockSource {
    /// The counter a word names, or `None` for an encoding this ABI does not
    /// define.
    #[must_use]
    pub const fn from_word(word: u32) -> Option<Self> {
        Some(match word {
            0 => Self::Tsc,
            1 => Self::Hpet,
            2 => Self::PmTimer,
            _ => return None,
        })
    }

    /// The word this counter travels as.
    #[must_use]
    pub const fn word(self) -> u32 {
        self as u32
    }

    /// What to call it in a report.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Tsc => "timestamp counter",
            Self::Hpet => "hpet",
            Self::PmTimer => "power management timer",
        }
    }
}

/// How many exit codes a machine dump counts one by one: every code below the
/// architecture's sparse range.
pub const MACHINE_CODES: usize = 0x100;

/// How many codes at or above [`MACHINE_CODES`] a machine dump carries.
pub const SPARSE_CODES: usize = 8;

/// Every section is a padding-free run of unsigned integers — the sum of its
/// fields — which is what makes [`Wire`] sound for it.
const _: () = assert!(
    size_of::<DumpHeader<MachinePresent>>() == 40
        && size_of::<Time>() == 48
        && size_of::<Exits>() == 16
        && size_of::<Hypercalls>() == STATUSES * 8
        && size_of::<NestedExits>() == 32
        && size_of::<Memory>() == 32
        && size_of::<SparseCount>() == 16,
    "a section of the machine dump has changed size, so its fields no longer pack without padding",
);

/// And the dump is its sections with nothing between them.
const _: () = assert!(
    size_of::<MachineDump>()
        == size_of::<DumpHeader<MachinePresent>>()
            + size_of::<Time>()
            + size_of::<Exits>()
            + size_of::<Hypercalls>()
            + size_of::<NestedExits>()
            + size_of::<Memory>()
            + MACHINE_CODES * size_of::<u64>()
            + SPARSE_CODES * size_of::<SparseCount>()
        && align_of::<MachineDump>() as u64 == crate::ALIGNMENT,
    "the machine dump has padding between its sections, or is aligned other than a buffer must be",
);

/// The marker for an unread header field is not a clock source.
const _: () = assert!(
    ClockSource::from_word(UNKNOWN).is_none(),
    "the marker for an unread field names a clock",
);

#[cfg(test)]
mod tests {
    //! A header a reader can tell from its own zeroes, a name for every clock,
    //! and bytes that are the sections they claim to be.

    use super::{
        ClockSource, MachineDump, MachinePresent, Memory, SPARSE_CODES, SparseCount, Time,
    };
    use crate::{Dump, DumpHeader, Mismatch, Wire};

    #[test]
    fn a_written_header_is_the_one_this_build_reads() {
        let mut dump = MachineDump::zeroed();
        assert_eq!(dump.validate(), Err(Mismatch::Magic { magic: 0 }));
        dump.header = DumpHeader::new::<MachineDump>(MachinePresent::all(), 0, 1, 3, 2);
        assert_eq!(dump.validate(), Ok(()));
    }

    #[test]
    fn every_clock_round_trips() {
        for source in [ClockSource::Tsc, ClockSource::Hpet, ClockSource::PmTimer] {
            assert_eq!(ClockSource::from_word(source.word()), Some(source));
            assert!(!source.name().is_empty());
        }
    }

    #[test]
    fn a_section_travels_as_exactly_its_own_bytes() {
        assert_eq!(Time::default().wire().len(), size_of::<Time>());
        assert_eq!(Memory::default().wire().len(), size_of::<Memory>());
        assert_eq!(
            [SparseCount::default(); SPARSE_CODES].wire().len(),
            SPARSE_CODES * size_of::<SparseCount>()
        );
    }
}
