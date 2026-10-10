exec(open('.tmp/phase6/lib_edit.py').read())

M = 'crates/npt/src/nested/mod.rs'
s = open(M, encoding='utf-8').read()
s = s.replace("            self.pending.store(tracker.pending(), Ordering::Relaxed);\n",
              "            self.publish(&tracker);\n")
s = s.replace("        self.pending.store(tracker.pending(), Ordering::Relaxed);\n",
              "        self.publish(&tracker);\n")
open(M, 'w', encoding='utf-8', newline='').write(s)

edit(M, [(
"""//! A page that cannot be watched — the budget for watching is spent, or the
//! guest writes it without pause — puts its tree's root into a mode in which
//! the whole tree is emptied at every point the guest flushes its guest's
//! translations instead ([`Composer::flush`]): exactly what the guest is owed
//! of a translation buffer, at the price of describing everything again.""",
"""//! A page that cannot be watched — the budget for watching is spent, or the
//! guest writes it without pause — is unsynced instead: its writes go
//! unreported, and at every point the guest flushes its guest's translations
//! every composed entry derived from it is compared against what it says then
//! and taken away where it no longer follows ([`Composer::sync`]) — exactly
//! what the guest is owed of a translation buffer. A page that comes through
//! such a point unchanged is watched again. Only where no more pages can be
//! unsynced does its tree's root go into a mode in which the whole tree is
//! emptied at every such point instead ([`Composer::flush`]), at the price of
//! describing everything again."""), (
"""    /// How many of the guest's pages are pending, for a reader without the
    /// tracker's lock.
    pending: AtomicU32,""",
"""    /// How many of the guest's pages are pending, for a reader without the
    /// tracker's lock.
    pending: AtomicU32,
    /// How many of the guest's pages the list of unsynced pages names, for a
    /// reader without the tracker's lock.
    unsynced: AtomicU32,"""), (
"""        let tracker = Tracker::create(frames, window, TRACKED, NOTED)?;""",
"""        let tracker = Tracker::create(frames, window, TRACKED, NOTED, UNSYNCED)?;"""), (
"""            pending: AtomicU32::new(0),
            rewritten: AtomicU64::new(0),""",
"""            pending: AtomicU32::new(0),
            unsynced: AtomicU32::new(0),
            rewritten: AtomicU64::new(0),"""), (
"""            "{who}: {watched} of the guest's pages are watched for them, {} not yet everywhere, \\
             at {} frames of the guest's own tables",
            self.pending(),
            npt.tracking(),
        );""",
"""            "{who}: {watched} of the guest's pages are watched for them, {} not yet everywhere, \\
             {} unsynced, at {} frames of the guest's own tables",
            self.pending(),
            self.unsynced.load(Ordering::Relaxed),
            npt.tracking(),
        );"""), (
"""        let mut flooded = false;
        {
            let tracker = self.tracker.lock();
            for shadow in tracker.shadows(&self.shadows, page) {""",
"""        let mut flooded = false;
        {
            let mut tracker = self.tracker.lock();
            for shadow in tracker.shadows(&self.shadows, page) {"""), (
"""                let writes = record.writes.fetch_add(1, Ordering::Relaxed) + 1;
                if writes > FLOOD
                    && let Some(tree) = self.roots.get(RootRef(form.root))
                {
                    count(&self.counts.flooded);
                    flooded = true;
                    tree.flush_on_flush(true);
                    self.empty(tree);
                }
            }""",
"""                flooded |= record.writes.fetch_add(1, Ordering::Relaxed) >= FLOOD;
            }
            // Not worth watching: unsynced, and where it cannot be, every
            // tree composed from it that was written too often gives up
            // watching anything.
            if flooded {
                count(&self.counts.flooded);
                if !tracker.unsync(npt, page) {
                    self.give_up(&tracker, page);
                }
                self.publish(&tracker);
            }"""), (
"""    /// How many of the guest's pages are pending: watched only on the
    /// processors that entered the guest since watching began.""",
"""    /// Answers a point at which the guest is entitled to see its edits to its
    /// tables, for the pages unsynced: every composed entry derived from each
    /// is compared against what the page says now, and taken away where
    /// `judge` does not keep it — and a page whose entries were all kept is
    /// watched again, from now.
    ///
    /// Every unsynced page is compared, not only those of the tree the point
    /// is for: a page watched again stops being compared at the points of
    /// every tree composed from it, so each has to have been brought up to
    /// date first. Watching it again takes effect everywhere at the barrier
    /// [`Composer::settle_pending`] passes, which is asked next at the same
    /// point and compares the page once more, against a write that slipped in
    /// between.
    ///
    /// One load where nothing is unsynced. `judge` is asked with the
    /// composer's locks held, and so must ask nothing of the composer itself.
    pub fn sync(&self, npt: &Npt, mut judge: impl FnMut(Shadowed) -> bool) {
        if self.unsynced.load(Ordering::Relaxed) == 0 {
            return;
        }
        {
            let mut tracker = self.tracker.lock();
            for at in 0..tracker.listed() {
                let Some(page) = tracker.unsynced(at) else {
                    continue;
                };
                let mut kept = true;
                for shadow in tracker.shadows(&self.shadows, page) {
                    kept &= self.resync(page, shadow, &mut judge);
                }
                if kept && tracker.rewatch(npt, page) {
                    // Counted afresh, now that its writes are reported again.
                    for shadow in tracker.shadows(&self.shadows, page) {
                        if let Some(record) = self.shadows.get(shadow.table) {
                            record.writes.store(0, Ordering::Relaxed);
                        }
                    }
                }
            }
            tracker.prune();
            self.publish(&tracker);
        }
        self.retire(npt);
    }

    /// How many of the guest's pages are pending: watched only on the
    /// processors that entered the guest since watching began."""), (
"""    /// Compares every composed entry registration `shadow` derives from the
    /// guest's page `page` against what the page says now, taking away those
    /// that no longer follow from it.
    ///
    /// Called with the tracker's lock held, which keeps every table it reaches
    /// from being retired meanwhile.
    fn resync(&self, page: PhysAddr, shadow: Shadow, judge: &mut impl FnMut(Shadowed) -> bool) {
        let Some(record) = self.shadows.get(shadow.table) else {
            return;
        };
        let (Some((_, mapping)), Some(form)) = (record.registration(shadow.which), record.form())
        else {
            return;
        };
        let Some(tree) = self.roots.get(RootRef(form.root)) else {
            return;
        };""",
"""    /// Compares every composed entry registration `shadow` derives from the
    /// guest's page `page` against what the page says now, taking away those
    /// that no longer follow from it; answers whether none was taken away.
    ///
    /// Called with the tracker's lock held, which keeps every table it reaches
    /// from being retired meanwhile.
    fn resync(
        &self,
        page: PhysAddr,
        shadow: Shadow,
        judge: &mut impl FnMut(Shadowed) -> bool,
    ) -> bool {
        let Some(record) = self.shadows.get(shadow.table) else {
            return true;
        };
        let (Some((_, mapping)), Some(form)) = (record.registration(shadow.which), record.form())
        else {
            return true;
        };
        let Some(tree) = self.roots.get(RootRef(form.root)) else {
            return true;
        };"""), (
"""                .is_some_and(|entry| record.parent() != masked(entry))
            {
                self.empty(tree);
            }
            return;
        }
        let end = mapping.base + mapping.width * mapping.count;
        let Some(indices) = mapping.derived(mapping.base, end) else {
            return;
        };""",
"""                .is_some_and(|entry| record.parent() != masked(entry))
            {
                self.empty(tree);
                return false;
            }
            return true;
        }
        let end = mapping.base + mapping.width * mapping.count;
        let Some(indices) = mapping.derived(mapping.base, end) else {
            return true;
        };
        let mut kept = true;"""), (
"""            if !keep {
                self.zap(shadow.table, index, form.level);
            }
        }
    }""",
"""            if !keep {
                self.zap(shadow.table, index, form.level);
                kept = false;
            }
        }
        kept
    }

    /// Makes every tree a table composed from the guest's page `page` that was
    /// written too often is under give up watching anything: emptied now, and
    /// at every flush point from here on.
    fn give_up(&self, tracker: &Tracker, page: PhysAddr) {
        for shadow in tracker.shadows(&self.shadows, page) {
            if let Some(tree) = self
                .shadows
                .get(shadow.table)
                .filter(|record| record.writes.load(Ordering::Relaxed) > FLOOD)
                .and_then(shadow::Record::form)
                .and_then(|form| self.roots.get(RootRef(form.root)))
            {
                tree.flush_on_flush(true);
                self.empty(tree);
            }
        }
    }

    /// Publishes what the tracker counts for readers without its lock.
    fn publish(&self, tracker: &Tracker) {
        self.pending.store(tracker.pending(), Ordering::Relaxed);
        let listed = u32::try_from(tracker.listed()).unwrap_or(u32::MAX);
        self.unsynced.store(listed, Ordering::Relaxed);
    }"""), (
"""const NOTED: usize = 512;
""",
"""const NOTED: usize = 512;

/// How many of the guest's pages may be unsynced at once: each costs a
/// comparison of every entry derived from it at every flush point, so the
/// pages past this many give their trees up to being emptied there instead.
const UNSYNCED: usize = 128;
""")])
