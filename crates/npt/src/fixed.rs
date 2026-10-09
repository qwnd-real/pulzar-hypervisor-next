//! Nested page tables built once, in full, and never changed afterwards.
//!
//! What a guest of the hypervisor's own runs on: a guest whose whole memory is
//! known before it first runs, every page of it a frame of the chunk the
//! hypervisor set aside for it. Nothing here is described as it is touched,
//! nothing is shared with the guest the hypervisor runs for the machine, and
//! nothing ever narrows or takes back a translation — so none of what makes
//! [`Npt`](crate::Npt) safe to change under a running guest is needed: no map,
//! no lock, no barrier, and no flush beyond the one a first entry never needs.
//!
//! Every page is described on its own, with the permissions it alone has,
//! because the pages of such a guest differ page by page: code that may be
//! run but not written, constants that may only be read, data that may be
//! written but not run. A page that is not described has no translation, so an
//! access to anything but the guest's own memory is a fault — which is what
//! keeps a stack that runs over, or a pointer that strays, from reaching
//! anything at all.
//!
//! The entries are the ones [`Npt`](crate::Npt) writes for the machine's own
//! memory, write-back, so the guest's own page tables decide its memory types
//! and a guest that maps its memory write-back is coherent with the
//! hypervisor's own mapping of the same frames.

use paging::{DirectMap, Frames, cpu::PatIndex};
use x86_64::PhysAddr;

use crate::{
    Access, NptError,
    map::Kind,
    tree::{
        entry::{self, Entry, encode},
        walk::{self, Level},
    },
};

/// A guest's nested page tables, described a page at a time before it runs.
#[derive(Debug)]
pub struct Fixed {
    /// The table `nCR3` names.
    root: PhysAddr,
    /// The window the tables are reached through.
    window: DirectMap,
}

impl Fixed {
    /// Tables that describe nothing yet.
    ///
    /// # Errors
    ///
    /// [`NptError::OutOfFrames`] if the chunk cannot spare the root table, or
    /// [`NptError::Unreachable`] if the window does not reach it.
    pub fn create(frames: &mut Frames, window: DirectMap) -> Result<Self, NptError> {
        Ok(Self {
            root: crate::frame(frames, window)?,
            window,
        })
    }

    /// The value a guest's control block names these tables by, in its nested
    /// table root field.
    #[must_use]
    pub const fn root(&self) -> PhysAddr {
        self.root
    }

    /// Describes the guest page containing `gpa` as the frame containing
    /// `frame`, permitting `access` there and reading always.
    ///
    /// Whatever table the path to the page lacks is taken from `frames`.
    ///
    /// # Errors
    ///
    /// [`NptError::Taken`] if the page is described already, which leaves it
    /// as it was; [`NptError::OutOfFrames`] if the chunk cannot spare a table;
    /// or [`NptError::Unreachable`] if the window does not reach one.
    pub fn map(
        &mut self,
        frames: &mut Frames,
        gpa: PhysAddr,
        frame: PhysAddr,
        access: Access,
    ) -> Result<(), NptError> {
        let mut table = self.root;
        for level in Level::TABLES {
            let index = level.index(gpa);
            let value = walk::load(self.window, table, index)?;
            table = if entry::present(value) {
                entry::frame(value)
            } else {
                let below = crate::frame(frames, self.window)?;
                walk::store(
                    self.window,
                    table,
                    index,
                    encode(Entry::Table { frame: below }),
                )?;
                below
            };
        }
        let index = Level::Page.index(gpa);
        if entry::present(walk::load(self.window, table, index)?) {
            return Err(NptError::Taken {
                gpa: gpa.align_down(Level::Page.span()).as_u64(),
            });
        }
        walk::store(
            self.window,
            table,
            index,
            encode(Entry::Leaf {
                kind: Kind::Ram { spa: frame, access },
                level: Level::Page,
                frame,
                memory: PatIndex::WRITE_BACK,
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    //! What a page is described as, what is left undescribed around it, and a
    //! page described twice.

    use x86_64::PhysAddr;

    use super::Fixed;
    use crate::{Access, Leaf, Level, NptError, tests::reserved, tree::Tree};

    /// Bytes in a page.
    const PAGE: u64 = 0x1000;

    /// What the tables say of the page at `gpa`, read the way the hardware
    /// walks them.
    fn leaf(fixed: &Fixed, window: paging::DirectMap, gpa: u64) -> Option<Leaf> {
        Tree::new(fixed.root(), PhysAddr::zero(), window, false)
            .leaf(PhysAddr::new(gpa))
            .expect("the tables are reachable")
    }

    #[test]
    fn each_page_is_its_own_frame_with_its_own_access() {
        let (mut frames, window) = reserved();
        let mut fixed = Fixed::create(&mut frames, window).expect("a root");
        let pages = [
            (0x20_1000, 0x7_0000, Access::EXECUTE),
            (0x20_2000, 0x7_5000, Access::empty()),
            (0x20_3000, 0x7_3000, Access::WRITE),
            // In another gigabyte, and another half-terabyte, from the others.
            (0x80_4000_0000, 0x7_9000, Access::WRITE),
        ];
        for (gpa, frame, access) in pages {
            fixed
                .map(
                    &mut frames,
                    PhysAddr::new(gpa),
                    PhysAddr::new(frame),
                    access,
                )
                .expect("the page is described");
        }
        for (gpa, frame, access) in pages {
            let leaf = leaf(&fixed, window, gpa).expect("the page is present");
            assert_eq!(leaf.base, PhysAddr::new(gpa));
            assert_eq!(leaf.level, Level::Page, "{gpa:#x} is a page of its own");
            assert_eq!(leaf.frame, PhysAddr::new(frame));
            assert_eq!(leaf.access, access, "{gpa:#x}");
            assert!(!leaf.tracked);
        }
    }

    #[test]
    fn nothing_but_the_pages_described_is_present() {
        let (mut frames, window) = reserved();
        let mut fixed = Fixed::create(&mut frames, window).expect("a root");
        let described = [0x1000, 0x2000, 0x10_0000, 0x20_0000, 0x20_1000];
        for gpa in described {
            fixed
                .map(
                    &mut frames,
                    PhysAddr::new(gpa),
                    PhysAddr::new(0x9_0000),
                    Access::WRITE,
                )
                .expect("the page is described");
        }
        for gpa in (0..0x40_0000).step_by(0x1000) {
            assert_eq!(
                leaf(&fixed, window, gpa).is_some(),
                described.contains(&gpa),
                "{gpa:#x}"
            );
        }
        assert!(leaf(&fixed, window, 1 << 30).is_none());
    }

    #[test]
    fn a_page_is_described_once() {
        let (mut frames, window) = reserved();
        let mut fixed = Fixed::create(&mut frames, window).expect("a root");
        let gpa = PhysAddr::new(0x5000);
        fixed
            .map(&mut frames, gpa, PhysAddr::new(0x8000), Access::EXECUTE)
            .expect("the page is described");
        assert_eq!(
            fixed.map(
                &mut frames,
                gpa + 0x10_u64,
                PhysAddr::new(0x9000),
                Access::WRITE
            ),
            Err(NptError::Taken { gpa: 0x5000 })
        );
        let kept = leaf(&fixed, window, 0x5000).expect("the page is present");
        assert_eq!(
            (kept.frame, kept.access),
            (PhysAddr::new(0x8000), Access::EXECUTE),
            "the first description stands"
        );
        assert!(leaf(&fixed, window, 0x5000 - PAGE).is_none());
    }
}
