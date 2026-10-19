//! The processes seen, by identifier, and the page tables each was seen
//! running in.
//!
//! A process is known by the identifier the kernel gave it, and one identifier
//! is one process at a time: the kernel hands an identifier out again once its
//! process is gone, and what the table holds for it is then replaced. Nothing
//! here learns that a process ended, so a process that has gone stays until its
//! identifier comes back or the room is needed — and what is forgotten to make
//! room is the one whose page table was loaded longest ago.
//!
//! The page tables are not read out of the process: they are what was loaded
//! while the process was running, which is what the hypervisor saw happen. A
//! kernel that keeps a process's user and kernel page tables apart loads both,
//! so more than one is held, the most recent first.

use heapless::index_map::FnvIndexMap;
use hypercall::{ADDRESS_SPACES, MAX_PROCESSES, NtosOutcome};

/// The bits of `CR3` that name a page table: its address.
///
/// What is below it is a process-context identifier or cache controls, and
/// what is above it is the bit that asks for the translations of that
/// identifier to be kept.
pub(crate) const ADDRESS: u64 = 0x000F_FFFF_FFFF_F000;

/// The bit of `CR3` that asks for the translations of its identifier to be
/// kept rather than discarded by the load.
const NO_FLUSH: u64 = 1 << 63;

/// The widest a physical address is on any processor.
const MAX_PHYSICAL_BITS: u8 = 52;

/// The address of the page table a `CR3` value loads, or `None` if the value is
/// not one the processor would accept.
///
/// What the processor refuses is a value with a bit set above the physical
/// addresses it has, other than the bit that keeps translations. A page table
/// at address zero is not one either: nothing the guest can run in is there,
/// and a zero is what a register holds before it is written.
pub(crate) fn address_of(cr3: u64, physical_bits: u8) -> Option<u64> {
    let value = cr3 & !NO_FLUSH;
    let bits = physical_bits.min(MAX_PHYSICAL_BITS);
    let address = value & ADDRESS;
    (value >> bits == 0 && address != 0).then_some(address)
}

/// A process, as the kernel describes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Process {
    /// The identifier the kernel gave it.
    pub id: u32,
    /// The page tables the guest loaded while it ran, as addresses, most
    /// recent first; zero where fewer were loaded.
    pub address_spaces: [u64; ADDRESS_SPACES],
    /// Where its image is loaded, or zero for a process with none.
    pub base_address: u64,
    /// The kernel's structure for it, as a linear address.
    pub object: u64,
}

impl Process {
    /// Whether loading `cr3` is running this process: whether it names a page
    /// table the process was seen to run in.
    #[must_use]
    pub fn runs_in(&self, cr3: u64) -> bool {
        let address = cr3 & ADDRESS;
        address != 0 && self.address_spaces.contains(&address)
    }
}

/// What looking at the running process found, with the page table that was
/// being loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seen {
    pub(crate) id: u32,
    /// The page table's address.
    pub(crate) address: u64,
    pub(crate) base_address: u64,
    pub(crate) object: u64,
}

/// What is kept for a process besides what describes it.
#[derive(Clone, Copy, Debug)]
struct Entry {
    process: Process,
    /// How many times a page table was loaded while the process was held and
    /// running.
    switches: u64,
    /// The moment of the latest of them, counted in loads of any process's.
    seen: u64,
}

/// Every process seen, up to [`MAX_PROCESSES`].
#[derive(Debug)]
pub(crate) struct Table {
    processes: FnvIndexMap<u32, Entry, MAX_PROCESSES>,
    /// The loads recorded so far, which gives `seen` its order.
    clock: u64,
    /// How many processes were forgotten to make room.
    evicted: u64,
}

impl Table {
    /// A table with nothing in it.
    pub(crate) const fn new() -> Self {
        Self {
            processes: FnvIndexMap::new(),
            clock: 0,
            evicted: 0,
        }
    }

    /// Notes that a page table was loaded while a process was running, and what
    /// that told.
    ///
    /// The outcome is that of the process: [`NtosOutcome::Added`] where it is
    /// new — which may have made room by forgetting another — and
    /// [`NtosOutcome::Changed`] where the table already held it but not this
    /// page table, or not this image or structure, and
    /// [`NtosOutcome::Unchanged`] where it held all of them.
    pub(crate) fn record(&mut self, seen: Seen) -> NtosOutcome {
        self.clock += 1;
        let moment = self.clock;
        if let Some(held) = self.processes.get_mut(&seen.id) {
            let (address_spaces, known) = promote(held.process.address_spaces, seen.address);
            let outcome = if known
                && held.process.base_address == seen.base_address
                && held.process.object == seen.object
            {
                NtosOutcome::Unchanged
            } else {
                NtosOutcome::Changed
            };
            held.process = Process {
                id: seen.id,
                address_spaces,
                base_address: seen.base_address,
                object: seen.object,
            };
            held.switches += 1;
            held.seen = moment;
            return outcome;
        }
        if self.processes.is_full() {
            self.forget_oldest();
        }
        let mut address_spaces = [0; ADDRESS_SPACES];
        address_spaces[0] = seen.address;
        // Room was made above, so the insertion has nothing to refuse; a table
        // that somehow had none would have dropped the process, which is the
        // same as having forgotten it.
        let _ = self.processes.insert(
            seen.id,
            Entry {
                process: Process {
                    id: seen.id,
                    address_spaces,
                    base_address: seen.base_address,
                    object: seen.object,
                },
                switches: 1,
                seen: moment,
            },
        );
        NtosOutcome::Added
    }

    /// The process with this identifier.
    pub(crate) fn get(&self, id: u32) -> Option<Process> {
        self.processes.get(&id).map(|entry| entry.process)
    }

    /// The process most recently running in the page table `cr3` names.
    ///
    /// More than one may hold it: a process that ended leaves its entry, and
    /// the kernel gives the page it used to the next process that is made.
    pub(crate) fn find(&self, cr3: u64) -> Option<Process> {
        self.processes
            .values()
            .filter(|entry| entry.process.runs_in(cr3))
            .max_by_key(|entry| entry.seen)
            .map(|entry| entry.process)
    }

    /// Forgets everything.
    pub(crate) fn clear(&mut self) {
        self.processes.clear();
        self.clock = 0;
        self.evicted = 0;
    }

    /// How many processes are held.
    pub(crate) fn len(&self) -> usize {
        self.processes.len()
    }

    /// How many were forgotten to make room.
    pub(crate) const fn evicted(&self) -> u64 {
        self.evicted
    }

    /// Every process held, with how many times each was loaded.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (Process, u64)> + '_ {
        self.processes
            .values()
            .map(|entry| (entry.process, entry.switches))
    }

    /// Forgets the process whose page table was loaded longest ago.
    fn forget_oldest(&mut self) {
        let oldest = self
            .processes
            .iter()
            .min_by_key(|(_, entry)| entry.seen)
            .map(|(&id, _)| id);
        if let Some(id) = oldest {
            self.processes.swap_remove(&id);
            self.evicted += 1;
        }
    }
}

/// The page tables of a process with `address` first, and whether it was one of
/// them already: the oldest is dropped where there is no room.
fn promote(held: [u64; ADDRESS_SPACES], address: u64) -> ([u64; ADDRESS_SPACES], bool) {
    let known = held.contains(&address);
    let mut promoted = [0; ADDRESS_SPACES];
    promoted[0] = address;
    for (into, &space) in promoted[1..]
        .iter_mut()
        .zip(held.iter().filter(|&&space| space != address))
    {
        *into = space;
    }
    (promoted, known)
}

#[cfg(test)]
mod tests {
    //! One identifier is one process, the oldest goes when there is no room,
    //! an address space that was handed on belongs to the newer owner, and a
    //! value is a page table only where the processor would load it.

    use hypercall::{ADDRESS_SPACES, MAX_PROCESSES, NtosOutcome};

    use super::{Process, Seen, Table, address_of};

    fn seen(id: u32) -> Seen {
        Seen {
            id,
            address: 0x1000 * (u64::from(id) + 1),
            base_address: 0x7FF6_0000_0000 + u64::from(id),
            object: 0xFFFF_E000_0000_0000 + 0x100 * u64::from(id),
        }
    }

    #[test]
    fn a_process_is_added_then_seen_again_as_it_was_or_with_something_new() {
        let mut table = Table::new();
        let first = seen(4);
        assert_eq!(table.record(first), NtosOutcome::Added);
        assert_eq!(table.record(first), NtosOutcome::Unchanged);
        let moved = Seen {
            base_address: 0x9000,
            ..first
        };
        assert_eq!(table.record(moved), NtosOutcome::Changed);
        assert_eq!(
            table.get(4).map(|process| process.base_address),
            Some(0x9000)
        );
        assert_eq!(table.len(), 1);
        assert_eq!(table.iter().next().map(|(_, switches)| switches), Some(3));
    }

    #[test]
    fn a_process_keeps_the_page_tables_it_ran_in_most_recent_first() {
        let mut table = Table::new();
        let first = seen(8);
        let user = Seen {
            address: 0x7000,
            ..first
        };
        let other = Seen {
            address: 0xC000,
            ..first
        };
        assert_eq!(table.record(first), NtosOutcome::Added);
        assert_eq!(table.record(user), NtosOutcome::Changed);
        assert_eq!(
            table.get(8).unwrap().address_spaces,
            [0x7000, first.address]
        );
        // Loading either again is nothing new, and brings it to the front.
        assert_eq!(table.record(first), NtosOutcome::Unchanged);
        assert_eq!(
            table.get(8).unwrap().address_spaces,
            [first.address, 0x7000]
        );
        assert_eq!(table.record(user), NtosOutcome::Unchanged);
        // A third pushes out the one loaded longest ago.
        assert_eq!(table.record(other), NtosOutcome::Changed);
        assert_eq!(table.get(8).unwrap().address_spaces, [0xC000, 0x7000]);
        assert_eq!(table.find(first.address), None);
        assert_eq!(table.find(0x7000).map(|process| process.id), Some(8));
        assert_eq!(ADDRESS_SPACES, 2, "the expectations above are for two");
    }

    #[test]
    fn either_page_table_of_a_process_is_its_own() {
        let both = Process {
            id: 8,
            address_spaces: [0x7000, 0x8000],
            base_address: 0,
            object: 0,
        };
        assert!(both.runs_in(0x7000));
        assert!(both.runs_in(0x8000));
        // The identifier below the address and the bit that keeps translations
        // above it are not part of which table it is.
        assert!(both.runs_in(0x7000 | 0x3));
        assert!(both.runs_in(0x8000 | (1 << 63) | 0x7));
        assert!(!both.runs_in(0x6000));
        // A process that was seen in one table has none at address zero.
        let single = Process {
            address_spaces: [0x7000, 0],
            ..both
        };
        assert!(!single.runs_in(0));
        assert!(!single.runs_in(0x5));
    }

    #[test]
    fn an_address_space_handed_on_belongs_to_the_newer_owner() {
        let mut table = Table::new();
        let ended = seen(12);
        let successor = Seen { id: 16, ..ended };
        table.record(ended);
        table.record(successor);
        assert_eq!(table.find(ended.address).map(|found| found.id), Some(16));
        // And the older one is found again once it runs.
        table.record(ended);
        assert_eq!(table.find(ended.address).map(|found| found.id), Some(12));
        assert_eq!(table.find(0x5000_0000), None);
    }

    #[test]
    fn the_process_loaded_longest_ago_is_forgotten_for_room() {
        let mut table = Table::new();
        let capacity = u32::try_from(MAX_PROCESSES).unwrap();
        for id in 0..capacity {
            assert_eq!(table.record(seen(id)), NtosOutcome::Added);
        }
        assert_eq!(table.len(), MAX_PROCESSES);
        assert_eq!(table.evicted(), 0);
        // The first has run again, so the second is the oldest.
        assert_eq!(table.record(seen(0)), NtosOutcome::Unchanged);
        assert_eq!(table.record(seen(capacity)), NtosOutcome::Added);
        assert_eq!(table.len(), MAX_PROCESSES);
        assert_eq!(table.evicted(), 1);
        assert_eq!(table.get(1), None);
        assert!(table.get(0).is_some());
        assert!(table.get(capacity).is_some());
    }

    #[test]
    fn clearing_forgets_the_processes_and_the_count_of_those_forgotten() {
        let mut table = Table::new();
        let capacity = u32::try_from(MAX_PROCESSES).unwrap();
        for id in 0..=capacity {
            table.record(seen(id));
        }
        assert_eq!(table.evicted(), 1);
        table.clear();
        assert_eq!(table.len(), 0);
        assert_eq!(table.evicted(), 0);
        assert_eq!(table.get(capacity), None);
    }

    #[test]
    fn a_value_is_a_page_table_only_where_the_processor_would_load_it() {
        // The address, with the identifier below it and the keep bit above.
        assert_eq!(address_of(0x1234_5000, 48), Some(0x1234_5000));
        assert_eq!(address_of(0x1234_5000 | 0xFFF, 48), Some(0x1234_5000));
        assert_eq!(address_of(0x1234_5000 | (1 << 63), 48), Some(0x1234_5000));
        // The highest address the processor has.
        assert_eq!(address_of(0xFFFF_FFFF_F000, 48), Some(0xFFFF_FFFF_F000));
        // Above it, whatever the bit.
        assert_eq!(address_of(1 << 48, 48), None);
        assert_eq!(address_of(0x1000 | (1 << 62), 48), None);
        assert_eq!(address_of(0x1000 | (1 << 52), 52), None);
        assert_eq!(address_of(0x1000 | (1 << 51), 52), Some(0x1000 | (1 << 51)));
        // A width wider than any processor's is the widest there is.
        assert_eq!(address_of(0x1000 | (1 << 52), 64), None);
        // Nothing is a page table at zero, with or without the rest.
        assert_eq!(address_of(0, 48), None);
        assert_eq!(address_of(0x5, 48), None);
        assert_eq!(address_of(1 << 63, 48), None);
        assert_eq!(address_of(u64::MAX, 48), None);
    }
}
