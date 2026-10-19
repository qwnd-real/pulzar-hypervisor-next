//! What the hypervisor learns of a Windows kernel, and how a tool tells it
//! where to look.
//!
//! The hypervisor knows nothing of a kernel's structures: where in them a field
//! sits changes with every build. So a tool inside the guest reads the offsets
//! out of the kernel's own symbols and hands them over once, as an
//! [`NtosLayout`], and the hypervisor reads the guest's memory by them from
//! then on. What it tracks first is which process owns each address space the
//! guest loads — [`NtosProcess`] — and [`NtosDump`] is that table, with the
//! counts of how it was learned.
//!
//! The address spaces themselves are not read out of the kernel's structures.
//! They are what the hypervisor watches the guest load into `CR3`, which is the
//! one place that says which page table is in force; the structures are read
//! only to learn whose it is.
//!
//! # Watching costs
//!
//! Watching means intercepting every write of `CR3` the guest makes, which is
//! one exit for each switch of address space. So it is a separate step from
//! telling the hypervisor where to look:
//! [`Command::NTOS_TRACK`](crate::Command::NTOS_TRACK) starts it and
//! [`Command::NTOS_UNTRACK`](crate::Command::NTOS_UNTRACK) stops it, and
//! between them the guest runs with no interception of `CR3` at all.
//!
//! # Which guest is the kernel
//!
//! The one that made the call that started the watching. A tool run in the
//! guest itself names the guest; one run in a guest of the guest's names that,
//! and then the guest's own address spaces are not tracked at all.
//! [`NtosLevel`] says which.
//!
//! # Offsets, not pointers
//!
//! Every field of a layout is a byte offset from the start of the structure it
//! is a field of, which is what a symbol file's member records give. A field
//! that is a member of an embedded structure is the sum of the two, taken by
//! the tool: the hypervisor follows pointers and has no use for the types.

use bitflags::bitflags;
use thiserror::Error;

use crate::{Dump, DumpHeader, Wire};

/// The largest offset a layout may name.
///
/// Every field the hypervisor reads is near the start of a structure that is
/// a few pages long at the most. A larger offset is a field of something else,
/// or a symbol file read at the wrong width, and is refused rather than read.
pub const OFFSET_LIMIT: u32 = 0x1_0000;

/// How many address spaces the hypervisor holds for one process: a kernel that
/// keeps the user and the kernel of a process apart loads one of each.
pub const ADDRESS_SPACES: usize = 2;

/// How many processes a dump lists, which is also how many the hypervisor
/// keeps: past that the one seen longest ago is forgotten.
pub const MAX_PROCESSES: usize = 512;

/// Where in the guest's structures each field the hypervisor reads is.
///
/// The block [`Command::NTOS_INITIALIZE`](crate::Command::NTOS_INITIALIZE)
/// reads. The pointers are followed in the order the fields are listed: the
/// processor's control region gives its control block, which names the thread
/// that is running, which names the process whose address space it is in.
/// The process's structure begins with the kernel's own, so a pointer to the
/// one is a pointer to the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C, align(8))]
pub struct NtosLayout {
    /// Must be zero: every flag is one this version does not define.
    pub flags: u32,
    /// Where the processor control block sits in the control region the
    /// segment base of the kernel's `GS` names (`_KPCR.Prcb`).
    pub kpcr_prcb: u32,
    /// Which thread is running, in the processor control block
    /// (`_KPRCB.CurrentThread`).
    pub kprcb_current_thread: u32,
    /// The process whose address space a thread is in, in the thread
    /// (`_KTHREAD.ApcState.Process`). Not the thread's owner: a thread attached
    /// to another process runs in that process's address space.
    pub kthread_process: u32,
    /// The process's identifier (`_EPROCESS.UniqueProcessId`).
    pub eprocess_unique_process_id: u32,
    /// Where the process's image is loaded (`_EPROCESS.SectionBaseAddress`).
    pub eprocess_section_base_address: u32,
}

impl NtosLayout {
    /// A layout with every offset zero.
    #[must_use]
    pub const fn zeroed() -> Self {
        Self {
            flags: 0,
            kpcr_prcb: 0,
            kprcb_current_thread: 0,
            kthread_process: 0,
            eprocess_unique_process_id: 0,
            eprocess_section_base_address: 0,
        }
    }

    /// Whether the layout names only fields the hypervisor can read.
    ///
    /// # Errors
    ///
    /// [`LayoutError::Flags`] for a flag this version does not define, or
    /// [`LayoutError::Offset`] for an offset past [`OFFSET_LIMIT`].
    pub fn validate(&self) -> Result<(), LayoutError> {
        if self.flags != 0 {
            return Err(LayoutError::Flags { flags: self.flags });
        }
        for (field, offset) in [
            ("kpcr_prcb", self.kpcr_prcb),
            ("kprcb_current_thread", self.kprcb_current_thread),
            ("kthread_process", self.kthread_process),
            (
                "eprocess_unique_process_id",
                self.eprocess_unique_process_id,
            ),
            (
                "eprocess_section_base_address",
                self.eprocess_section_base_address,
            ),
        ] {
            if offset >= OFFSET_LIMIT {
                return Err(LayoutError::Offset { field, offset });
            }
        }
        Ok(())
    }
}

impl NtosLayout {
    /// The layout a block of the bytes it travels as holds, in the byte order
    /// of the machine that wrote it.
    #[must_use]
    pub fn from_wire(bytes: &[u8; size_of::<Self>()]) -> Self {
        let [
            flags,
            kpcr_prcb,
            kprcb_current_thread,
            kthread_process,
            id,
            base,
        ] = core::array::from_fn(|field| {
            let at = field * size_of::<u32>();
            u32::from_ne_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        });
        Self {
            flags,
            kpcr_prcb,
            kprcb_current_thread,
            kthread_process,
            eprocess_unique_process_id: id,
            eprocess_section_base_address: base,
        }
    }
}

impl Wire for NtosLayout {}

/// Why a layout is not one the hypervisor will read by.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum LayoutError {
    /// A flag this version does not define was set.
    #[error("the layout sets flags {flags:#x}, which this version does not define")]
    Flags {
        /// The flag word.
        flags: u32,
    },
    /// An offset is past [`OFFSET_LIMIT`].
    #[error("{field} is at offset {offset:#x}, past the {OFFSET_LIMIT:#x} any field is within")]
    Offset {
        /// The field's name in [`NtosLayout`].
        field: &'static str,
        /// What it held.
        offset: u32,
    },
}

/// Which guest's address spaces are tracked: the one that made the call that
/// started tracking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub enum NtosLevel {
    /// The guest this hypervisor runs. Its guests' address spaces are not
    /// tracked.
    Guest = 1,
    /// A guest of the guest's, which is the kernel when the guest is itself a
    /// hypervisor. The guest's own address spaces are not tracked.
    Inner = 2,
}

impl NtosLevel {
    /// The level a word names, or `None` for one this version does not define
    /// — which includes zero, what a dump holds while nothing is tracked.
    #[must_use]
    pub const fn from_word(word: u64) -> Option<Self> {
        match word {
            1 => Some(Self::Guest),
            2 => Some(Self::Inner),
            _ => None,
        }
    }

    /// The word this level travels as.
    #[must_use]
    pub const fn word(self) -> u64 {
        self as u64
    }

    /// What to call it in a report.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Guest => "the guest",
            Self::Inner => "a guest of the guest's",
        }
    }
}

/// How the hypervisor came to look at an address space being loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum NtosSource {
    /// The kernel wrote `CR3`, which the hypervisor intercepted.
    Intercept = 0,
    /// The kernel wrote `CR3` and its hypervisor intercepted that too, so the
    /// write was seen on its way there.
    Reflected = 1,
    /// The kernel asked its hypervisor to switch address spaces by a
    /// hypercall, which was seen on its way there.
    Hypercall = 2,
    /// The hypervisor above the kernel entered it with an address space
    /// already loaded.
    Entry = 3,
}

/// How many sources there are.
pub const NTOS_SOURCES: usize = NtosSource::ALL.len();

impl NtosSource {
    /// Every source, in the order of the counts they are kept in.
    pub const ALL: [Self; 4] = [
        Self::Intercept,
        Self::Reflected,
        Self::Hypercall,
        Self::Entry,
    ];

    /// What to call it in a report.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Intercept => "intercepted CR3 writes",
            Self::Reflected => "CR3 writes its hypervisor intercepted",
            Self::Hypercall => "address space switch hypercalls",
            Self::Entry => "address spaces entered with",
        }
    }
}

/// What came of looking at the process that owns an address space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum NtosOutcome {
    /// A process not seen before was recorded.
    Added = 0,
    /// A process seen before was recorded again with something changed: its
    /// address space, its image, or the structure it is described by.
    Changed = 1,
    /// A process seen before was seen again as it was.
    Unchanged = 2,
    /// Some of the guest's memory the answer lives in was not reachable: paged
    /// out, or not yet described to the hypervisor. The same address space is
    /// looked at again at the next few exits.
    Unreachable = 3,
    /// What was read does not lead to a process: a pointer that is null or not
    /// an address, so that the guest is not the kernel the layout is for, or
    /// not yet in the state the kernel loads an address space in. Looked at
    /// again like [`NtosOutcome::Unreachable`].
    Mismatch = 4,
    /// What was read is not a process: an identifier that does not fit one.
    Malformed = 5,
    /// The value loaded is not the address of a page table, so nothing was
    /// looked at and nothing is held for it.
    Invalid = 6,
}

/// How many outcomes there are.
pub const NTOS_OUTCOMES: usize = NtosOutcome::ALL.len();

impl NtosOutcome {
    /// Every outcome, in the order of the counts they are kept in.
    pub const ALL: [Self; 7] = [
        Self::Added,
        Self::Changed,
        Self::Unchanged,
        Self::Unreachable,
        Self::Mismatch,
        Self::Malformed,
        Self::Invalid,
    ];

    /// What to call it in a report.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Added => "processes recorded",
            Self::Changed => "processes recorded again, changed",
            Self::Unchanged => "processes seen again as they were",
            Self::Unreachable => "looks at memory that was not reachable",
            Self::Mismatch => "looks that led to no process",
            Self::Malformed => "looks that found no identifier",
            Self::Invalid => "loads that were not a page table's address",
        }
    }
}

/// The answer to [`Command::NTOS_INITIALIZE`](crate::Command::NTOS_INITIALIZE),
/// [`Command::NTOS_TRACK`](crate::Command::NTOS_TRACK) and
/// [`Command::NTOS_UNTRACK`](crate::Command::NTOS_UNTRACK).
#[derive(Debug)]
#[repr(C)]
pub struct NtosTracking {
    /// What this is.
    pub header: DumpHeader<NtosPresent>,
    /// The level the address spaces are tracked at once the call is served, as
    /// [`NtosLevel`] encodes it, or zero where none is.
    pub level: u64,
}

impl NtosTracking {
    /// A buffer with nothing in it, which is what a caller passes in.
    #[must_use]
    pub const fn zeroed() -> Self {
        Self {
            header: DumpHeader {
                magic: 0,
                present: NtosPresent::empty(),
                version: 0,
                bytes: 0,
                cpu_index: 0,
                apic_id: 0,
                cpl: 0,
                processors: 0,
            },
            level: 0,
        }
    }

    /// The level being tracked, or `None` where nothing is or for a word this
    /// version does not define.
    #[must_use]
    pub const fn level(&self) -> Option<NtosLevel> {
        NtosLevel::from_word(self.level)
    }
}

impl Dump for NtosTracking {
    type Present = NtosPresent;

    /// `"PULZNTOT"`.
    const MAGIC: u64 = u64::from_le_bytes(*b"PULZNTOT");

    fn header(&self) -> &DumpHeader<NtosPresent> {
        &self.header
    }
}

impl Wire for NtosTracking {}

/// What the hypervisor has learned of the guest's kernel.
///
/// The answer to [`Command::NTOS_DUMP`](crate::Command::NTOS_DUMP). The
/// machine's, not the calling processor's: the table is one, however many
/// processors fed it.
#[derive(Debug)]
#[repr(C)]
pub struct NtosDump {
    /// What this is, and which of the sections below hold anything.
    pub header: DumpHeader<NtosPresent>,
    /// How tracking is set up and what it has seen.
    pub state: NtosState,
    /// The processes, the first [`NtosState::listed`] of them.
    pub processes: [NtosProcess; MAX_PROCESSES],
}

impl NtosDump {
    /// A buffer with nothing in it, which is what a caller passes in.
    #[must_use]
    #[expect(
        clippy::large_stack_arrays,
        reason = "the dump is one fixed layout a caller fills in a buffer of its own, and the                   hypervisor writes it in pieces instead of building it"
    )]
    pub const fn zeroed() -> Self {
        Self {
            header: NtosTracking::zeroed().header,
            state: NtosState {
                level: 0,
                initializations: 0,
                tracked: 0,
                listed: 0,
                evicted: 0,
                layout: NtosLayout::zeroed(),
                observed: [0; NTOS_SOURCES],
                outcomes: [0; NTOS_OUTCOMES],
            },
            processes: [NtosProcess::zeroed(); MAX_PROCESSES],
        }
    }

    /// The processes the dump lists.
    #[must_use]
    pub fn listed(&self) -> &[NtosProcess] {
        let listed = usize::try_from(self.state.listed)
            .map_or(MAX_PROCESSES, |listed| listed.min(MAX_PROCESSES));
        &self.processes[..listed]
    }
}

impl Dump for NtosDump {
    type Present = NtosPresent;

    /// `"PULZNTOS"`.
    const MAGIC: u64 = u64::from_le_bytes(*b"PULZNTOS");

    fn header(&self) -> &DumpHeader<NtosPresent> {
        &self.header
    }
}

impl Wire for NtosDump {}

bitflags! {
    /// Which sections of an answer hold anything.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct NtosPresent: u64 {
        /// The state was read.
        const STATE = 1 << 0;
        /// The processes were read.
        const PROCESSES = 1 << 1;
    }
}

/// How tracking is set up and what it has seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct NtosState {
    /// The level tracking runs at, as [`NtosLevel`] encodes it, or zero while
    /// nothing is tracked.
    pub level: u64,
    /// How many calls gave the layout.
    pub initializations: u64,
    /// How many processes are in the table.
    pub tracked: u64,
    /// How many of them the dump lists.
    pub listed: u64,
    /// How many processes were forgotten to make room, since the last
    /// initialization.
    pub evicted: u64,
    /// The layout the table is read by.
    pub layout: NtosLayout,
    /// How many address spaces were looked at, by [`NtosSource`].
    pub observed: [u64; NTOS_SOURCES],
    /// What came of each look, by [`NtosOutcome`].
    pub outcomes: [u64; NTOS_OUTCOMES],
}

impl Wire for NtosState {}

impl Wire for DumpHeader<NtosPresent> {}

/// A process, and the address spaces and image it is known by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct NtosProcess {
    /// The process's identifier.
    pub id: u64,
    /// The page tables the guest loaded while this process was running, as
    /// the addresses written to `CR3` less the bits that are not one, most
    /// recent first; zero where fewer were loaded.
    pub address_spaces: [u64; ADDRESS_SPACES],
    /// Where its image is loaded, or zero for a process with none.
    pub base_address: u64,
    /// The kernel's structure for the process, as a linear address.
    pub object: u64,
    /// How many times the process's address space was loaded while it was
    /// tracked.
    pub switches: u64,
}

impl NtosProcess {
    /// A process of nothing.
    #[must_use]
    pub const fn zeroed() -> Self {
        Self {
            id: 0,
            address_spaces: [0; ADDRESS_SPACES],
            base_address: 0,
            object: 0,
            switches: 0,
        }
    }
}

impl Wire for NtosProcess {}

/// A run of processes has no padding and no invalid arrangement of its bytes.
impl<const N: usize> Wire for [NtosProcess; N] {}

/// Every section is a padding-free run of unsigned integers, which is what
/// makes [`Wire`] sound for it.
const _: () = assert!(
    size_of::<NtosLayout>() == 6 * 4
        && size_of::<NtosState>()
            == 5 * 8 + size_of::<NtosLayout>() + NTOS_SOURCES * 8 + NTOS_OUTCOMES * 8
        && size_of::<NtosProcess>() == (4 + ADDRESS_SPACES) * 8
        && size_of::<NtosTracking>() == size_of::<DumpHeader<NtosPresent>>() + 8,
    "a structure of the kernel interface has changed size, so its fields no longer pack without padding",
);

/// And the dump is its sections with nothing between them.
const _: () = assert!(
    size_of::<NtosDump>()
        == size_of::<DumpHeader<NtosPresent>>()
            + size_of::<NtosState>()
            + MAX_PROCESSES * size_of::<NtosProcess>()
        && align_of::<NtosDump>() as u64 == crate::ALIGNMENT
        && align_of::<NtosTracking>() as u64 == crate::ALIGNMENT
        && align_of::<NtosLayout>() as u64 == crate::ALIGNMENT,
    "the kernel dump has padding between its sections, or is aligned other than a buffer must be",
);

#[cfg(test)]
mod tests {
    //! Headers a reader can tell from its own zeroes, layouts refused where
    //! they could not be read by, and the sizes the wire is pinned to.

    use super::{
        LayoutError, MAX_PROCESSES, NTOS_OUTCOMES, NTOS_SOURCES, NtosDump, NtosLayout, NtosLevel,
        NtosOutcome, NtosPresent, NtosProcess, NtosSource, NtosTracking, OFFSET_LIMIT,
    };
    use crate::{Dump, DumpHeader, Mismatch, Wire};

    /// A layout of plausible offsets.
    fn layout() -> NtosLayout {
        NtosLayout {
            flags: 0,
            kpcr_prcb: 0x180,
            kprcb_current_thread: 0x8,
            kthread_process: 0xB8,
            eprocess_unique_process_id: 0x440,
            eprocess_section_base_address: 0x520,
        }
    }

    #[test]
    fn a_written_header_is_the_one_this_build_reads() {
        let mut dump = NtosDump::zeroed();
        assert_eq!(dump.validate(), Err(Mismatch::Magic { magic: 0 }));
        dump.header = DumpHeader::new::<NtosDump>(NtosPresent::all(), 0, 0, 3, 1);
        assert_eq!(dump.validate(), Ok(()));
        let mut initialized = NtosTracking::zeroed();
        initialized.header = DumpHeader::new::<NtosTracking>(NtosPresent::STATE, 0, 0, 3, 1);
        assert_eq!(initialized.validate(), Ok(()));
        // A header of one kind is not another's.
        dump.header.magic = NtosTracking::MAGIC;
        assert_eq!(
            dump.validate(),
            Err(Mismatch::Magic {
                magic: NtosTracking::MAGIC
            })
        );
    }

    #[test]
    fn wire_sizes_are_pinned() {
        assert_eq!(size_of::<NtosLayout>(), 24);
        assert_eq!(size_of::<NtosProcess>(), 48);
        assert_eq!(size_of::<NtosTracking>(), 48);
        assert_eq!(
            size_of::<NtosDump>(),
            40 + (5 + 3 + NTOS_SOURCES + NTOS_OUTCOMES) * 8 + MAX_PROCESSES * 48
        );
    }

    #[test]
    fn a_layout_of_fields_within_their_structures_is_accepted() {
        assert_eq!(layout().validate(), Ok(()));
    }

    #[test]
    fn a_layout_that_could_not_be_read_by_is_refused() {
        let flagged = NtosLayout {
            flags: 1,
            ..layout()
        };
        assert_eq!(flagged.validate(), Err(LayoutError::Flags { flags: 1 }));
        for bad in [
            NtosLayout {
                kpcr_prcb: OFFSET_LIMIT,
                ..layout()
            },
            NtosLayout {
                kprcb_current_thread: u32::MAX,
                ..layout()
            },
            NtosLayout {
                kthread_process: OFFSET_LIMIT,
                ..layout()
            },
            NtosLayout {
                eprocess_unique_process_id: OFFSET_LIMIT,
                ..layout()
            },
            NtosLayout {
                eprocess_section_base_address: OFFSET_LIMIT,
                ..layout()
            },
        ] {
            assert!(
                matches!(bad.validate(), Err(LayoutError::Offset { .. })),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn every_encoding_round_trips() {
        for level in [NtosLevel::Guest, NtosLevel::Inner] {
            assert_eq!(NtosLevel::from_word(level.word()), Some(level));
            assert!(!level.name().is_empty());
        }
        assert_eq!(NtosLevel::from_word(0), None);
        assert_eq!(NtosLevel::from_word(3), None);
        for (index, source) in NtosSource::ALL.into_iter().enumerate() {
            assert_eq!(source as usize, index, "the list is in count order");
            assert!(!source.name().is_empty());
        }
        for (index, outcome) in NtosOutcome::ALL.into_iter().enumerate() {
            assert_eq!(outcome as usize, index, "the list is in count order");
            assert!(!outcome.name().is_empty());
        }
    }

    #[test]
    fn a_dump_lists_only_what_it_counts() {
        let mut dump = NtosDump::zeroed();
        assert!(dump.listed().is_empty());
        dump.state.listed = 2;
        dump.processes[1] = NtosProcess {
            id: 4,
            ..NtosProcess::zeroed()
        };
        assert_eq!(dump.listed().len(), 2);
        assert_eq!(dump.listed()[1].id, 4);
        dump.state.listed = u64::MAX;
        assert_eq!(dump.listed().len(), MAX_PROCESSES);
    }

    #[test]
    fn a_layout_is_read_back_from_the_bytes_it_travels_as() {
        let read = NtosLayout::from_wire(layout().wire().try_into().unwrap());
        assert_eq!(read, layout());
    }

    #[test]
    fn a_section_travels_as_exactly_its_own_bytes() {
        let dump = NtosDump::zeroed();
        assert_eq!(dump.state.wire().len(), size_of_val(&dump.state));
        assert_eq!(layout().wire().len(), size_of::<NtosLayout>());
        assert_eq!(dump.processes[0].wire().len(), size_of::<NtosProcess>());
    }
}
