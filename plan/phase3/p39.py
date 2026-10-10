def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        assert s.count(old) == 1, (p, old[:200], s.count(old))
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='').write(s)


edit('crates/npt/src/nested/tracker.rs', [
("""    /// How many pages are not yet watched on every processor.
    pub(crate) const fn pending(&self) -> u32 {
        self.pending
    }""", """    /// How many pages are not yet watched on every processor.
    pub(crate) const fn pending(&self) -> u32 {
        self.pending
    }

    /// How many pages are in the table.
    pub(crate) const fn used(&self) -> usize {
        self.used
    }"""),
])

edit('crates/npt/src/nested/roots.rs', [
("""    /// How many records there are.
    pub(crate) fn capacity(&self) -> usize {
        self.records.len()
    }""", """    /// How many records there are.
    pub(crate) fn capacity(&self) -> usize {
        self.records.len()
    }

    /// How many roots are built, how many of those a slot holds, and how
    /// many are emptied at every flush point.
    pub(crate) fn census(&self, _held: &MutexGuard<'_, u64>) -> (usize, usize, usize) {
        self.records
            .iter()
            .filter(|record| record.built())
            .fold((0, 0, 0), |(built, held, flushed), record| {
                (
                    built + 1,
                    held + usize::from(record.refs() != 0),
                    flushed + usize::from(record.flushed()),
                )
            })
    }"""),
])

edit('crates/npt/src/nested/mod.rs', [
("""use core::{
    ops::Range,
    sync::atomic::{AtomicU32, Ordering, fence},
};""", """use core::{
    ops::Range,
    sync::atomic::{AtomicU32, AtomicU64, Ordering, fence},
};"""),
("""use paging::{DirectMap, Frames, cpu::PatIndex};""", """use log::info;
use paging::{DirectMap, Frames, cpu::PatIndex};"""),
("""    /// How many of the guest's pages are pending, for a reader without the
    /// tracker's lock.
    pending: AtomicU32,
}""", """    /// How many of the guest's pages are pending, for a reader without the
    /// tracker's lock.
    pending: AtomicU32,
    /// What has happened to the composed tables, for whoever reports on them.
    counts: Counts,
}

/// Counts of what has happened to the composed tables since they were made,
/// each relaxed and read by nothing but a report.
#[derive(Debug)]
struct Counts {
    /// Leaves put in place.
    placed: AtomicU64,
    /// Descriptions overtaken by a change and taken back.
    raced: AtomicU64,
    /// Tables written too often to watch.
    flooded: AtomicU64,
    /// Pages whose watching was given up on.
    forsaken: AtomicU64,
    /// Times frames were reclaimed.
    reclaimed: AtomicU64,
}

/// One more of something counted.
fn count(counter: &AtomicU64) {
    counter.fetch_add(1, Ordering::Relaxed);
}"""),
("""            reclaiming: Mutex::new(()),
            pending: AtomicU32::new(0),
        })
    }""", """            reclaiming: Mutex::new(()),
            pending: AtomicU32::new(0),
            counts: Counts {
                placed: AtomicU64::new(0),
                raced: AtomicU64::new(0),
                flooded: AtomicU64::new(0),
                forsaken: AtomicU64::new(0),
                reclaimed: AtomicU64::new(0),
            },
        })
    }

    /// Logs what the composed tables hold and have come to: the pool, the
    /// trees, the guest's pages watched for them and what watching has cost
    /// the guest's own tables, and what has happened since they were made.
    pub fn describe(&self, npt: &Npt, who: &str) {
        let (trees, held, flushed) = {
            let clock = self.roots.lock();
            self.roots.census(&clock)
        };
        let watched = self.tracker.lock().used();
        info!(
            "{who}: composed nested tables hold {} of {} pool frames, {} retired; {trees} trees, \\
             {held} held and {flushed} emptied at flush points",
            self.pool.count() - self.pool.free() - self.pool.retired(),
            self.pool.count(),
            self.pool.retired(),
        );
        info!(
            "{who}: {watched} of the guest's pages are watched for them, {} not yet everywhere, \\
             at {} frames of the guest's own tables",
            self.pending(),
            npt.tracking(),
        );
        let counts = &self.counts;
        info!(
            "{who}: {} leaves composed, {} descriptions overtaken, {} tables written too often to \\
             watch, {} pages given up on, {} reclaims",
            counts.placed.load(Ordering::Relaxed),
            counts.raced.load(Ordering::Relaxed),
            counts.flooded.load(Ordering::Relaxed),
            counts.forsaken.load(Ordering::Relaxed),
            counts.reclaimed.load(Ordering::Relaxed),
        );
    }"""),
("""        self.retire(npt);
        Ok(if placed? {
            Installed::Placed {
                settle: self.pending() > PENDING_LIMIT,
            }
        } else {
            Installed::Raced
        })""", """        self.retire(npt);
        Ok(if placed? {
            count(&self.counts.placed);
            Installed::Placed {
                settle: self.pending() > PENDING_LIMIT,
            }
        } else {
            count(&self.counts.raced);
            Installed::Raced
        })"""),
("""                if writes > FLOOD
                    && let Some(tree) = self.roots.get(RootRef(form.root))
                {
                    flooded = true;""", """                if writes > FLOOD
                    && let Some(tree) = self.roots.get(RootRef(form.root))
                {
                    count(&self.counts.flooded);
                    flooded = true;"""),
("""    pub fn forsake(&self, npt: &Npt, page: PhysAddr) {
        {""", """    pub fn forsake(&self, npt: &Npt, page: PhysAddr) {
        count(&self.counts.forsaken);
        {"""),
("""    pub fn reclaim(&self, npt: &Npt) -> Result<(), NptError> {
        let _one = self.reclaiming.lock();""", """    pub fn reclaim(&self, npt: &Npt) -> Result<(), NptError> {
        let _one = self.reclaiming.lock();
        count(&self.counts.reclaimed);"""),
])
print('ok')
