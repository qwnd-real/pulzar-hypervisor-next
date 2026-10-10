<<<OLD
//! # Describing an address, against a guest writing its tables
===
//! # Pages held for what they say
//!
//! Something other than a tree may be built out of a page of the guest's — a
//! map of the guest's that the processor is to consult, combined with one of
//! this hypervisor's — and be worth keeping for as long as the page says the
//! same. Such a page is held ([`Composer::hold`]): its writes are watched and
//! reported as a shadowed page's are, and every write reported to it, and
//! watching it given up, moves one count ([`Composer::rewritten`]). What was
//! built out of the page while the count read some value is current for as
//! long as it still does — once watching the page is in force on every
//! processor, which it is not while it is pending.
//!
//! # Describing an address, against a guest writing its tables
>>>
<<<OLD
    /// How many of the guest's pages are pending, for a reader without the
    /// tracker's lock.
    pending: AtomicU32,
===
    /// How many of the guest's pages are pending, for a reader without the
    /// tracker's lock.
    pending: AtomicU32,
    /// How many writes have been reported to pages held for their contents,
    /// and how many times watching one was given up.
    rewritten: AtomicU64,
>>>
<<<OLD
/// What a write the guest made to one of its watched pages came to.
===
/// How far watching a page held for its contents has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    /// Every processor writing it faults.
    Everywhere,
    /// Only the processors that entered the guest since watching began:
    /// [`Composer::settle_pending`] is owed before its contents can be built
    /// on.
    Pending,
}

/// What a write the guest made to one of its watched pages came to.
>>>
<<<OLD
            pending: AtomicU32::new(0),
            counts: Counts {
===
            pending: AtomicU32::new(0),
            rewritten: AtomicU64::new(0),
            counts: Counts {
>>>
<<<OLD
                let writes = record.writes.fetch_add(1, Ordering::Relaxed) + 1;
                if writes > FLOOD
                    && let Some(tree) = self.roots.get(RootRef(form.root))
                {
                    count(&self.counts.flooded);
                    flooded = true;
                    tree.flush_on_flush(true);
                    self.empty(tree);
                }
            }
        }
===
                let writes = record.writes.fetch_add(1, Ordering::Relaxed) + 1;
                if writes > FLOOD
                    && let Some(tree) = self.roots.get(RootRef(form.root))
                {
                    count(&self.counts.flooded);
                    flooded = true;
                    tree.flush_on_flush(true);
                    self.empty(tree);
                }
            }
            // Releasing, after the write: a holder that finds the count moved
            // finds the write in the page.
            if tracker.held(page) {
                self.rewritten.fetch_add(1, Ordering::Release);
            }
        }
>>>
<<<OLD
    /// survives its next flush point. A tree's root shadowing the page, which
    /// emptying leaves where it is, lets go of the page now and is registered
    /// again at the flush point that clears the mode; every other table
    /// composed from it goes with the emptying.
    pub fn forsake(&self, npt: &Npt, page: PhysAddr) {
===
    /// survives its next flush point. A tree's root shadowing the page, which
    /// emptying leaves where it is, lets go of the page now and is registered
    /// again at the flush point that clears the mode; every other table
    /// composed from it goes with the emptying.
    ///
    /// A page held for its contents has its writes given back now, whatever
    /// still holds it, and its holders are told by [`Composer::rewritten`]:
    /// what they built on it is no longer kept current.
    pub fn forsake(&self, npt: &Npt, page: PhysAddr) {
>>>
<<<OLD
                tracker.unregister(&self.shadows, npt, page, root);
            }
            self.pending.store(tracker.pending(), Ordering::Relaxed);
        }
        self.retire(npt);
    }
===
                tracker.unregister(&self.shadows, npt, page, root);
            }
            if tracker.unwatch(npt, page) {
                self.rewritten.fetch_add(1, Ordering::Release);
            }
            self.pending.store(tracker.pending(), Ordering::Relaxed);
        }
        self.retire(npt);
    }

    /// Holds the guest's page `page` for its contents: its writes are watched,
    /// from now where they were not, until it is let go of with
    /// [`Composer::unhold`] — and answers how far watching it has come, or
    /// `None` where it cannot be watched at all: it is not the guest's memory,
    /// watching it would take more than the budget has left, or there is no
    /// room to note it. Nothing is held then.
    pub fn hold(&self, npt: &Npt, page: PhysAddr) -> Option<Held> {
        let mut tracker = self.tracker.lock();
        let held = tracker.hold(npt, page).ok();
        self.pending.store(tracker.pending(), Ordering::Relaxed);
        held.map(|everywhere| {
            if everywhere {
                Held::Everywhere
            } else {
                Held::Pending
            }
        })
    }

    /// Lets go of one hold of the guest's page `page`, and stops watching its
    /// writes where nothing else holds it and no composed table shadows it.
    pub fn unhold(&self, npt: &Npt, page: PhysAddr) {
        let mut tracker = self.tracker.lock();
        tracker.unhold(npt, page);
        self.pending.store(tracker.pending(), Ordering::Relaxed);
    }

    /// How many writes have been reported to pages held for their contents,
    /// and how many times watching one of them was given up.
    ///
    /// Acquiring, so that whoever reads the pages after finding this as it
    /// was finds every write it counted.
    #[must_use]
    pub fn rewritten(&self) -> u64 {
        self.rewritten.load(Ordering::Acquire)
    }
>>>
