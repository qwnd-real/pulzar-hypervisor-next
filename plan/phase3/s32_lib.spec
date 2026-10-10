//! # Changing what an address means while a guest is running
@@@@
//! # Pages whose writes are watched
//!
//! [`Npt::track`] describes one page of the guest's own memory as itself but
//! for writes, which fault: a guest that runs guests of its own keeps their
//! nested page tables in its memory, and the tables composed from those have to
//! hear of every write the guest makes to them. A write to such a page is
//! reported as [`Outcome::Tracked`] for the caller to perform and pass on;
//! reads and fetches reach the memory without an exit, and nothing about what
//! the address means changes — it is the guest's memory, which the guest may
//! write, so [`Translation::writable`] says so.
//!
//! Watching a page takes write permission away from it, which is a tightening
//! a processor still holding the writable translation does not notice — but no
//! [`Change`] is answered, because what it owes is paid in batches by whatever
//! watches the page, which knows when it has to be relied on. Breaking up the
//! larger page around it costs tables, and the tables watching costs are
//! counted against [`TRACKING_BUDGET`] apart from everything else these tables
//! hold. [`Npt::untrack`] gives the writes back, which grants permission and
//! owes nothing.
//!
//! # Changing what an address means while a guest is running
@@@@
//! Two things a barrier does not do, because a caller has to reason about both.
//! It does not stop an access already in flight, so memory taken back may not
//! be repurposed until the barrier has returned. And it does not reach
//! backwards, so a trap just armed has a bounded tail of accesses that were not
//! trapped.
@@@@
//! Two things a barrier does not do, because a caller has to reason about both.
//! It does not stop an access already in flight, so memory taken back may not
//! be repurposed until the barrier has returned. And it does not reach
//! backwards, so a trap just armed has a bounded tail of accesses that were not
//! trapped.
//!
//! What a barrier does do besides is count itself in [`Npt::tightened`], before
//! it makes any processor leave the guest. Anything built out of what these
//! tables said — the tables composed for a guest's guest — is rebuilt whenever
//! that number has moved since it was built, and counting first is what makes
//! a processor entering after the barrier see that it has.
@@@@
use core::sync::atomic::{AtomicU64, Ordering};
@@@@
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
@@@@
    /// What a guest has been refused, which nothing else records.
    refusals: Refusals,
}
@@@@
    /// What a guest has been refused, which nothing else records.
    refusals: Refusals,
    /// How many of the tables describe what they do because a page's writes
    /// are watched.
    ///
    /// Changed only with the map held exclusively, so one watching cannot
    /// overtake another between its check against the budget and its count.
    tracking: AtomicUsize,
    /// How many barriers have been owed for something these tables stopped
    /// saying, [`Npt::tightened`].
    tightened: AtomicU64,
}
@@@@
            Outcome::Filled | Outcome::Interposed { .. } | Outcome::Unaddressable => return,
@@@@
            Outcome::Filled
            | Outcome::Tracked { .. }
            | Outcome::Interposed { .. }
            | Outcome::Unaddressable => return,
@@@@
pub const FRAME_BUDGET: usize = 256;
@@@@
pub const FRAME_BUDGET: usize = 256;

/// How many frames of the reserved chunk the tables may spend on describing
/// pages finely because their writes are watched.
///
/// A limit rather than a budget: watching one page breaks up the gigabyte and
/// the 2 MiB around it, so a guest whose watched pages are scattered across its
/// memory costs a table for every 2 MiB that holds one, and nothing else bounds
/// how many of those there are. A page the limit refuses is one whatever wanted
/// to watch it has to do without.
pub const TRACKING_BUDGET: usize = 2_048;
@@@@
            coherence: Coherence::new(roster.map_or(&[][..], |roster| roster.entries())),
            refusals: Refusals::new(),
        })
    }
@@@@
            coherence: Coherence::new(roster.map_or(&[][..], |roster| roster.entries())),
            refusals: Refusals::new(),
            tracking: AtomicUsize::new(0),
            tightened: AtomicU64::new(0),
        })
    }
@@@@
            Kind::Ram { .. } | Kind::Sink { .. } => {
                self.tree.fill(&self.frames, verdict, gpa)?;
                Ok(Outcome::Filled)
            }
@@@@
            // A page whose writes are watched is described already, and asked
            // about before anything is filled, because describing it as the
            // memory it is would let its writes through unseen. A read or a fetch
            // that faulted on one is a stale translation, retried.
            Kind::Ram { .. } if self.tree.tracked(gpa)? => Ok(if cause.write() {
                Outcome::Tracked {
                    page: gpa.align_down(chunk::FRAME_SIZE),
                }
            } else {
                Outcome::Filled
            }),
            Kind::Ram { .. } | Kind::Sink { .. } => {
                self.tree.fill(&self.frames, verdict, gpa)?;
                Ok(Outcome::Filled)
            }
@@@@
    pub fn barrier(&self, change: Change) -> Result<(), NptError> {
        let Change::Tightened { first, bytes } = change else {
            self.coherence.free();
            return Ok(());
        };
        self.coherence.barrier(first, bytes)?;
@@@@
    pub fn barrier(&self, change: Change) -> Result<(), NptError> {
        let Change::Tightened { first, bytes } = change else {
            self.coherence.free();
            return Ok(());
        };
        // Counted before any processor's word is read, and releasing, so that a
        // processor whose entry finds the coherence epoch advanced also finds
        // this advanced — the coherence epoch is advanced after it, inside the
        // barrier, with the same ordering.
        self.tightened.fetch_add(1, Ordering::Release);
        self.coherence.barrier(first, bytes)?;
@@@@
    /// How many times these tables have been made stricter.
    ///
    /// Every change that takes a translation away is followed by a barrier,
    /// and every barrier advances this — so something remembered about a
    /// translation, together with the value this had when it was looked up,
    /// is still true for as long as this has not moved.
    #[must_use]
    pub fn epoch(&self) -> u64 {
        self.coherence.epoch()
    }
@@@@
    /// How many times these tables have been made stricter.
    ///
    /// Every change that takes a translation away is followed by a barrier,
    /// and every barrier advances this — so something remembered about a
    /// translation, together with the value this had when it was looked up,
    /// is still true for as long as this has not moved.
    #[must_use]
    pub fn epoch(&self) -> u64 {
        self.coherence.epoch()
    }

    /// How many barriers have been owed for something these tables stopped
    /// saying.
    ///
    /// Advanced inside [`Npt::barrier`] before any processor is made to leave
    /// the guest, and acquiring here. Whatever was built out of what these
    /// tables said is to be rebuilt once this has moved past the value it was
    /// built at; read after a processor has published that it is entering the
    /// guest, it cannot miss a barrier that processor was not made to leave
    /// for.
    #[must_use]
    pub fn tightened(&self) -> u64 {
        self.tightened.load(Ordering::Acquire)
    }

    /// Watches the writes of one page of the guest's own memory: they fault and
    /// are reported as [`Outcome::Tracked`], while reads and fetches go on
    /// reaching the memory without an exit.
    ///
    /// A page already watched is left as it is. Any other is described a page
    /// at a time, breaking up whatever larger page covers it, and the tables
    /// that takes are counted against [`TRACKING_BUDGET`].
    ///
    /// No [`Change`] is answered, although write permission is taken away: a
    /// processor still holding the writable translation goes on writing the
    /// page without an exit until a barrier has passed, and the caller is the
    /// one that knows when that has to be paid for. Until then the page is
    /// watched only on the processors that have entered the guest since.
    ///
    /// # Errors
    ///
    /// [`NptError::Map`] if `page` is not a page boundary,
    /// [`NptError::Untrackable`] if it is not the guest's own memory,
    /// [`NptError::TrackingBudget`] if describing it finely would cost more
    /// tables than the budget has left, or [`NptError::OutOfFrames`],
    /// [`NptError::Unreachable`] or [`NptError::Coarser`] as [`Npt::fault`]
    /// for the tables it takes.
    pub fn track(&self, page: PhysAddr) -> Result<(), NptError> {
        let range = Range::new(page, chunk::FRAME_SIZE)?;
        // Before the map is taken, for the reason `fault` does it there: the
        // tables breaking the page out are this processor's.
        self.frames.replenish();
        // Exclusively, because a fault describing the page as the memory it is
        // between the two steps below would let its writes through unseen.
        let map = self.map.write();
        let verdict = map.resolve(range.base());
        if !matches!(verdict.kind, Kind::Ram { .. }) {
            return Err(NptError::Untrackable {
                gpa: page.as_u64(),
            });
        }
        if self.tree.tracked(page)? {
            return Ok(());
        }
        let tables = self.tree.narrowing(page)?;
        let spent = self.tracking.load(Ordering::Relaxed);
        if spent + tables > TRACKING_BUDGET {
            return Err(NptError::TrackingBudget {
                gpa: page.as_u64(),
                tables,
            });
        }
        self.tree.track(&self.frames, verdict, page)?;
        self.tracking.store(spent + tables, Ordering::Relaxed);
        Ok(())
    }

    /// Stops watching the writes of one page, describing it as the guest's
    /// memory again.
    ///
    /// Grants permission, so it owes nothing: [`Change::Loosened`] where the
    /// page was being watched and [`Change::None`] where it was not. The tables
    /// watching it took stay, describing the memory around it finely, and stay
    /// counted against [`TRACKING_BUDGET`]: they are what watching it cost, and
    /// watching another page of the same 2 MiB later costs nothing more.
    ///
    /// # Errors
    ///
    /// [`NptError::Map`] if `page` is not a page boundary, or
    /// [`NptError::Unreachable`] if the window does not reach one of these
    /// tables.
    pub fn untrack(&self, page: PhysAddr) -> Result<Change, NptError> {
        let range = Range::new(page, chunk::FRAME_SIZE)?;
        let map = self.map.write();
        let verdict = map.resolve(range.base());
        if !matches!(verdict.kind, Kind::Ram { .. }) {
            return Ok(Change::None);
        }
        Ok(if self.tree.untrack(verdict, page)? {
            Change::Loosened
        } else {
            Change::None
        })
    }

    /// How many frames of the reserved chunk describing watched pages has cost,
    /// out of [`TRACKING_BUDGET`].
    #[must_use]
    pub fn tracking(&self) -> usize {
        self.tracking.load(Ordering::Relaxed)
    }
@@@@
        info!(
            "{who}: npt has refused {} guest writes to the hypervisor's own memory and {} page \
             table walks that tried to make one",
            self.refusals.refused.load(Ordering::Relaxed),
            self.refusals.walks.load(Ordering::Relaxed),
        );
    }
@@@@
        info!(
            "{who}: npt has refused {} guest writes to the hypervisor's own memory and {} page \
             table walks that tried to make one",
            self.refusals.refused.load(Ordering::Relaxed),
            self.refusals.walks.load(Ordering::Relaxed),
        );
        info!(
            "{who}: npt has spent {} of {TRACKING_BUDGET} table frames describing pages whose \
             writes are watched",
            self.tracking(),
        );
    }
@@@@
    /// The guest tried to write memory the hypervisor owns. Reads there see
@@@@
    /// The guest wrote a page whose writes are watched. Nothing was written:
    /// the caller performs the write, tells whatever watches the page, and
    /// steps the guest past it — or stops watching the page, after which the
    /// guest's write goes through when it is retried.
    Tracked {
        /// The page written.
        page: PhysAddr,
    },
    /// The guest tried to write memory the hypervisor owns. Reads there see
@@@@
    /// Whether the guest may write there.
    ///
    /// Clear for every page of the hypervisor's own memory, which all
    /// translates to one shared page of zeroes — so anything writing on a
    /// guest's behalf has to consult this rather than assume, or that one page
    /// stops being zeroes for every address that shadows it at once.
    pub writable: bool,
@@@@
    /// Whether the guest may write there.
    ///
    /// Clear for every page of the hypervisor's own memory, which all
    /// translates to one shared page of zeroes — so anything writing on a
    /// guest's behalf has to consult this rather than assume, or that one page
    /// stops being zeroes for every address that shadows it at once.
    ///
    /// Set for a page whose writes are watched, which is the guest's to write:
    /// a write made on the guest's behalf reaches it without whatever watches
    /// the page hearing of it, which only the guest's own writes are
    /// reported for.
    pub writable: bool,
@@@@
    /// A guest-visible chunk mapping was requested outside the chunk.
@@@@
    /// A page asked to have its writes watched is not the guest's own memory.
    #[error("guest physical {gpa:#x} is not ordinary memory, so its writes cannot be watched")]
    Untrackable {
        /// The page in question.
        gpa: u64,
    },
    /// Watching a page's writes would cost more tables than are left for it.
    #[error(
        "watching the writes of guest physical {gpa:#x} would take {tables} more tables than \
         the {TRACKING_BUDGET} set aside for it allow"
    )]
    TrackingBudget {
        /// The page in question.
        gpa: u64,
        /// How many tables it would have taken.
        tables: usize,
    },
    /// A guest-visible chunk mapping was requested outside the chunk.
