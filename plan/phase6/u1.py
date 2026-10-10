exec(open('.tmp/phase6/lib_edit.py').read())

T = 'crates/npt/src/nested/tracker.rs'
edit(T, [(
"""//! A page may also be held for its contents rather than for a table: by""",
"""//! A page whose writes cannot be watched, or are not worth it — watching it
//! would take more than the budget has left, or the guest writes it without
//! pause — is unsynced instead: its writes go unreported, it is noted on a
//! list of its own, and whoever keeps the composed tables compares what was
//! derived from it against what it says at every point the guest is entitled
//! to see its edits. A page found unchanged there is watched again.
//!
//! A page may also be held for its contents rather than for a table: by"""), (
"""    /// Which pages the barrier being passed is for.
    settling: Settling,
}""",
"""    /// Which pages the barrier being passed is for.
    settling: Settling,
    /// The pages unsynced, as slots hold them; a page may be listed after it
    /// has left the tier, or the table.
    unsynced: &'static mut [u64],
    /// How many of `unsynced` are in use.
    listed: usize,
}"""), (
"""    /// Its writes were given back while it is still held: nothing about it
    /// is reported.
    Unwatched = 3,
}""",
"""    /// Its writes were given back while it is still held: nothing about it
    /// is reported.
    Unwatched = 3,
    /// Its writes are not watched, and the composed entries derived from it
    /// are compared against it instead, wherever the guest flushes.
    Unsynced = 4,
}"""), (
"""    /// A table of `capacity` slots, and a note of `noted` pages not yet
    /// watched everywhere, carved out of `frames`, with no page in either.""",
"""    /// A table of `capacity` slots, a note of `noted` pages not yet watched
    /// everywhere and a list of `unsynced` pages unsynced, carved out of
    /// `frames`, with no page in any."""), (
"""        capacity: usize,
        noted: usize,
    ) -> Result<Self, NptError> {""",
"""        capacity: usize,
        noted: usize,
        unsynced: usize,
    ) -> Result<Self, NptError> {"""), (
"""        let log = unsafe { core::slice::from_raw_parts_mut(log.as_ptr(), noted) };
        Ok(Self {""",
"""        let log = unsafe { core::slice::from_raw_parts_mut(log.as_ptr(), noted) };
        let list = carve::<u64>(frames, window, unsynced)?;
        // SAFETY: as for the note.
        let list = unsafe { core::slice::from_raw_parts_mut(list.as_ptr(), unsynced) };
        Ok(Self {"""), (
"""            overflowed: false,
            settling: Settling::Nothing,
        })
    }""",
"""            overflowed: false,
            settling: Settling::Nothing,
            unsynced: list,
            listed: 0,
        })
    }"""), (
"""    /// [`Refused::Untracked`] if the page's writes could not be watched — a
    /// page that is not the guest's memory, or more tables than the budget for
    /// watching has left. Nothing is registered either way.""",
"""    /// [`Refused::Untracked`] if the page's writes could not be watched — a
    /// page that is not the guest's memory, or more tables than the budget for
    /// watching has left where there is no room to unsync the page instead.
    /// Nothing is registered either way."""), (
"""    ) -> Result<(), Refused> {
        let slot = self.enter(npt, page)?;
        if let Some(record) = shadows.get(shadow.table) {""",
"""    ) -> Result<(), Refused> {
        let slot = self.enter(npt, page, true)?;
        if let Some(record) = shadows.get(shadow.table) {"""), (
"""    pub(crate) fn hold(&mut self, npt: &Npt, page: PhysAddr) -> Result<bool, Refused> {
        let slot = self.enter(npt, page)?;""",
"""    pub(crate) fn hold(&mut self, npt: &Npt, page: PhysAddr) -> Result<bool, Refused> {
        let slot = self.enter(npt, page, false)?;"""), (
"""    /// The tables registered for `page`, in no particular order.""",
"""    /// Stops watching the writes of `page`, written too often to be worth it,
    /// and unsyncs it; answers whether it did — not for a page held for its
    /// contents, whose holders count on its writes being reported, nor where
    /// the list of unsynced pages is full.
    ///
    /// Giving the writes back grants permission, so it owes nothing.
    pub(crate) fn unsync(&mut self, npt: &Npt, page: PhysAddr) -> bool {
        let Some(slot) = self.find(page) else {
            return false;
        };
        let tier = self.slots[slot].tier;
        if tier == Tier::Unsynced as u16 {
            return true;
        }
        if self.slots[slot].holders != 0 || tier == Tier::Unwatched as u16 || !self.list(page) {
            return false;
        }
        if tier != Tier::Tracked as u16 {
            self.pending -= 1;
        }
        self.slots[slot].tier = Tier::Unsynced as u16;
        give_back(npt, page);
        true
    }

    /// How many pages the list of unsynced pages names, some of which may no
    /// longer be.
    pub(crate) const fn listed(&self) -> usize {
        self.listed
    }

    /// The page the list of unsynced pages names at `at`, if it is still
    /// unsynced.
    pub(crate) fn unsynced(&self, at: usize) -> Option<PhysAddr> {
        let page = page(*self.unsynced.get(at)?);
        (self.tier(page) == Some(Tier::Unsynced)).then_some(page)
    }

    /// Watches the writes of the unsynced page `page` again, from now;
    /// answers whether that could be done.
    pub(crate) fn rewatch(&mut self, npt: &Npt, page: PhysAddr) -> bool {
        let Some(slot) = self.find(page) else {
            return false;
        };
        if self.slots[slot].tier != Tier::Unsynced as u16 || npt.track(page).is_err() {
            return false;
        }
        self.slots[slot].tier = Tier::Pending as u16;
        self.pending += 1;
        self.note(page);
        true
    }

    /// Takes every page off the list of unsynced pages that is no longer
    /// unsynced.
    pub(crate) fn prune(&mut self) {
        let mut kept = 0;
        for at in 0..self.listed {
            if self.unsynced(at).is_some() {
                self.unsynced[kept] = self.unsynced[at];
                kept += 1;
            }
        }
        self.listed = kept;
    }

    /// The tables registered for `page`, in no particular order."""), (
"""            3 => Tier::Unwatched,
            _ => Tier::Tracked,
        })
    }""",
"""            3 => Tier::Unwatched,
            4 => Tier::Unsynced,
            _ => Tier::Tracked,
        })
    }"""), (
"""    /// The slot holding `page`, put in the table where it is not, with its
    /// writes watched — from now, where they were not.
    fn enter(&mut self, npt: &Npt, page: PhysAddr) -> Result<usize, Refused> {
        if let Some(slot) = self.find(page) {
            let tier = self.slots[slot].tier;
            if tier == Tier::Unwatched as u16 || !npt.watching(page) {
                npt.track(page).map_err(Refused::Untracked)?;
                // Watched again from now, which no barrier already passed or
                // being passed is for.
                if tier == Tier::Tracked as u16 || tier == Tier::Unwatched as u16 {
                    self.pending += 1;
                }
                self.slots[slot].tier = Tier::Pending as u16;
                self.note(page);
            }
            return Ok(slot);
        }
        let slot = self.vacancy(page).ok_or(Refused::Full)?;
        npt.track(page).map_err(Refused::Untracked)?;
        self.slots[slot] = Slot {
            key: key(page),
            head: END,
            tier: Tier::Pending as u16,
            holders: 0,
        };
        self.used += 1;
        self.pending += 1;
        self.note(page);
        Ok(slot)
    }""",
"""    /// The slot holding `page`, put in the table where it is not, with its
    /// writes watched — from now, where they were not.
    ///
    /// Where watching it would take more than the budget has left, a page
    /// nothing holds is unsynced instead if `unsyncable` says it may be and
    /// the list has room.
    fn enter(&mut self, npt: &Npt, page: PhysAddr, unsyncable: bool) -> Result<usize, Refused> {
        let (slot, was) = if let Some(slot) = self.find(page) {
            let tier = self.slots[slot].tier;
            let unwatched = tier == Tier::Unwatched as u16 || tier == Tier::Unsynced as u16;
            if !unwatched && npt.watching(page) {
                return Ok(slot);
            }
            (slot, Some(tier))
        } else {
            let slot = self.vacancy(page).ok_or(Refused::Full)?;
            (slot, None)
        };
        let tier = match npt.track(page) {
            Ok(()) => Tier::Pending,
            Err(cause @ NptError::TrackingBudget { .. }) => {
                let held = was.is_some() && self.slots[slot].holders != 0;
                if was == Some(Tier::Unsynced as u16) {
                    return Ok(slot);
                }
                if !unsyncable || held || !self.list(page) {
                    return Err(Refused::Untracked(cause));
                }
                Tier::Unsynced
            }
            Err(cause) => return Err(Refused::Untracked(cause)),
        };
        match was {
            Some(was) => {
                // Watched again from now, which no barrier already passed or
                // being passed is for — or unsynced, which none is for at all.
                let counted = was == Tier::Pending as u16 || was == Tier::Settling as u16;
                if tier == Tier::Pending && !counted {
                    self.pending += 1;
                } else if tier == Tier::Unsynced && counted {
                    self.pending -= 1;
                }
                self.slots[slot].tier = tier as u16;
            }
            None => {
                self.slots[slot] = Slot {
                    key: key(page),
                    head: END,
                    tier: tier as u16,
                    holders: 0,
                };
                self.used += 1;
                if tier == Tier::Pending {
                    self.pending += 1;
                }
            }
        }
        if tier == Tier::Pending {
            self.note(page);
        }
        Ok(slot)
    }

    /// Puts `page` on the list of unsynced pages; answers whether there was
    /// room.
    fn list(&mut self, page: PhysAddr) -> bool {
        let Some(entry) = self.unsynced.get_mut(self.listed) else {
            return false;
        };
        *entry = key(page);
        self.listed += 1;
        true
    }"""), (
"""        if left.tier != Tier::Unwatched as u16 {
            give_back(npt, page);
        }""",
"""        if left.tier != Tier::Unwatched as u16 && left.tier != Tier::Unsynced as u16 {
            give_back(npt, page);
        }""")])
