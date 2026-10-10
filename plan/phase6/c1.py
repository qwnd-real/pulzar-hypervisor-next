exec(open('.tmp/phase6/lib_edit.py').read())

C = 'crates/npt/src/coherence.rs'
s = open(C, encoding='utf-8').read()
# Tests first, mechanically.
head, tests = s.split("#[cfg(test)]\nmod tests {", 1)
tests = tests.replace("let (station, epoch) = quiet();", "let (station, epochs) = quiet();")
tests = tests.replace("station.entering(&epoch)", "station.entering(&epochs, Tables::Own)")
tests = tests.replace("epoch.fetch_add(1, Ordering::Release);", "epochs.all.fetch_add(1, Ordering::Release);")
s = head + "#[cfg(test)]\nmod tests {" + tests
open(C, 'w', encoding='utf-8', newline='').write(s)

edit(C, [(
"""//! # The kick takes no lock of any kind""",
"""//! # A barrier for the guest's own tables alone
//!
//! A guest running guests of its own has processors inside it on two kinds of
//! tables: these, which the guest itself runs on and so does a guest's guest
//! the guest translates for itself, and trees composed from these and the
//! guest's own tables for a guest's guest the guest gives nested paging. The
//! composed trees hold what these tables said when they were built, not what
//! they say now, so a processor running on one is not acting on any
//! translation of these tables at all. A change these tables owe a barrier
//! for that no composed tree is rebuilt for — write permission taken away to
//! watch a page, which a composed tree is not derived from the permission
//! of — needs only the processors on these tables to leave.
//!
//! So each processor publishes which tables it entered on, and a second epoch
//! counts those barriers alone. They make only the processors on these tables
//! leave, and an entry on these tables discards for either epoch while one on
//! a composed tree discards for the first alone — the second is still owed on
//! the processor's next entry on these tables, which the argument above
//! covers word for word with the second epoch in place of the first.
//!
//! # The kick takes no lock of any kind"""), (
"""use alloc::{boxed::Box, vec::Vec};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering, fence};""",
"""use alloc::{boxed::Box, vec::Vec};
use core::sync::atomic::{AtomicU8, AtomicU64, Ordering, fence};"""), (
"""/// Everything one set of tables needs to be changed while a guest runs on them.
#[derive(Debug)]
pub(crate) struct Coherence {
    /// Advanced by every barrier, and compared against by every entry.
    epoch: AtomicU64,""",
"""/// Which tables a processor inside the guest runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tables {
    /// These: the guest itself, or a guest's guest the guest translates for
    /// itself.
    Own,
    /// A tree composed from these and the guest's own tables, for a guest's
    /// guest the guest gives nested paging.
    Composed,
}

/// The two epochs a set of tables is changed by.
#[derive(Debug)]
struct Epochs {
    /// Advanced by every barrier every processor inside the guest owes, and
    /// compared against by every entry.
    all: AtomicU64,
    /// Advanced by every barrier only the processors on these tables owe, and
    /// compared against by every entry on them.
    own: AtomicU64,
}

/// Everything one set of tables needs to be changed while a guest runs on them.
#[derive(Debug)]
pub(crate) struct Coherence {
    /// Advanced by the barriers, and compared against by the entries.
    epochs: Epochs,"""), (
"""        Self {
            epoch: AtomicU64::new(0),
            posts: processors""",
"""        Self {
            epochs: Epochs {
                all: AtomicU64::new(0),
                own: AtomicU64::new(0),
            },
            posts: processors"""), (
"""    pub(crate) fn barrier(&self, first: PhysAddr, bytes: u64) -> Result<(), NptError> {
        // Advanced before any processor's word is read, and releasing so that one
        // which finds the new value also sees every entry the mutation wrote.
        self.epoch.fetch_add(1, Ordering::Release);
        // This side's store, then the fence, then the other side's words.
        fence(Ordering::SeqCst);
        let mut kicked = self.kicked.lock();
        kicked.clear();
        kicked.extend(
            self.posts
                .iter()
                .filter(|post| post.station.inside())
                .map(Post::who),
        );""",
"""    pub(crate) fn barrier(&self, first: PhysAddr, bytes: u64) -> Result<(), NptError> {
        self.make_leave(&self.epochs.all, Station::inside, first, bytes)
    }

    /// Makes every processor inside the guest on these tables leave it, so
    /// that none of them can begin an access with a translation older than
    /// the mutation asking for this: one no tree composed from these tables
    /// is rebuilt for, which a processor running on one is not acting on.
    ///
    /// # Errors
    ///
    /// As [`Coherence::barrier`].
    pub(crate) fn barrier_own(&self) -> Result<(), NptError> {
        self.make_leave(&self.epochs.own, Station::on_own, PhysAddr::zero(), 0)
    }

    /// Advances `epoch` and makes every processor whose station `inside`
    /// picks out leave the guest, as the two barriers do.
    fn make_leave(
        &self,
        epoch: &AtomicU64,
        inside: fn(&Station) -> bool,
        first: PhysAddr,
        bytes: u64,
    ) -> Result<(), NptError> {
        // Advanced before any processor's word is read, and releasing so that one
        // which finds the new value also sees every entry the mutation wrote.
        epoch.fetch_add(1, Ordering::Release);
        // This side's store, then the fence, then the other side's words.
        fence(Ordering::SeqCst);
        let mut kicked = self.kicked.lock();
        kicked.clear();
        kicked.extend(
            self.posts
                .iter()
                .filter(|post| inside(&post.station))
                .map(Post::who),
        );"""), (
"""    /// Publishes that a processor is entering the guest, and answers whether it
    /// has to discard what it cached of these tables first.
    pub(crate) fn entering(&self, who: CpuIndex) -> bool {
        match self.posts.get(who.get()) {
            Some(post) => post.station.entering(&self.epoch),""",
"""    /// Publishes that a processor is entering the guest on `tables`, and
    /// answers whether it has to discard what it cached of these tables first.
    pub(crate) fn entering(&self, who: CpuIndex, tables: Tables) -> bool {
        match self.posts.get(who.get()) {
            Some(post) => post.station.entering(&self.epochs, tables),"""), (
"""    /// How many times these tables have been made stricter.
    ///
    /// What every entry compares against, and the only thing here a mutation
    /// changes: one number for the whole guest rather than a range per
    /// processor, because a range is not something the hardware could be
    /// asked to act on.
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Relaxed)
    }""",
"""    /// How many barriers every processor inside the guest owed.
    ///
    /// What every entry compares against: one number for the whole guest rather
    /// than a range per processor, because a range is not something the
    /// hardware could be asked to act on.
    pub(crate) fn epoch(&self) -> u64 {
        self.epochs.all.load(Ordering::Relaxed)
    }"""), (
"""            "{who}: npt has been made stricter {} times, {} of {} processors inside the guest",
            self.epoch(),""",
"""            "{who}: npt has passed {} barriers for everyone and {} for its own tables alone, {} of \\
             {} processors inside the guest",
            self.epoch(),
            self.epochs.own.load(Ordering::Relaxed),"""), (
"""#[derive(Debug)]
struct Station {
    /// Whether this processor is inside the guest, as far as anything else can
    /// tell.
    inside: AtomicBool,
    /// The epoch this processor's last entry discarded the guest's translations
    /// for.
    ///
    /// Read and written by that processor alone, so it carries no ordering of
    /// its own.
    flushed: AtomicU64,
}""",
"""#[derive(Debug)]
struct Station {
    /// Whether this processor is inside the guest, as far as anything else can
    /// tell, and on which tables: [`OUTSIDE`], [`OWN`] or [`COMPOSED`].
    inside: AtomicU8,
    /// The epochs this processor's last entry discarded the guest's
    /// translations for: of every barrier, and of the barriers for these
    /// tables alone.
    ///
    /// Read and written by that processor alone, so they carry no ordering of
    /// their own.
    flushed: [AtomicU64; 2],
}

/// A station's word for a processor outside the guest.
const OUTSIDE: u8 = 0;

/// A station's word for a processor inside the guest on these tables.
const OWN: u8 = 1;

/// A station's word for a processor inside the guest on a composed tree.
const COMPOSED: u8 = 2;"""), (
"""    const fn new() -> Self {
        Self {
            inside: AtomicBool::new(false),
            flushed: AtomicU64::new(0),
        }
    }""",
"""    const fn new() -> Self {
        Self {
            inside: AtomicU8::new(OUTSIDE),
            flushed: [AtomicU64::new(0), AtomicU64::new(0)],
        }
    }"""), (
"""    fn entering(&self, epoch: &AtomicU64) -> bool {
        self.inside.store(true, Ordering::Relaxed);
        fence(Ordering::SeqCst);
        // Acquiring, and paired with the releasing advance a barrier makes, so
        // that a processor which finds the epoch moved also sees every entry the
        // mutation that moved it wrote.
        let seen = epoch.load(Ordering::Acquire);
        if self.flushed.load(Ordering::Relaxed) == seen {
            return false;
        }
        // Recorded before the discard it asks for has happened, which is safe in
        // the one direction that matters: a barrier advancing the epoch between
        // here and the entry finds this processor inside and makes it leave, so
        // the discard is arranged again rather than lost.
        self.flushed.store(seen, Ordering::Relaxed);
        true
    }

    /// Publishes that this processor has left the guest.
    ///
    /// Relaxed and unfenced, because being seen inside a moment after leaving
    /// costs one redundant discard and nothing else.
    fn left(&self) {
        self.inside.store(false, Ordering::Relaxed);
    }

    /// Whether a barrier has to make this processor leave the guest.
    fn inside(&self) -> bool {
        self.inside.load(Ordering::Relaxed)
    }""",
"""    ///
    /// An entry on a composed tree owes nothing for the barriers of these
    /// tables alone, which stay owed for the next entry on these tables. A
    /// discard is of everything, so whichever epoch asks for it, both are
    /// recorded as discarded for.
    fn entering(&self, epochs: &Epochs, tables: Tables) -> bool {
        let (word, own) = match tables {
            Tables::Own => (OWN, true),
            Tables::Composed => (COMPOSED, false),
        };
        self.inside.store(word, Ordering::Relaxed);
        fence(Ordering::SeqCst);
        // Acquiring, and paired with the releasing advance a barrier makes, so
        // that a processor which finds an epoch moved also sees every entry the
        // mutation that moved it wrote.
        let seen = [
            epochs.all.load(Ordering::Acquire),
            epochs.own.load(Ordering::Acquire),
        ];
        let [all, mine] = &self.flushed;
        if all.load(Ordering::Relaxed) == seen[0]
            && (!own || mine.load(Ordering::Relaxed) == seen[1])
        {
            return false;
        }
        // Recorded before the discard it asks for has happened, which is safe in
        // the one direction that matters: a barrier advancing an epoch between
        // here and the entry finds this processor inside and makes it leave, so
        // the discard is arranged again rather than lost.
        all.store(seen[0], Ordering::Relaxed);
        mine.store(seen[1], Ordering::Relaxed);
        true
    }

    /// Publishes that this processor has left the guest.
    ///
    /// Relaxed and unfenced, because being seen inside a moment after leaving
    /// costs one redundant discard and nothing else.
    fn left(&self) {
        self.inside.store(OUTSIDE, Ordering::Relaxed);
    }

    /// Whether a barrier every processor inside the guest owes has to make
    /// this processor leave it.
    fn inside(&self) -> bool {
        self.inside.load(Ordering::Relaxed) != OUTSIDE
    }

    /// Whether a barrier for these tables alone has to make this processor
    /// leave the guest.
    fn on_own(&self) -> bool {
        self.inside.load(Ordering::Relaxed) == OWN
    }"""), (
"""    use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    use super::{Station, alone, watch};""",
"""    use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    use super::{Epochs, Station, Tables, alone, watch};"""), (
"""    #[test]
    fn with_no_way_to_reach_the_others_a_barrier_answers_only_while_there_are_none() {""",
"""    #[test]
    fn a_barrier_for_these_tables_alone_passes_a_composed_tree_by() {
        let (station, epochs) = quiet();
        assert!(!station.entering(&epochs, Tables::Composed));
        assert!(station.inside() && !station.on_own());

        epochs.own.fetch_add(1, Ordering::Release);

        assert!(
            !station.entering(&epochs, Tables::Composed),
            "a processor on a composed tree owes it nothing"
        );
        station.left();
        assert!(
            station.entering(&epochs, Tables::Own),
            "until it enters on these tables"
        );
        assert!(station.on_own());
        station.left();
        assert!(!station.entering(&epochs, Tables::Own), "once");
    }

    #[test]
    fn a_discard_for_every_barrier_answers_for_these_tables_too() {
        let (station, epochs) = quiet();
        epochs.own.fetch_add(1, Ordering::Release);
        epochs.all.fetch_add(1, Ordering::Release);
        assert!(station.entering(&epochs, Tables::Composed));
        station.left();
        assert!(
            !station.entering(&epochs, Tables::Own),
            "a discard is of everything"
        );
    }

    #[test]
    fn with_no_way_to_reach_the_others_a_barrier_answers_only_while_there_are_none() {"""), (
"""    fn quiet() -> (Station, AtomicU64) {
        (Station::new(), AtomicU64::new(0))
    }""",
"""    fn quiet() -> (Station, Epochs) {
        (
            Station::new(),
            Epochs {
                all: AtomicU64::new(0),
                own: AtomicU64::new(0),
            },
        )
    }""")])
