//! Handing out the tags a guest's cached translations are kept apart by.
//!
//! Translations in the processor's buffers are tagged with an address space
//! identifier, which is what lets a guest's survive the hypervisor running and
//! another guest's coexist with them. Without that, every entry into a guest
//! and every exit from one would have to throw the buffers away.
//!
//! The tag is per address space rather than per virtual processor: under nested
//! paging a guest's identifier goes with its *physical* address space, so every
//! processor of one guest shares one, and a guest keeps it across all of its
//! own virtual address spaces. That is why this is allocated once per partition
//! and not once per virtual processor.
//!
//! # Zero is not available
//!
//! Identifier zero is the host's, and it is what the processor reverts to on
//! every exit. A control block naming it is refused outright, so the allocator
//! starts at one rather than treating zero as a valid answer that happens to
//! fail later.
//!
//! # How many there are is the processor's to say
//!
//! The count comes from the extension's own feature leaf and differs between
//! machines by more than an order of magnitude. A machine reporting fewer than
//! two can run no guest at all, which is checked where the extension is enabled
//! rather than here.
//!
//! # A guest's guests get a block of their own
//!
//! A guest that runs guests of its own hands them identifiers out of a count it
//! was told, and every one of those has to become an identifier of the
//! processor's. That mapping is an addition rather than a table, which needs
//! the processor's side to be one contiguous run: [`Asids::take_block`] sets
//! one aside in one piece.
//!
//! # The hypervisor's own guests are left theirs
//!
//! An image built with a TPM of its own runs that TPM as a guest of its own,
//! which needs an identifier outside both the guest's and its guests' block.
//! The block is sized to leave it one, so it is there to [`Asids::take`]
//! whether the block was set aside before it or after.

use core::sync::atomic::{AtomicU32, Ordering};

use crate::PartitionError;

/// The tag one guest's cached translations carry.
///
/// A newtype rather than a bare number because the value has a rule attached
/// that a number does not carry: zero is the host's. Nothing can construct one
/// holding zero, so a control block programmed from one of these cannot name
/// the host's address space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Asid(u32);

impl Asid {
    /// The identifier as a control block holds it.
    #[must_use]
    pub const fn number(self) -> u32 {
        self.0
    }
}

/// A contiguous run of identifiers set aside in one piece.
///
/// What a guest's own guests are tagged out of: the guest's identifier `a` is
/// the processor's `base + a - 1`, so the run has to be contiguous and nothing
/// else may be given an identifier inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AsidBlock {
    base: u32,
    count: u32,
}

impl AsidBlock {
    /// The first identifier of the run.
    #[must_use]
    pub const fn base(self) -> u32 {
        self.base
    }

    /// How many identifiers the run holds.
    #[must_use]
    pub const fn count(self) -> u32 {
        self.count
    }
}

/// The machine's supply of identifiers.
///
/// One counter, handing out ascending values and never reusing one. Reuse is a
/// real requirement for a hypervisor that creates and destroys guests, because
/// an identifier handed back carries whatever the previous guest left in the
/// translation buffers — but nothing here destroys a guest, and an allocator
/// with a free list nothing ever puts anything on is a free list that has never
/// been tested.
#[derive(Debug)]
pub struct Asids {
    next: AtomicU32,
    count: u32,
}

impl Asids {
    /// The supply a processor reporting `count` identifiers has.
    ///
    /// `count` is what the extension's feature leaf reports, so it counts the
    /// host's own identifier along with the guests'.
    #[must_use]
    pub const fn new(count: u32) -> Self {
        Self {
            next: AtomicU32::new(FIRST_GUEST),
            count,
        }
    }

    /// An identifier no guest has been given.
    ///
    /// # Errors
    ///
    /// [`PartitionError::OutOfAsids`] once every identifier the processor
    /// supports has been handed out.
    pub fn take(&self) -> Result<Asid, PartitionError> {
        let asid = self.next.fetch_add(1, Ordering::Relaxed);
        if asid >= self.count {
            // Put it back, so that a machine that has run out reports running
            // out rather than eventually wrapping onto the host's identifier.
            self.next.store(self.count, Ordering::Relaxed);
            return Err(PartitionError::OutOfAsids { count: self.count });
        }
        Ok(Asid(asid))
    }

    /// `count` identifiers no guest has been given, as one contiguous run.
    ///
    /// All of them or none: a run that does not fit leaves the supply exactly
    /// as it was, so a later [`Asids::take`] still finds what is left.
    ///
    /// # Errors
    ///
    /// [`PartitionError::OutOfAsids`] if fewer than `count` identifiers are
    /// left.
    pub fn take_block(&self, count: u32) -> Result<AsidBlock, PartitionError> {
        let base = self
            .next
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |next| {
                next.checked_add(count).filter(|&end| end <= self.count)
            })
            .map_err(|_| PartitionError::OutOfAsids { count: self.count })?;
        Ok(AsidBlock { base, count })
    }

    /// How many identifiers the processor reports, the host's own included.
    #[must_use]
    pub const fn count(&self) -> u32 {
        self.count
    }
}

/// How many identifiers a guest's own guests are given on a processor that
/// reports `count` of them.
///
/// Every identifier left once the host has its own, the guest has been given
/// one and the hypervisor's own guests theirs — up to [`MOST_NESTED`]. The
/// guest is told this same number as the count its processor reports, its own
/// zero among them.
#[must_use]
pub(crate) const fn nested_count(count: u32) -> u32 {
    let left = count.saturating_sub(CLAIMED_FIRST + SERVICE);
    if left < MOST_NESTED {
        left
    } else {
        MOST_NESTED
    }
}

/// The most identifiers a guest's own guests are given, whatever the processor
/// reports.
///
/// No processor of the architecture has reported more than 32 768
/// identifiers, so this is one short of every count a guest running guests of
/// its own has ever been told on real hardware — and a processor reporting
/// more does not show the guest a number nothing it runs has been tried
/// against.
const MOST_NESTED: u32 = 32_767;

/// The identifiers claimed before a guest's guests are given theirs: the
/// host's own, and the one the guest itself is tagged with.
const CLAIMED_FIRST: u32 = 2;

/// The identifiers the hypervisor's own guests are given: one for the TPM's,
/// in an image that has one.
const SERVICE: u32 = if config::VTPM { 1 } else { 0 };

/// The lowest identifier a guest may be given, zero being the host's.
const FIRST_GUEST: u32 = 1;

const _: () = assert!(
    FIRST_GUEST != 0,
    "address space zero is the host's and no guest may be tagged with it",
);

#[cfg(test)]
mod tests {
    //! The supply's arithmetic: the guest's own identifier first, its guests'
    //! block right behind it, the hypervisor's own guests' left over, and a
    //! block that does not fit taking nothing.

    use super::{AsidBlock, Asids, MOST_NESTED, SERVICE, nested_count};
    use crate::PartitionError;

    /// Takes an identifier for each of the hypervisor's own guests.
    fn take_service(asids: &Asids) {
        let count = usize::try_from(SERVICE).expect("a count of identifiers fits");
        for taken in core::iter::repeat_with(|| asids.take()).take(count) {
            taken.expect("an identifier for each of the hypervisor's own guests");
        }
    }

    #[test]
    fn the_block_follows_the_guests_own_identifier() {
        let asids = Asids::new(0x8000);
        let own = asids.take().expect("an identifier for the guest");
        assert_eq!(own.number(), 1);
        let block = asids
            .take_block(nested_count(asids.count()))
            .expect("the rest for the guest's guests");
        assert_eq!(
            block,
            AsidBlock {
                base: 2,
                count: 0x7FFE - SERVICE
            }
        );
        assert_eq!(block.base(), own.number() + 1);
        take_service(&asids);
        assert_eq!(
            asids.take(),
            Err(PartitionError::OutOfAsids { count: 0x8000 }),
            "the block and the hypervisor's own guests used up every identifier"
        );
    }

    #[test]
    fn the_hypervisors_own_guests_may_come_before_the_block() {
        let asids = Asids::new(0x8000);
        take_service(&asids);
        asids.take().expect("an identifier for the guest");
        asids
            .take_block(nested_count(asids.count()))
            .expect("the block still fits behind them");
    }

    #[test]
    fn a_block_that_does_not_fit_takes_nothing() {
        let asids = Asids::new(16);
        assert_eq!(
            asids.take_block(16),
            Err(PartitionError::OutOfAsids { count: 16 })
        );
        assert_eq!(
            asids.take_block(u32::MAX),
            Err(PartitionError::OutOfAsids { count: 16 })
        );
        assert_eq!(
            asids.take_block(15),
            Ok(AsidBlock { base: 1, count: 15 }),
            "the failed attempts left the supply as it was"
        );
    }

    #[test]
    fn the_guests_guests_get_what_is_left_up_to_the_cap() {
        assert_eq!(nested_count(0x8000), 0x7FFE - SERVICE);
        assert_eq!(nested_count(0x1_0000), MOST_NESTED);
        assert_eq!(nested_count(MOST_NESTED + 2 + SERVICE), MOST_NESTED);
        assert_eq!(nested_count(4), 2 - SERVICE);
        assert_eq!(nested_count(1), 0);
    }
}
