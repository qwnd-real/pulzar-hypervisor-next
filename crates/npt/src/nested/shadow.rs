//! What each composed table is, kept beside it: one record per frame of the
//! pool.
//!
//! Written once, when the table is built and before anything can reach it, and
//! read without a lock by every description that passes through the table —
//! which reads it after the entry naming the table, and so after everything
//! written before that entry was published. A record changes again only once
//! the table has been retired and its frame handed out for another, by which
//! time nothing that could read it as the old one is still reading.
//!
//! The exceptions are the fields the tracker and the queue of tables to retire
//! thread their lists through, and the count of writes to the guest's table
//! since a description last passed through: those change under the lock of
//! whatever owns them, or are only ever a hint.

use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use paging::{DirectMap, Frames};
use x86_64::PhysAddr;

use crate::{
    NptError,
    nested::{
        layout::{Mapping, Source},
        pool::carve,
    },
    tree::walk::Level,
};

/// One record per frame of the pool.
#[derive(Debug)]
pub(crate) struct Shadows {
    records: &'static [Record],
}

/// What one composed table is.
#[derive(Debug)]
#[repr(C, align(64))]
pub(crate) struct Record {
    /// What it is, its level and its root, packed by [`Form`].
    form: AtomicU64,
    /// The guest's page each of its two registrations with the tracker is for,
    /// zero where it has none.
    pages: [AtomicU64; 2],
    /// The guest's entry naming it, or the guest's large page it splits,
    /// accessed and dirty bits cleared.
    parent: AtomicU64,
    /// The first guest's guest's physical address it describes.
    base: AtomicU64,
    /// How its entries correspond to the guest's table of each registration,
    /// packed, zero where there is none.
    mappings: [AtomicU64; 2],
    /// The next table on the tracker's list for the page of each registration.
    pub(crate) links: [AtomicU32; 2],
    /// Writes to the guest's table since a description last passed through.
    pub(crate) writes: AtomicU32,
    /// The next table on whichever queue it is on.
    pub(crate) queued: AtomicU32,
}

/// What a composed table is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The root of its tree.
    Root,
    /// Connecting levels the guest's format lacks.
    Structural,
    /// A shadow of one of the guest's tables.
    Shadow,
    /// A split of one of the guest's large pages.
    Split,
}

/// What a record says of its table, out of the one word that packs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Form {
    /// What the table is.
    pub(crate) kind: Kind,
    /// The level its entries are at.
    pub(crate) level: Level,
    /// Which root it is under.
    pub(crate) root: u16,
}

impl Form {
    /// The word this packs into.
    const fn packed(self) -> u64 {
        let kind = match self.kind {
            Kind::Root => 1,
            Kind::Structural => 2,
            Kind::Shadow => 3,
            Kind::Split => 4,
        };
        kind | ((self.level as u64) << 8) | ((self.root as u64) << 16)
    }

    /// What `word` packs, or `None` for the word of a record nothing was ever
    /// written into.
    const fn unpacked(word: u64) -> Option<Self> {
        let kind = match word & 0xFF {
            1 => Kind::Root,
            2 => Kind::Structural,
            3 => Kind::Shadow,
            4 => Kind::Split,
            _ => return None,
        };
        let level = match (word >> 8) & 0xFF {
            1 => Level::Page,
            2 => Level::Directory,
            3 => Level::Pointer,
            4 => Level::Root,
            _ => return None,
        };
        // Masked to sixteen bits first, so nothing is lost.
        let root = ((word >> 16) & 0xFFFF) as u16;
        Some(Self { kind, level, root })
    }
}

impl Shadows {
    /// A record for each of the pool's `count` frames, carved out of `frames`.
    ///
    /// # Errors
    ///
    /// As [`carve`].
    pub(crate) fn create(
        frames: &mut Frames,
        window: DirectMap,
        count: u32,
    ) -> Result<Self, NptError> {
        let count = paging::as_usize(u64::from(count));
        let records = carve::<Record>(frames, window, count)?;
        // SAFETY: the frames were carved for these records alone and are never
        // given back, aligned to a frame and so to a record's cache lines, and
        // every field of a record is an atomic integer, valid as the zeroes the
        // allocator wrote. Nothing makes an exclusive reference to them.
        let records = unsafe { core::slice::from_raw_parts(records.as_ptr(), count) };
        Ok(Self { records })
    }

    /// The record of frame `index` of the pool.
    pub(crate) fn get(&self, index: u32) -> Option<&Record> {
        self.records.get(paging::as_usize(u64::from(index)))
    }
}

impl Record {
    /// Makes this the record of a table built to describe `source` at `level`,
    /// under root `root`, from guest's guest's physical address `base` up.
    ///
    /// Nothing is registered: the registrations are added as the tracker
    /// takes them.
    pub(crate) fn build(&self, source: Source, level: Level, root: u16, base: u64) {
        let (kind, page, parent) = match source {
            Source::Structural => (Kind::Structural, 0, 0),
            Source::Shadow { page, parent, .. } => (Kind::Shadow, page.as_u64(), parent),
            Source::Split { leaf } => (Kind::Split, 0, leaf),
        };
        self.form
            .store(Form { kind, level, root }.packed(), Ordering::Relaxed);
        // The page the table shadows is what it is checked against even while
        // nothing is registered for it, which a root in which nothing is
        // watched is.
        self.pages[0].store(page, Ordering::Relaxed);
        self.pages[1].store(0, Ordering::Relaxed);
        self.parent.store(parent, Ordering::Relaxed);
        self.base.store(base, Ordering::Relaxed);
        for mapping in &self.mappings {
            mapping.store(0, Ordering::Relaxed);
        }
        self.writes.store(0, Ordering::Relaxed);
    }

    /// Makes this the record of the root table of root `root`.
    pub(crate) fn build_root(&self, root: u16) {
        self.build(Source::Structural, Level::Root, root, 0);
        self.form.store(
            Form {
                kind: Kind::Root,
                level: Level::Root,
                root,
            }
            .packed(),
            Ordering::Relaxed,
        );
    }

    /// What the table is.
    pub(crate) fn form(&self) -> Option<Form> {
        Form::unpacked(self.form.load(Ordering::Relaxed))
    }

    /// Whether the table describes `source`, its parent compared without the
    /// accessed and dirty bits.
    pub(crate) fn describes(&self, source: Source) -> bool {
        let Some(form) = self.form() else {
            return false;
        };
        match source {
            Source::Structural => form.kind == Kind::Structural,
            Source::Shadow { page, parent, .. } => {
                matches!(form.kind, Kind::Shadow | Kind::Root)
                    && self.page() == page
                    && self.parent.load(Ordering::Relaxed) == parent
            }
            Source::Split { leaf } => {
                form.kind == Kind::Split && self.parent.load(Ordering::Relaxed) == leaf
            }
        }
    }

    /// Makes a root shadow `page`, named by `parent`: what a five-level root
    /// becomes when the guest's first entry names a different table.
    pub(crate) fn resource(&self, page: PhysAddr, parent: u64) {
        self.pages[0].store(page.as_u64(), Ordering::Relaxed);
        self.parent.store(parent, Ordering::Relaxed);
    }

    /// The guest's table the table shadows, zero where it shadows none.
    pub(crate) fn page(&self) -> PhysAddr {
        PhysAddr::new_truncate(self.pages[0].load(Ordering::Relaxed))
    }

    /// The guest's entry naming the table, or the large page it splits,
    /// accessed and dirty bits cleared.
    pub(crate) fn parent(&self) -> u64 {
        self.parent.load(Ordering::Relaxed)
    }

    /// The first guest's guest's physical address the table describes.
    pub(crate) fn base(&self) -> u64 {
        self.base.load(Ordering::Relaxed)
    }

    /// The guest's page registration `which` is for, and how the entries
    /// correspond, where there is one.
    pub(crate) fn registration(&self, which: usize) -> Option<(PhysAddr, Mapping)> {
        let mapping = Mapping::unpacked(self.mappings.get(which)?.load(Ordering::Relaxed))?;
        let page = self.pages.get(which)?.load(Ordering::Relaxed);
        Some((PhysAddr::new_truncate(page), mapping))
    }

    /// Records registration `which` as made, for `page` and `mapping`.
    pub(crate) fn registered(&self, which: usize, page: PhysAddr, mapping: Mapping) {
        if let (Some(at), Some(how)) = (self.pages.get(which), self.mappings.get(which)) {
            at.store(page.as_u64(), Ordering::Relaxed);
            how.store(mapping.packed(), Ordering::Relaxed);
        }
    }

    /// Records registration `which` as given up.
    pub(crate) fn unregistered(&self, which: usize) {
        if let Some(how) = self.mappings.get(which) {
            how.store(0, Ordering::Relaxed);
        }
    }
}

const _: () = assert!(
    size_of::<Record>() == 128,
    "a record is two cache lines, so no two tables' records share one",
);
