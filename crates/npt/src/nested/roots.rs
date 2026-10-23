//! The roots of composed trees: one per set of the guest's nested tables a
//! guest's guest runs on, shared by every processor.
//!
//! A root is found by everything its composition depends on — the guest's root
//! table, the format the guest's paging mode gives its tables, whether those
//! tables can deny execution, whether the guest's guest runs with the
//! guest-mode execute trap, and the guest's page-attribute table — and held
//! by every slot whose block names it. One no slot holds stays built, on the
//! chance that the guest runs that guest again, until more of them are kept
//! than [`WARM`] or the pool needs their tables back.
//!
//! There is a record for every root any slot of any processor could hold at
//! once, and as many again as are kept unheld: so finding room for a root a
//! slot asks for never has to take one away from another slot.

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use paging::{DirectMap, Frames};
use spin::{Mutex, MutexGuard};
use x86_64::PhysAddr;

use crate::{
    NptError,
    nested::{layout::NptFormat, pool::carve},
};

/// Everything a composed tree's contents depend on, which is what finds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootKey {
    /// The guest's root table, as the guest named it: a page, or for the
    /// physical-address extension's four pointers the 32 bytes they are at.
    pub l1_ncr3: PhysAddr,
    /// The format of the guest's tables.
    pub format: NptFormat,
    /// Whether the guest's tables can deny execution, which its own extended
    /// feature register decides.
    pub nxe: bool,
    /// Whether the guest's guest runs with the guest-mode execute trap, under
    /// which an entry of the guest's marking a region supervisor permits
    /// every access rather than none, and a composed leaf carries the mark.
    pub gmet: bool,
    /// Whether the guest's guest runs with the supervisor shadow-stack check,
    /// under which a leaf that is no-execute and marked supervisor is a page
    /// for a shadow stack, and the only kind one reaches.
    pub shadow_stack: bool,
    /// The guest's page-attribute table, which the memory type each of its
    /// leaves selects is an entry of.
    pub l1_pat: u64,
}

/// A root a slot holds, until it lets it go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootRef(pub(crate) u16);

/// The record of every root there can be.
#[derive(Debug)]
pub(crate) struct Roots {
    records: &'static [Root],
    /// Held to find, build, hold or let go of a root, and counting how often
    /// that has happened — which is the clock a root let go of longest ago is
    /// found by.
    lock: Mutex<u64>,
}

/// One root.
///
/// What a description reads without the lock — the table, when it was last
/// emptied, whether anything is watched for it — is read only while a slot
/// holds the root, and so while nothing can rebuild the record.
#[derive(Debug)]
#[repr(C, align(64))]
pub(crate) struct Root {
    /// The root table, as its frame's index in the pool, or [`FREE`].
    table: AtomicU32,
    /// How many slots hold it.
    refs: AtomicU32,
    /// The guest's root table.
    ncr3: AtomicU64,
    /// The format, whether execution can be denied and whether the trap is
    /// on, packed by [`shape`].
    shape: AtomicU64,
    /// The guest's page-attribute table.
    pat: AtomicU64,
    /// [`crate::Npt::tightened`] as it was when the tree was last emptied for
    /// a barrier.
    epoch: AtomicU64,
    /// How many times the tree has been emptied.
    zaps: AtomicU64,
    /// When it was last held or let go, by the lock's clock.
    stamp: AtomicU64,
    /// Whether the tree is emptied at every point the guest flushes its
    /// translations, because something it was composed from could not be
    /// watched.
    flushed: AtomicBool,
}

impl Roots {
    /// A record for each of `count` roots, carved out of `frames`, none of
    /// them holding one.
    ///
    /// # Errors
    ///
    /// As [`carve`].
    pub(crate) fn create(
        frames: &mut Frames,
        window: DirectMap,
        count: usize,
    ) -> Result<Self, NptError> {
        let records = carve::<Root>(frames, window, count)?;
        // SAFETY: the frames were carved for these records alone and are never
        // given back, aligned to a frame and so to a record's cache line, and
        // every field is an atomic, valid as the zeroes the allocator wrote.
        // Nothing makes an exclusive reference to them.
        let records = unsafe { core::slice::from_raw_parts(records.as_ptr(), count) };
        for record in records {
            record.table.store(FREE, Ordering::Relaxed);
        }
        Ok(Self {
            records,
            lock: Mutex::new(0),
        })
    }

    /// Takes the lock every change to which roots exist is made under.
    pub(crate) fn lock(&self) -> MutexGuard<'_, u64> {
        self.lock.lock()
    }

    /// The record of `root`.
    pub(crate) fn get(&self, root: RootRef) -> Option<&Root> {
        self.records.get(usize::from(root.0))
    }

    /// The root built for `key`, held or not.
    pub(crate) fn find(&self, _held: &MutexGuard<'_, u64>, key: RootKey) -> Option<RootRef> {
        self.indexed()
            .find(|(_, record)| record.built() && record.key() == key)
            .map(|(index, _)| index)
    }

    /// A record holding no root.
    pub(crate) fn vacancy(&self, _held: &MutexGuard<'_, u64>) -> Option<RootRef> {
        self.indexed()
            .find(|(_, record)| !record.built())
            .map(|(index, _)| index)
    }

    /// How many roots are built that no slot holds.
    pub(crate) fn warm(&self, _held: &MutexGuard<'_, u64>) -> usize {
        self.records
            .iter()
            .filter(|record| record.built() && record.refs() == 0)
            .count()
    }

    /// The root no slot holds that was let go of longest ago, or with `held`,
    /// the held root that was last held longest ago.
    pub(crate) fn oldest(&self, _held: &MutexGuard<'_, u64>, held: bool) -> Option<RootRef> {
        self.indexed()
            .filter(|(_, record)| record.built() && (record.refs() == 0) != held)
            .min_by_key(|(_, record)| record.stamp.load(Ordering::Relaxed))
            .map(|(index, _)| index)
    }

    /// How many records there are.
    pub(crate) fn capacity(&self) -> usize {
        self.records.len()
    }

    /// How many roots are built, how many of those a slot holds, and how
    /// many are emptied at every flush point.
    pub(crate) fn census(&self, _held: &MutexGuard<'_, u64>) -> (usize, usize, usize) {
        self.records.iter().filter(|record| record.built()).fold(
            (0, 0, 0),
            |(built, held, flushed), record| {
                (
                    built + 1,
                    held + usize::from(record.refs() != 0),
                    flushed + usize::from(record.flushed()),
                )
            },
        )
    }

    /// The first root from record `from` on that is emptied at every flush
    /// point and was built for the guest's tables on the page of `l1_ncr3`.
    pub(crate) fn flushed_for(
        &self,
        _held: &MutexGuard<'_, u64>,
        l1_ncr3: PhysAddr,
        from: usize,
    ) -> Option<RootRef> {
        self.indexed().skip(from).find_map(|(index, record)| {
            (record.built()
                && record.flushed()
                && record.key().l1_ncr3.align_down(PAGE) == l1_ncr3.align_down(PAGE))
            .then_some(index)
        })
    }

    /// Every record, with the reference a slot would hold it by.
    fn indexed(&self) -> impl Iterator<Item = (RootRef, &Root)> {
        (0..=u16::MAX).map(RootRef).zip(self.records.iter())
    }
}

impl Root {
    /// Makes this the record of a root for `key` whose table is frame `table`
    /// of the pool, held by one slot, built when the tables had been made
    /// stricter `epoch` times, at `now` by the clock.
    pub(crate) fn build(&self, key: RootKey, table: u32, epoch: u64, now: u64) {
        self.ncr3.store(key.l1_ncr3.as_u64(), Ordering::Relaxed);
        self.shape.store(
            shape(key.format, key.nxe, key.gmet, key.shadow_stack),
            Ordering::Relaxed,
        );
        self.pat.store(key.l1_pat, Ordering::Relaxed);
        self.refs.store(1, Ordering::Relaxed);
        self.epoch.store(epoch, Ordering::Relaxed);
        self.stamp.store(now, Ordering::Relaxed);
        self.flushed.store(false, Ordering::Relaxed);
        // Last and releasing, so that a record found built is found whole.
        self.table.store(table, Ordering::Release);
    }

    /// Makes this the record of no root, answering the table it had.
    pub(crate) fn demolish(&self) -> u32 {
        self.refs.store(0, Ordering::Relaxed);
        self.table.swap(FREE, Ordering::AcqRel)
    }

    /// Whether a root is built here.
    pub(crate) fn built(&self) -> bool {
        self.table.load(Ordering::Acquire) != FREE
    }

    /// The root table, as its frame's index in the pool.
    pub(crate) fn table(&self) -> u32 {
        self.table.load(Ordering::Acquire)
    }

    /// What the root was built for.
    pub(crate) fn key(&self) -> RootKey {
        let (format, nxe, gmet, shadow_stack) = unshape(self.shape.load(Ordering::Relaxed));
        RootKey {
            l1_ncr3: PhysAddr::new_truncate(self.ncr3.load(Ordering::Relaxed)),
            format,
            nxe,
            gmet,
            shadow_stack,
            l1_pat: self.pat.load(Ordering::Relaxed),
        }
    }

    /// How many slots hold it.
    pub(crate) fn refs(&self) -> u32 {
        self.refs.load(Ordering::Relaxed)
    }

    /// One more slot holds it, at `now`.
    pub(crate) fn hold(&self, now: u64) {
        self.refs.fetch_add(1, Ordering::Relaxed);
        self.stamp.store(now, Ordering::Relaxed);
    }

    /// One slot fewer holds it, at `now`; answers how many still do.
    pub(crate) fn let_go(&self, now: u64) -> u32 {
        let left = self.refs.load(Ordering::Relaxed).saturating_sub(1);
        self.refs.store(left, Ordering::Relaxed);
        self.stamp.store(now, Ordering::Relaxed);
        left
    }

    /// Stamps the root as though held at `now`, so that it is not found the
    /// oldest again straight away.
    pub(crate) fn stamped(&self, now: u64) {
        self.stamp.store(now, Ordering::Relaxed);
    }

    /// When the tree was last emptied for a barrier.
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    /// Records the tree emptied for the barriers counted up to `epoch`.
    ///
    /// Releasing, and stored only once the emptying is done: a processor that
    /// finds this current enters a tree nothing stale is left in.
    pub(crate) fn emptied_for(&self, epoch: u64) {
        self.epoch.store(epoch, Ordering::Release);
    }

    /// How many times the tree has been emptied.
    pub(crate) fn zaps(&self) -> u64 {
        self.zaps.load(Ordering::Acquire)
    }

    /// Counts one more emptying, before it starts: a description that began
    /// before it sees the count move and takes back what it put in.
    pub(crate) fn emptying(&self) {
        self.zaps.fetch_add(1, Ordering::AcqRel);
    }

    /// Whether the tree is emptied at every flush point.
    pub(crate) fn flushed(&self) -> bool {
        self.flushed.load(Ordering::Acquire)
    }

    /// Makes the tree emptied at every flush point, or stops.
    pub(crate) fn flush_on_flush(&self, flushed: bool) {
        self.flushed.store(flushed, Ordering::Release);
    }
}

/// A format, whether execution can be denied, whether the guest-mode execute
/// trap is on and whether the supervisor shadow-stack check is, as one word.
const fn shape(format: NptFormat, nxe: bool, gmet: bool, shadow_stack: bool) -> u64 {
    let format = match format {
        NptFormat::Legacy2 { pse: false } => 1,
        NptFormat::Legacy2 { pse: true } => 2,
        NptFormat::Pae3 => 3,
        NptFormat::Long4 => 4,
        NptFormat::Long5 => 5,
    };
    format | ((nxe as u64) << 8) | ((gmet as u64) << 9) | ((shadow_stack as u64) << 10)
}

/// The format, whether execution can be denied and whether the trap and the
/// check are on, out of the word [`shape`] made of them.
const fn unshape(word: u64) -> (NptFormat, bool, bool, bool) {
    let format = match word & 0xFF {
        1 => NptFormat::Legacy2 { pse: false },
        2 => NptFormat::Legacy2 { pse: true },
        3 => NptFormat::Pae3,
        5 => NptFormat::Long5,
        _ => NptFormat::Long4,
    };
    (
        format,
        word & (1 << 8) != 0,
        word & (1 << 9) != 0,
        word & (1 << 10) != 0,
    )
}

/// Bytes in a page, which is what two roots naming the guest's tables on one
/// page share.
const PAGE: u64 = 4096;

/// How many roots no slot holds are kept built.
pub(crate) const WARM: usize = 16;

/// What a record holding no root has for its table.
const FREE: u32 = u32::MAX;
