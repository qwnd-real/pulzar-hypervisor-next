//! What one processor holds for its guest's own guests, as it travels to a
//! reader at either level.
//!
//! The guest this hypervisor runs may run guests of its own, and the
//! processor can only run one level of that: what it runs is a block this
//! hypervisor builds out of the guest's, on nested tables composed out of the
//! guest's and this hypervisor's. A misrouted exit or a translation that goes
//! nowhere is almost always one of those disagreeing with what the guest
//! asked for, so the dump carries both sides of each: what the guest asked,
//! what this hypervisor keeps of it, and what the processor is entered with.
//!
//! # Only what the call can see
//!
//! The answer is of the processor the call is made on, and of the level the
//! caller is at. A call from the guest's guest is made while its block is the
//! one the processor runs, so all of it is there to be read. A call from the
//! guest itself is made while no guest of its runs on that processor at all:
//! there is no slot it is running in and no block it is being run with, and
//! those sections are reported absent rather than filled from whichever slot
//! ran last.

use bitflags::bitflags;

use crate::{
    Dump, Wire,
    dump::{DumpHeader, UNKNOWN},
};

/// Everything the calling processor holds for its guest's guests.
///
/// The answer to [`Command::NESTED_DUMP`](crate::Command::NESTED_DUMP).
#[derive(Debug)]
#[repr(C)]
pub struct NestedDump {
    /// What this is, and which of the sections below hold anything.
    pub header: DumpHeader<NestedPresent>,
    /// The guest's own state as a hypervisor.
    pub guest: NestedGuest,
    /// What this hypervisor keeps for the guest's guest that made the call.
    pub slot: NestedSlot,
    /// The block the processor runs that guest's guest with.
    pub block: NestedBlock,
    /// What this processor has counted of its guest's guests' exits since it
    /// started.
    pub counts: NestedCounts,
    /// Those exits by the code they report, for every code with an intercept
    /// bit, indexed by the code.
    pub codes: [u64; NESTED_CODES],
}

impl NestedDump {
    /// A buffer with nothing in it, which is what a caller passes in.
    ///
    /// Zeroed for the reasons [`ApicDump::zeroed`](crate::ApicDump::zeroed)
    /// is: a refused call leaves the buffer as it was, which zeroes make fail
    /// [`Dump::validate`], and a buffer every page of which has been written is
    /// one the host can reach.
    #[must_use]
    pub fn zeroed() -> Self {
        Self {
            header: DumpHeader::default(),
            guest: NestedGuest::default(),
            slot: NestedSlot::default(),
            block: NestedBlock::default(),
            counts: NestedCounts::default(),
            codes: [0; NESTED_CODES],
        }
    }
}

impl Dump for NestedDump {
    type Present = NestedPresent;

    /// `"PULZNEST"`.
    const MAGIC: u64 = u64::from_le_bytes(*b"PULZNEST");

    fn header(&self) -> &DumpHeader<NestedPresent> {
        &self.header
    }
}

impl Wire for DumpHeader<NestedPresent> {}

/// The guest's own state as a hypervisor, on this processor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct NestedGuest {
    /// What is true of the guest as a hypervisor.
    pub flags: GuestFlags,
    /// The host save area address the guest gave the extension.
    pub host_save: u64,
    /// The nested table root the guest's own block names: this hypervisor's
    /// tables for the guest's memory, which are what every composed table is
    /// composed onto.
    pub nested_cr3: u64,
    /// The address-space identifier the guest's own translations are tagged
    /// with.
    pub asid: u32,
    /// The first of the identifiers set aside for the guest's guests.
    pub asid_base: u32,
    /// How many were set aside.
    pub asid_count: u32,
    /// How many the guest is told it may hand out.
    pub asids_advertised: u32,
}

impl Wire for NestedGuest {}

/// What this hypervisor keeps for the guest's guest it runs in one slot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct NestedSlot {
    /// What is true of the slot.
    pub flags: SlotFlags,
    /// The address the guest named its block for this guest by, where
    /// [`SlotFlags::HELD`].
    pub vmcb12: u64,
    /// The root of the guest's own nested tables for its guest, kept to the
    /// bits that name a root in their format, where
    /// [`SlotFlags::NESTED_PAGING`].
    pub guest_nested_cr3: u64,
    /// The root of the tables composed from those and this hypervisor's,
    /// which the processor runs the guest's guest on, where
    /// [`SlotFlags::COMPOSED`].
    pub composed_root: u64,
    /// The register permission map the guest gave its guest at the entry,
    /// which a register access is judged against.
    pub msrpm12: u64,
    /// The exit codes that go to the guest outright, as the intercept vectors
    /// laid end to end: bit `code` for every code below `0xC0`.
    pub reflect: [u64; 3],
    /// The exit codes that need a closer look, in the same layout.
    pub decide: [u64; 3],
    /// Which slot this is.
    pub index: u32,
    /// The format of the guest's nested tables, as [`NestedFormat`] encodes
    /// it, or [`UNKNOWN`] where the guest gives its guest no nested paging.
    pub format: u32,
    /// The address-space identifier the guest last entered its guest with in
    /// this slot, where [`SlotFlags::ASID12`].
    pub asid12: u32,
    /// The physical address width the guest's tables are judged against.
    pub physical_bits: u32,
}

impl Wire for NestedSlot {}

/// The block the processor runs the guest's guest with, as it was entered and
/// left on the exit the call made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct NestedBlock {
    /// The intercepts the processor runs it with, as the six intercept vectors
    /// laid end to end: bit `code` for every code below `0xC0`.
    pub intercepts: [u64; 3],
    /// The nested table root it is run on: the composed root where the guest
    /// gives its guest nested paging, and the guest's own memory where it
    /// does not.
    pub nested_cr3: u64,
    /// The nested paging control word, whose lowest bit is the enable.
    pub nested_paging: u64,
    /// The virtual interrupt control word.
    pub interrupt_control: u64,
    /// The virtualization control word: `VMLOAD`/`VMSAVE` and the global
    /// interrupt flag virtualized among others.
    pub virtualization_control: u64,
    /// The register permission map it runs with.
    pub msr_permissions: u64,
    /// The port permission map it runs with.
    pub io_permissions: u64,
    /// The address-space identifier its translations are tagged with.
    pub asid: u32,
    /// The flush it was entered with.
    pub tlb_control: u32,
}

impl Wire for NestedBlock {}

/// What one processor has counted of its guest's guests' exits since it
/// started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct NestedCounts {
    /// Exits counted.
    pub exits: u64,
    /// Of those, handed to the guest.
    pub reflected: u64,
    /// Answered by this hypervisor, the guest's guest resumed.
    pub answered: u64,
    /// Answered by nothing, which stopped the processor.
    pub unanswered: u64,
    /// Exits the guest was told of that the processor never took.
    pub synthesized: u64,
    /// The guest's `VMRUN`s that entered its guest.
    pub entered: u64,
    /// The guest's `VMRUN`s refused as invalid.
    pub refused: u64,
    /// Nested page faults on composed tables answered by describing the
    /// address.
    pub faults_described: u64,
    /// Those handed to the guest, whose own tables refused the access.
    pub faults_handed: u64,
    /// Those served here, the address being one this hypervisor answers for.
    pub faults_served: u64,
    /// Points at which the guest relied on its edits to its nested tables.
    pub flush_points: u64,
    /// Nested page faults, the one code above the intercept bits that occurs.
    pub page_faults: u64,
    /// Exits reporting any other code above them.
    pub others: u64,
    /// Entries of the guest's guest with an interrupt of the guest's owed and
    /// nothing armed to deliver it, which should never happen.
    pub unarmed: u64,
}

impl Wire for NestedCounts {}

bitflags! {
    /// Which sections of a nested dump hold anything.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct NestedPresent: u64 {
        /// The guest may run guests of its own, and its state as a hypervisor
        /// was read.
        const GUEST = 1 << 0;
        /// The call came from a guest's guest, and what is kept for its slot
        /// was read.
        const SLOT = 1 << 1;
        /// The block the processor runs that guest's guest with was read.
        const BLOCK = 1 << 2;
        /// The counts and the counts by code were read.
        const COUNTS = 1 << 3;
    }

    /// What is true of the guest as a hypervisor.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct GuestFlags: u64 {
        /// The guest has enabled the extension.
        const SVME = 1 << 0;
        /// Its global interrupt flag is set.
        const GIF = 1 << 1;
        /// Nested tables can be composed for its guests, which is what lets it
        /// give them nested paging of its own.
        const COMPOSER = 1 << 2;
        /// The caller is the guest's guest rather than the guest.
        const INNER = 1 << 3;
    }

    /// What is true of one slot.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct SlotFlags: u64 {
        /// The slot holds a block of the guest's.
        const HELD = 1 << 0;
        /// The guest gives its guest nested paging of its own.
        const NESTED_PAGING = 1 << 1;
        /// Those tables can deny execution.
        const NXE = 1 << 2;
        /// The composed root's address was found.
        const COMPOSED = 1 << 3;
        /// The guest has entered its guest with nested paging in this slot,
        /// so the identifier it used is known.
        const ASID12 = 1 << 4;
        /// The guest's guest sees the extension enabled.
        const SVME = 1 << 5;
        /// The guest's guest's own global interrupt flag is set.
        const GIF = 1 << 6;
        /// The interrupt the guest requested for its guest is held back
        /// because that flag is clear.
        const PARKED = 1 << 7;
        /// The guest injected an event at its `VMRUN` that its guest still
        /// holds.
        const INJECTED = 1 << 8;
        /// An event of the guest's guest whose delivery an exit interrupted is
        /// waiting to go back in.
        const INTERRUPTED = 1 << 9;
    }
}

/// The format a guest's nested tables have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum NestedFormat {
    /// Two levels of four-byte entries, without large pages.
    Legacy = 0,
    /// Two levels of four-byte entries, with large pages.
    LegacyLarge = 1,
    /// The physical-address extension's three levels.
    Pae = 2,
    /// Four levels of long-mode tables.
    Long4 = 3,
    /// Five levels of long-mode tables.
    Long5 = 4,
}

impl NestedFormat {
    /// The format a word names, or `None` for an encoding this ABI does not
    /// define.
    #[must_use]
    pub const fn from_word(word: u32) -> Option<Self> {
        Some(match word {
            0 => Self::Legacy,
            1 => Self::LegacyLarge,
            2 => Self::Pae,
            3 => Self::Long4,
            4 => Self::Long5,
            _ => return None,
        })
    }

    /// The word this format travels as.
    #[must_use]
    pub const fn word(self) -> u32 {
        self as u32
    }

    /// What to call it in a report.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Legacy => "legacy, two levels",
            Self::LegacyLarge => "legacy, two levels, large pages",
            Self::Pae => "pae, three levels",
            Self::Long4 => "long mode, four levels",
            Self::Long5 => "long mode, five levels",
        }
    }
}

/// How many exit codes have an intercept bit, which is how many a nested dump
/// counts one by one.
pub const NESTED_CODES: usize = 0xC0;

/// Every section is a padding-free run of unsigned integers — the sum of its
/// fields — which is what makes [`Wire`] sound for it.
const _: () = assert!(
    size_of::<DumpHeader<NestedPresent>>() == 40
        && size_of::<NestedGuest>() == 40
        && size_of::<NestedSlot>() == 104
        && size_of::<NestedBlock>() == 80
        && size_of::<NestedCounts>() == 112,
    "a section of the nested dump has changed size, so its fields no longer pack without padding",
);

/// And the dump is its sections with nothing between them.
const _: () = assert!(
    size_of::<NestedDump>()
        == size_of::<DumpHeader<NestedPresent>>()
            + size_of::<NestedGuest>()
            + size_of::<NestedSlot>()
            + size_of::<NestedBlock>()
            + size_of::<NestedCounts>()
            + NESTED_CODES * size_of::<u64>()
        && align_of::<NestedDump>() as u64 == crate::ALIGNMENT,
    "the nested dump has padding between its sections, or is aligned other than a buffer must be",
);

/// The marker for an absent format is not a format.
const _: () = assert!(
    NestedFormat::from_word(UNKNOWN).is_none(),
    "the marker for an absent format names one",
);

#[cfg(test)]
mod tests {
    //! A header a reader can tell from its own zeroes, a format for every name
    //! it prints, and bytes that are the sections they claim to be.

    use super::{NestedBlock, NestedDump, NestedFormat, NestedPresent};
    use crate::{Dump, DumpHeader, Mismatch, VERSION, Wire};

    #[test]
    fn a_written_header_is_the_one_this_build_reads() {
        let mut dump = NestedDump::zeroed();
        dump.header = DumpHeader::new::<NestedDump>(NestedPresent::all(), 1, 2, 3, 4);
        assert_eq!(dump.validate(), Ok(()));
        assert_eq!(dump.header.magic, NestedDump::MAGIC);
    }

    #[test]
    fn an_untouched_or_stale_buffer_is_refused() {
        let mut dump = NestedDump::zeroed();
        assert_eq!(dump.validate(), Err(Mismatch::Magic { magic: 0 }));
        dump.header = DumpHeader::new::<NestedDump>(NestedPresent::empty(), 0, 0, 0, 1);
        dump.header.version = u32::from(VERSION) - 1;
        assert_eq!(
            dump.validate(),
            Err(Mismatch::Version {
                found: u32::from(VERSION) - 1
            })
        );
        dump.header.version = u32::from(VERSION);
        dump.header.bytes += 8;
        assert!(matches!(dump.validate(), Err(Mismatch::Size { .. })));
    }

    #[test]
    fn every_format_round_trips() {
        for format in [
            NestedFormat::Legacy,
            NestedFormat::LegacyLarge,
            NestedFormat::Pae,
            NestedFormat::Long4,
            NestedFormat::Long5,
        ] {
            assert_eq!(NestedFormat::from_word(format.word()), Some(format));
            assert!(!format.name().is_empty());
        }
    }

    #[test]
    fn a_section_travels_as_exactly_its_own_bytes() {
        assert_eq!(
            NestedBlock::default().wire().len(),
            size_of::<NestedBlock>()
        );
        let header = DumpHeader::new::<NestedDump>(NestedPresent::GUEST, 0, 0, 0, 1);
        assert_eq!(
            header.wire()[..8],
            NestedDump::MAGIC.to_le_bytes(),
            "the magic is the first quadword"
        );
    }
}
