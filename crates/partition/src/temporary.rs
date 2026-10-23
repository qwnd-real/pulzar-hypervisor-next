//! A bootstrap RAM page whose accesses are reported as events, not MMIO.
//!
//! Trapping is limited to the single-processor bootstrap, before any guest's
//! guest runs. The token retains release progress so cleanup can be retried
//! without removing a replacement region or losing an outstanding barrier.

use npt::{Answered, Change, Leaf, RegionTag, Trap};
use paging::{AddressSpace, chunk};
use spin::Mutex;
use x86_64::PhysAddr;

use crate::{Asid, Partition, PartitionError};

impl Partition {
    /// Makes one unclaimed, identity-backed RAM page not present.
    ///
    /// This is for the single-processor bootstrap: no other processor may be
    /// started and no guest's guest may run until the trap has been released.
    /// The page must be aligned and must not be interposed, backed, exposed,
    /// sunk or watched. No device is registered; the event handler must answer
    /// its faults before ordinary MMIO dispatch.
    ///
    /// The caller retains the token until cleanup and its barrier succeed.
    /// Both this change and the release change belong to [`Self::barrier`],
    /// called after letting go of the address space's lock.
    ///
    /// # Errors
    ///
    /// [`PartitionError::TemporaryBootstrap`] unless exactly one processor is
    /// online, [`PartitionError::TemporaryPage`] if the page is not eligible,
    /// [`PartitionError::Paging`] if its host mapping cannot be checked, or
    /// [`PartitionError::Npt`] if its geometry or protection is refused.
    pub fn trap_page(
        &self,
        space: &mut AddressSpace,
        page: PhysAddr,
    ) -> Result<(TrappedPage, Change), PartitionError> {
        if cpu::online_count() != 1 {
            return Err(PartitionError::TemporaryBootstrap);
        }
        npt::Range::new(page, chunk::FRAME_SIZE).map_err(npt::NptError::from)?;
        let window = space.direct_map();
        let refused = PartitionError::TemporaryPage { gpa: page.as_u64() };
        if window != self.npt.window()
            || !eligible(
                page,
                space.frames().chunk_base(),
                self.npt.region(page),
                self.npt.backing(page),
                self.npt.leaf(page)?,
            )
        {
            return Err(refused);
        }
        let address = window.reach(page, chunk::FRAME_SIZE)?;
        if space.direct_walk().translate(address)? != Some(page) {
            return Err(refused);
        }
        let (tag, change) =
            self.npt
                .protect(space.frames(), page, chunk::FRAME_SIZE, Trap::Everything)?;
        Ok((
            TrappedPage {
                page,
                tag,
                owner: self.asid,
                release: Mutex::new(Release::Active),
            },
            change,
        ))
    }

    /// Releases only the temporary trap identified by `trap`.
    ///
    /// The page returns to demand-mapped ordinary RAM, not necessarily the
    /// original leaf size. The returned change must be passed to
    /// [`Self::barrier`] outside the address space's lock before cleanup is
    /// complete. Dropping a token does not release its page.
    ///
    /// A successful release remembers its change, so a retry after a failed
    /// barrier returns that same change without changing any mapping. If NPT
    /// removed the region before failing, a retry checks the remaining mapping
    /// and owes a conservative barrier for any tables already detached.
    ///
    /// # Errors
    ///
    /// [`PartitionError::TemporaryOwnership`] if the token belongs elsewhere,
    /// the page has replacement ownership or a device now answers its region,
    /// or [`PartitionError::Npt`] if the tree cannot be reached or released.
    /// The caller must keep the token and stop guest execution on failure.
    pub fn release_page(&self, trap: &TrappedPage) -> Result<Change, PartitionError> {
        let refused = PartitionError::TemporaryOwnership {
            gpa: trap.page.as_u64(),
        };
        if trap.owner != self.asid {
            return Err(refused);
        }
        let mut release = trap.release.lock();
        if let Release::Done(change) = *release {
            return Ok(change);
        }
        let region = self.npt.region(trap.page);
        if matches!(*release, Release::Started) {
            // The original record was removed before the failed tree work.
            // A new record, even with the same recycled tag, is not ours.
            if region.is_some()
                || self.npt.backing(trap.page).is_some()
                || !ordinary_leaf(self.npt.leaf(trap.page)?)
            {
                return Err(refused);
            }
            let change = Change::Tightened {
                first: trap.page,
                bytes: chunk::FRAME_SIZE,
            };
            *release = Release::Done(change);
            return Ok(change);
        }
        // Hold device registration out until the record is removed. Nothing
        // answering ordinary RAM may become a device we silently unregister.
        let devices = self.devices.read();
        if !matches_region(trap.page, trap.tag, region) || devices.answers(trap.tag) {
            return Err(refused);
        }
        *release = Release::Started;
        let change = self.npt.release(trap.page, chunk::FRAME_SIZE)?;
        *release = Release::Done(change);
        Ok(change)
    }
}

/// Ownership of one temporary, non-MMIO RAM trap.
///
/// Not cloneable: only the partition that armed it can release it, and release
/// progress belongs to this token. Keep it until release and its barrier
/// succeed; dropping it performs no cleanup.
#[must_use]
#[derive(Debug)]
pub struct TrappedPage {
    page: PhysAddr,
    tag: RegionTag,
    owner: Asid,
    release: Mutex<Release>,
}

impl TrappedPage {
    /// The guest physical page whose accesses are trapped.
    #[must_use]
    pub const fn page(&self) -> PhysAddr {
        self.page
    }
}

/// Whether release has begun, and the barrier owed once it completes.
#[derive(Clone, Copy, Debug)]
enum Release {
    /// The region still belongs to the token.
    Active,
    /// Removal was attempted; cleanup may have failed after forgetting it.
    Started,
    /// The mapping is released, with this change still owed by the caller.
    Done(Change),
}

/// Whether the page is outside the owned chunk and has no other owner.
///
/// Both the record of a region answering for it and the record of a carried
/// backing include what is outside the page itself: a region or backing only
/// somewhere near is not ownership this one can share.
fn eligible(
    page: PhysAddr,
    chunk_base: PhysAddr,
    region: Option<Answered>,
    backing: Option<PhysAddr>,
    leaf: Option<Leaf>,
) -> bool {
    page.is_aligned(chunk::FRAME_SIZE)
        && page.as_u64().wrapping_sub(chunk_base.as_u64()) >= chunk::CHUNK_SIZE
        && region.is_none()
        && backing.is_none()
        && ordinary_leaf(leaf)
}

/// An absent ordinary page, or a present identity leaf with every permission
/// and nothing watching its writes.
fn ordinary_leaf(leaf: Option<Leaf>) -> bool {
    leaf.is_none_or(|leaf| {
        leaf.base == leaf.frame && leaf.access == npt::Access::all() && !leaf.tracked
    })
}

/// Whether the region is exactly the one page and tag the token owns.
fn matches_region(page: PhysAddr, tag: RegionTag, region: Option<Answered>) -> bool {
    region.is_some_and(|region| {
        region.tag == tag
            && region.range.base() == page
            && region.range.bytes() == chunk::FRAME_SIZE
    })
}

#[cfg(test)]
mod tests {
    //! Page eligibility and exact ownership without privileged guest execution.

    use npt::{Access, Answered, Leaf, Level, Range, RegionTag};
    use paging::chunk;
    use x86_64::PhysAddr;

    use super::{eligible, matches_region, ordinary_leaf};

    #[test]
    fn ordinary_identity_pages_may_be_absent_or_huge() {
        let page = PhysAddr::new(chunk::CHUNK_SIZE);
        for level in [Level::Page, Level::Directory, Level::Pointer] {
            let leaf = leaf(page, level);
            assert!(eligible(page, PhysAddr::zero(), None, None, Some(leaf)));
        }
        assert!(eligible(page, PhysAddr::zero(), None, None, None));
    }

    #[test]
    fn unaligned_and_owned_pages_are_refused_even_when_not_described() {
        let outside = PhysAddr::new(chunk::CHUNK_SIZE);
        assert!(!eligible(
            outside + 1_u64,
            PhysAddr::zero(),
            None,
            None,
            None,
        ));
        for page in [
            PhysAddr::zero(),
            PhysAddr::new(chunk::PORTAL_OFFSET),
            outside - chunk::FRAME_SIZE,
        ] {
            assert!(!eligible(page, PhysAddr::zero(), None, None, None));
        }
    }

    #[test]
    fn regions_and_identity_backing_still_belong_to_someone_else() {
        let page = PhysAddr::new(chunk::CHUNK_SIZE);
        let region = region(page, chunk::FRAME_SIZE, RegionTag::new(0));
        assert!(!eligible(page, PhysAddr::zero(), Some(region), None, None));
        assert!(!eligible(
            page,
            PhysAddr::zero(),
            None,
            Some(page),
            Some(leaf(page, Level::Page)),
        ));
    }

    #[test]
    fn remapped_restricted_and_watched_leaves_are_refused() {
        let page = PhysAddr::new(chunk::CHUNK_SIZE);
        let ordinary = leaf(page, Level::Page);
        assert!(!ordinary_leaf(Some(Leaf {
            frame: page + chunk::FRAME_SIZE,
            ..ordinary
        })));
        for access in [Access::empty(), Access::WRITE, Access::EXECUTE] {
            assert!(!ordinary_leaf(Some(Leaf { access, ..ordinary })));
        }
        assert!(!ordinary_leaf(Some(Leaf {
            tracked: true,
            ..ordinary
        })));
    }

    #[test]
    fn release_matches_only_the_exact_page_extent_and_tag() {
        let page = PhysAddr::new(chunk::CHUNK_SIZE);
        let tag = RegionTag::new(0);
        assert!(matches_region(
            page,
            tag,
            Some(region(page, chunk::FRAME_SIZE, tag)),
        ));
        for other in [
            None,
            Some(region(page, chunk::FRAME_SIZE, RegionTag::new(1))),
            Some(region(page + chunk::FRAME_SIZE, chunk::FRAME_SIZE, tag)),
            Some(region(page, 2 * chunk::FRAME_SIZE, tag)),
        ] {
            assert!(!matches_region(page, tag, other));
        }
    }

    /// An identity leaf of the requested size containing `page`.
    fn leaf(page: PhysAddr, level: Level) -> Leaf {
        let size = match level {
            Level::Page => chunk::FRAME_SIZE,
            Level::Directory => chunk::CHUNK_ALIGN,
            Level::Pointer => 1 << 30,
            Level::Root => 1 << 39,
        };
        let base = page.align_down(size);
        Leaf {
            base,
            level,
            frame: base,
            access: Access::all(),
            tracked: false,
        }
    }

    /// A named region for the ownership comparisons.
    fn region(page: PhysAddr, bytes: u64, tag: RegionTag) -> Answered {
        Answered {
            tag,
            range: Range::new(page, bytes).expect("a test region is page aligned"),
        }
    }
}
