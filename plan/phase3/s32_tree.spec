//! Nothing in this module takes an exclusive reference to anything, and what
//! keeps the operations that *narrow* the tree from racing a fill is the map's
//! lock, one layer up: a fill reads the map and a mutation writes it, so the
//! two cannot overlap.
@@@@
//! Nothing in this module takes an exclusive reference to anything, and what
//! keeps the operations that *narrow* the tree from racing a fill is the map's
//! lock, one layer up: a fill reads the map and a mutation writes it, so the
//! two cannot overlap.
//!
//! # A page whose writes are watched is recorded here and nowhere else
//!
//! Watching a page's writes is a property of the one entry describing it, so
//! that entry is the record of it: a page table's entry with a mark of its own
//! ([`Tree::track`]). Nothing in the map says so, because nothing about what
//! the address *means* has changed — it is the guest's memory, which the guest
//! may write — and the two things that must not lose the mark ask the entry.
//! A fill is not asked to describe a watched page at all, its fault being
//! answered from the mark first, and a compaction does not give back a table
//! that holds one.
@@@@
        Ok(Some(Translation {
            spa: entry::leaf_frame(at.value, at.level) + offset,
            writable: entry::writable(at.value),
            span: at.level.span() - offset,
        }))
    }
@@@@
        Ok(Some(Translation {
            spa: entry::leaf_frame(at.value, at.level) + offset,
            // A watched page is the guest's to write: its writes fault so that
            // they are seen, and are performed all the same.
            writable: entry::writable(at.value) || entry::tracked(at.value),
            span: at.level.span() - offset,
        }))
    }

    /// Describes the page at `gpa` as one whose writes are watched: the
    /// memory the verdict says is behind it, readable and executable, with
    /// writes faulting.
    ///
    /// Whatever larger page covers it is broken up first, and whatever table
    /// the path to it lacks is built, so the page has an entry of its own —
    /// [`Tree::narrowing`] says beforehand how many tables that takes.
    ///
    /// # Errors
    ///
    /// [`NptError::OutOfFrames`] if this processor has no frame left for a
    /// table, [`NptError::Unreachable`] if the window does not reach one, or
    /// [`NptError::Coarser`] if a leaf turns up at a level the architecture
    /// has no large page at.
    pub(crate) fn track(
        &self,
        frames: &FrameCache,
        verdict: Verdict,
        gpa: PhysAddr,
    ) -> Result<(), NptError> {
        self.split(frames, gpa)?;
        let at = self.descend(frames, gpa, Level::Page)?;
        let frame = self.behind(verdict, gpa.align_down(Level::Page.span()));
        self.install(at, encode(Entry::Tracked { frame }))?;
        Ok(())
    }

    /// Stops watching the writes of the page at `gpa`, describing it as the
    /// verdict says it is, and answers whether it was being watched at all.
    ///
    /// # Errors
    ///
    /// [`NptError::Unreachable`] if the window does not reach one of these
    /// tables.
    pub(crate) fn untrack(&self, verdict: Verdict, gpa: PhysAddr) -> Result<bool, NptError> {
        let at = self.find(gpa)?;
        if at.level != Level::Page || !entry::tracked(at.value) {
            return Ok(false);
        }
        walk::store(
            self.window,
            at.table,
            at.index,
            self.describes(verdict, Level::Page, gpa),
        )?;
        Ok(true)
    }

    /// Whether the page at `gpa` is one whose writes are watched.
    ///
    /// # Errors
    ///
    /// [`NptError::Unreachable`] if the window does not reach one of these
    /// tables.
    pub(crate) fn tracked(&self, gpa: PhysAddr) -> Result<bool, NptError> {
        let at = self.find(gpa)?;
        Ok(at.level == Level::Page && entry::tracked(at.value))
    }

    /// How many tables giving the page at `gpa` an entry of its own would add:
    /// one for every level between the deepest entry the tree holds for it and
    /// the page table.
    ///
    /// # Errors
    ///
    /// [`NptError::Unreachable`] if the window does not reach one of these
    /// tables.
    pub(crate) fn narrowing(&self, gpa: PhysAddr) -> Result<usize, NptError> {
        Ok(match self.find(gpa)?.level {
            Level::Page => 0,
            Level::Directory => 1,
            Level::Pointer => 2,
            Level::Root => 3,
        })
    }
@@@@
    /// Whether any entry of `table` names a table of its own rather than
    /// describing memory.
    ///
    /// What a compaction has to ask before it detaches a table: an entry naming
    /// another table below would be a whole subtree left behind, held by
    /// nothing and describing nothing. A page table can never contain one —
    /// every entry of one describes memory — so this only ever has anything
    /// to find one level up.
    fn branching(&self, table: PhysAddr, level: Level) -> Result<bool, NptError> {
@@@@
    /// Whether any entry of `table` names a table of its own rather than
    /// describing memory, or describes a page whose writes are watched.
    ///
    /// What a compaction has to ask before it detaches a table: an entry naming
    /// another table below would be a whole subtree left behind, held by
    /// nothing and describing nothing, and a watched page described by the one
    /// entry replacing the table would stop being watched without anything
    /// having asked for that. A page table can never contain the first kind —
    /// every entry of one describes memory — and only a page table holds the
    /// second.
    fn branching(&self, table: PhysAddr, level: Level) -> Result<bool, NptError> {
@@@@
        walk::any(self.window, table, |value| {
            entry::present(value) && !entry::leaf(value, below)
        })
@@@@
        walk::any(self.window, table, |value| {
            entry::present(value) && (!entry::leaf(value, below) || entry::tracked(value))
        })
