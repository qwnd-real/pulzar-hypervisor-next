//! The physical table: one entry per identifier an interrupt may name.
//!
//! An interrupt the hardware delivers between the guest's processors is
//! addressed by identifier, and the entry at that index says where the target's
//! register page is, which physical processor runs it, and two promises about
//! the moment: that the hardware may deliver into the page at all
//! ([`VALID`]), and that the target is inside its guest and may be told
//! without an exit ([`RUNNING`]).
//!
//! The page and the physical processor are written once, at provisioning, and
//! never change. The two promises are each changed only by the processor the
//! entry describes, with one locked operation, and read by every other
//! processor's hardware and by the host's delivery path.

use alloc::{boxed::Box, vec};
use core::sync::atomic::{AtomicU64, Ordering};

use cpu::ApicId;
use paging::{DirectMap, PagingError, chunk};
use svm::avic::PhysicalApicEntry;
use x86_64::PhysAddr;

use crate::AvicError;

/// The bit of an entry that lets the hardware deliver into the page it names.
pub(crate) const VALID: u64 = PhysicalApicEntry::new().with_valid(true).into_bits();

/// The bit of an entry that says its processor is inside its guest.
pub(crate) const RUNNING: u64 = PhysicalApicEntry::new().with_is_running(true).into_bits();

/// How many entries a table may hold: the field beside its address in a
/// control block names the largest index in twelve bits.
const MAX_ENTRIES: usize = 4096;

/// A table being built, before anything can read it.
#[derive(Debug)]
pub(crate) struct Layout {
    max_index: u16,
    entries: Box<[PhysicalApicEntry]>,
}

impl Layout {
    /// An empty table whose largest index is `max_index`, for a machine whose
    /// widest face can name up to `limit`.
    ///
    /// # Errors
    ///
    /// [`AvicError::TableTooLarge`] for more entries than a control block can
    /// name, or [`AvicError::IndexBeyondMode`] for an index the face cannot.
    pub(crate) fn new(max_index: u16, limit: u16) -> Result<Self, AvicError> {
        let count = usize::from(max_index) + 1;
        if count > MAX_ENTRIES {
            return Err(AvicError::TableTooLarge { entries: count });
        }
        if max_index > limit {
            return Err(AvicError::IndexBeyondMode { max_index, limit });
        }
        Ok(Self {
            max_index,
            entries: vec![PhysicalApicEntry::new(); count].into_boxed_slice(),
        })
    }

    /// Describes the processor `id` as one whose registers live in `page`,
    /// neither valid nor running.
    ///
    /// The physical processor named is the same identifier: each virtual
    /// processor runs on the physical one it is named after.
    ///
    /// # Errors
    ///
    /// [`AvicError::IdBeyondTable`] for an identifier past the largest index,
    /// or [`AvicError::IdDescribedTwice`] for one already described — two
    /// processors answering to one identifier would share an entry that can
    /// name only one of their pages.
    pub(crate) fn describe(&mut self, id: ApicId, page: PhysAddr) -> Result<(), AvicError> {
        let beyond = AvicError::IdBeyondTable {
            id: id.get(),
            max_index: self.max_index,
        };
        let index = usize::try_from(id.get()).map_err(|_| beyond)?;
        let host = u16::try_from(id.get()).map_err(|_| beyond)?;
        let slot = self.entries.get_mut(index).ok_or(beyond)?;
        // A described entry names a page out of the reserved chunk, which is
        // never physical page zero, so the empty entry is what "undescribed" is.
        if *slot != PhysicalApicEntry::new() {
            return Err(AvicError::IdDescribedTwice { id: id.get() });
        }
        *slot = PhysicalApicEntry::new()
            .with_backing_page_address(page)
            .with_host_apic_id(host);
        Ok(())
    }

    /// The allocation order of the frame run the table fits in.
    pub(crate) fn order(&self) -> usize {
        let bytes = self.entries.len() * size_of::<PhysicalApicEntry>();
        let pages = bytes.div_ceil(paging::as_usize(chunk::FRAME_SIZE));
        pages.next_power_of_two().trailing_zeros() as usize
    }

    /// Stores the table in the run at `at`, which [`Layout::order`] sized, and
    /// answers with the entries as the atomic words every later access uses.
    ///
    /// # Errors
    ///
    /// [`PagingError`] if the window does not reach the whole run.
    pub(crate) fn place(
        self,
        window: DirectMap,
        at: PhysAddr,
    ) -> Result<&'static [AtomicU64], PagingError> {
        let bytes = self.entries.len() * size_of::<PhysicalApicEntry>();
        let first = window.bytes_ptr::<AtomicU64>(at, bytes)?;
        // SAFETY: the run was allocated out of the reserved chunk for this table
        // immediately before this call and is never released, so it is RAM that
        // lives as long as the machine; `bytes_ptr` proved the window reaches all
        // of it and that it is aligned for a quadword; the allocator zeroed it,
        // which is a valid run of atomic words; and nothing reaches it except
        // through the slice formed here and the hardware's own aligned accesses.
        let entries: &'static [AtomicU64] =
            unsafe { core::slice::from_raw_parts(first.as_ptr(), self.entries.len()) };
        for (word, entry) in entries.iter().zip(self.entries.iter()) {
            word.store(entry.into_bits(), Ordering::Release);
        }
        Ok(entries)
    }

    /// The entries as atomic words of a table of the test's own.
    #[cfg(test)]
    pub(crate) fn into_words(self) -> Box<[AtomicU64]> {
        self.entries
            .iter()
            .map(|entry| AtomicU64::new(entry.into_bits()))
            .collect()
    }
}

/// The table as it is read and changed at runtime.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entries<'t> {
    entries: &'t [AtomicU64],
}

impl<'t> Entries<'t> {
    /// The table over `entries`.
    pub(crate) const fn new(entries: &'t [AtomicU64]) -> Self {
        Self { entries }
    }

    /// The entry of the processor `id`, if the table holds one.
    pub(crate) fn entry(self, id: ApicId) -> Option<&'t AtomicU64> {
        self.entries.get(usize::try_from(id.get()).ok()?)
    }

    /// Lets the hardware deliver into the page of `id`.
    pub(crate) fn validate(self, id: ApicId) {
        if let Some(entry) = self.entry(id) {
            entry.fetch_or(VALID, Ordering::SeqCst);
        }
    }

    /// Stops the hardware delivering into the page of `id`, and withdraws that
    /// it is running.
    pub(crate) fn invalidate(self, id: ApicId) {
        if let Some(entry) = self.entry(id) {
            entry.fetch_and(!(VALID | RUNNING), Ordering::SeqCst);
        }
    }

    /// Says whether `id` is inside its guest.
    ///
    /// Sequentially consistent, because clearing it before a halt and then
    /// scanning the request bank is one half of the protocol that stops a
    /// wake being lost, and setting a request bit and then reading this is
    /// the other.
    pub(crate) fn set_running(self, id: ApicId, running: bool) {
        if let Some(entry) = self.entry(id) {
            if running {
                entry.fetch_or(RUNNING, Ordering::SeqCst);
            } else {
                entry.fetch_and(!RUNNING, Ordering::SeqCst);
            }
        }
    }

    /// Whether `id` is inside its guest with delivery into its page allowed,
    /// which is when a doorbell reaches it without an exit.
    pub(crate) fn running(self, id: ApicId) -> bool {
        self.entry(id).is_some_and(|entry| {
            entry.load(Ordering::SeqCst) & (VALID | RUNNING) == VALID | RUNNING
        })
    }

    /// The entry at `index`, as a value.
    pub(crate) fn read(self, index: usize) -> Option<PhysicalApicEntry> {
        self.entries
            .get(index)
            .map(|entry| PhysicalApicEntry::from_bits(entry.load(Ordering::Relaxed)))
    }

    /// How many entries the table holds.
    pub(crate) const fn count(self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    //! Sizing, refusals, the shape of an entry, and what each change to one
    //! leaves of the rest of it.

    use alloc::boxed::Box;
    use core::sync::atomic::{AtomicU64, Ordering};

    use cpu::ApicId;
    use svm::avic::{
        MAX_PHYSICAL_ID, PhysicalApicEntry, X2_EXTENDED_MAX_PHYSICAL_ID, X2_MAX_PHYSICAL_ID,
    };
    use x86_64::PhysAddr;

    use super::{Entries, Layout, RUNNING, VALID};
    use crate::AvicError;

    const WIDEST: u16 = X2_EXTENDED_MAX_PHYSICAL_ID;

    fn table() -> Box<[AtomicU64]> {
        let mut layout = Layout::new(0x20, WIDEST).expect("a table the face can name");
        layout
            .describe(ApicId::new(3), PhysAddr::new(0x0012_3000))
            .expect("an identifier in range");
        layout
            .describe(ApicId::new(4), PhysAddr::new(0x0045_6000))
            .expect("an identifier in range");
        layout.into_words()
    }

    #[test]
    fn the_table_is_sized_by_its_largest_index() {
        for (max_index, entries, order) in [
            (0x0FE_u16, 255_usize, 0_usize),
            (0x1FF, 512, 0),
            (0x7FF, 2048, 2),
            (0xFFF, 4096, 3),
        ] {
            let layout = Layout::new(max_index, WIDEST).expect("a table the face can name");
            assert_eq!(layout.entries.len(), entries, "{max_index:#x}");
            assert_eq!(layout.order(), order, "{max_index:#x}");
        }
    }

    #[test]
    fn each_face_refuses_the_index_it_cannot_name() {
        for (limit, over) in [(MAX_PHYSICAL_ID, 0x0FF_u16), (X2_MAX_PHYSICAL_ID, 0x200)] {
            assert!(Layout::new(limit, limit).is_ok());
            assert_eq!(
                Layout::new(over, limit).unwrap_err(),
                AvicError::IndexBeyondMode {
                    max_index: over,
                    limit
                }
            );
        }
        assert_eq!(
            Layout::new(0x1000, WIDEST).unwrap_err(),
            AvicError::TableTooLarge { entries: 4097 }
        );
    }

    #[test]
    fn an_entry_names_its_page_and_processor_and_promises_nothing() {
        let words = table();
        let entry = Entries::new(&words).read(3).expect("described");
        assert_eq!(entry.backing_page_address(), PhysAddr::new(0x0012_3000));
        assert_eq!(entry.host_apic_id(), 3);
        assert!(!entry.valid() && !entry.is_running());
        assert_eq!(Entries::new(&words).read(2), Some(PhysicalApicEntry::new()));
    }

    #[test]
    fn an_identifier_beyond_the_table_or_described_twice_is_refused() {
        let mut layout = Layout::new(0xFF, WIDEST).expect("a table the face can name");
        assert_eq!(
            layout
                .describe(ApicId::new(0x100), PhysAddr::new(0x1000))
                .unwrap_err(),
            AvicError::IdBeyondTable {
                id: 0x100,
                max_index: 0xFF
            }
        );
        layout
            .describe(ApicId::new(7), PhysAddr::new(0x1000))
            .expect("in range");
        assert_eq!(
            layout
                .describe(ApicId::new(7), PhysAddr::new(0x2000))
                .unwrap_err(),
            AvicError::IdDescribedTwice { id: 7 }
        );
    }

    #[test]
    fn the_promises_change_only_their_own_bits() {
        // A mask that reached past its bit would point a peer's hardware at
        // another page or another physical processor.
        let words = table();
        let entries = Entries::new(&words);
        let described = words[3].load(Ordering::Relaxed);
        let id = ApicId::new(3);

        entries.validate(id);
        assert_eq!(words[3].load(Ordering::Relaxed), described | VALID);
        assert!(!entries.running(id), "valid alone is not running");

        entries.set_running(id, true);
        assert_eq!(
            words[3].load(Ordering::Relaxed),
            described | VALID | RUNNING
        );
        assert!(entries.running(id));

        entries.set_running(id, false);
        assert_eq!(words[3].load(Ordering::Relaxed), described | VALID);

        entries.set_running(id, true);
        entries.invalidate(id);
        assert_eq!(words[3].load(Ordering::Relaxed), described);
        assert!(!entries.running(id));

        // The neighbour is untouched by all of it.
        assert_eq!(
            Entries::new(&words).read(4).map(|entry| entry.valid()),
            Some(false)
        );
    }

    #[test]
    fn running_without_valid_is_not_running() {
        // Withdrawing delivery withdraws running with it; a stray running bit
        // on an invalid entry must still not make a sender skip the wake.
        let words = table();
        words[3].fetch_or(RUNNING, Ordering::Relaxed);
        assert!(!Entries::new(&words).running(ApicId::new(3)));
    }

    #[test]
    fn an_identifier_the_table_does_not_hold_is_ignored() {
        let words = table();
        let entries = Entries::new(&words);
        let beyond = ApicId::new(0x21);
        entries.validate(beyond);
        entries.set_running(beyond, true);
        assert!(!entries.running(beyond));
        assert_eq!(entries.count(), 0x21);
    }
}
