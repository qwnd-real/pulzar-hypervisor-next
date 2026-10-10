p = 'crates/npt/src/nested/tracker.rs'
s = open(p, encoding='utf-8').read()


def rep(old, new):
    global s
    assert s.count(old) == 1, (old[:200], s.count(old))
    s = s.replace(old, new)


rep("""//! Everything here is done under one lock, taken to build or retire a
//! composed table, to pass on a write the guest made to a watched page, and to
//! compare composed tables against the guest's — never to describe an address
//! under tables that already exist.
""", """//! The pages not yet watched everywhere are also noted, in the order they
//! entered the table, so that settling them costs what there is to settle
//! rather than a look at every slot — which settling, asked at every point the
//! guest flushes its guest's translations, would otherwise cost each time.
//! Where more enter between two settlings than the note has room for, the
//! next settling looks at every slot instead.
//!
//! Everything here is done under one lock, taken to build or retire a
//! composed table, to pass on a write the guest made to a watched page, and to
//! compare composed tables against the guest's — never to describe an address
//! under tables that already exist.
""")

rep("""    /// How many pages are not yet watched on every processor.
    pending: u32,
}
""", """    /// How many pages are not yet watched on every processor.
    pending: u32,
    /// The pages that entered the table not yet watched everywhere, in the
    /// order they did, as slots hold them; a page may be noted more than once,
    /// or after it has left.
    log: &'static mut [u64],
    /// How many of `log` are in use.
    logged: usize,
    /// Whether a page was not noted for want of room, so that the next
    /// settling looks at every slot.
    overflowed: bool,
    /// Which pages the barrier being passed is for.
    settling: Settling,
}

/// Which pages a barrier being passed is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Settling {
    /// None is being passed.
    Nothing,
    /// The pages the first this many entries of the log name.
    Noted(usize),
    /// Every page in the table that was not watched everywhere.
    Everything,
}
""")

rep("""    /// A table of `capacity` slots, carved out of `frames`, with no page in it.
    ///
    /// # Errors
    ///
    /// As [`carve`].
    pub(crate) fn create(
        frames: &mut Frames,
        window: DirectMap,
        capacity: usize,
    ) -> Result<Self, NptError> {""", """    /// A table of `capacity` slots, and a note of `noted` pages not yet
    /// watched everywhere, carved out of `frames`, with no page in either.
    ///
    /// # Errors
    ///
    /// As [`carve`].
    pub(crate) fn create(
        frames: &mut Frames,
        window: DirectMap,
        capacity: usize,
        noted: usize,
    ) -> Result<Self, NptError> {""")

rep("""        let slots = unsafe { core::slice::from_raw_parts_mut(slots.as_ptr(), capacity) };
        Ok(Self {
            slots,
            used: 0,
            pending: 0,
        })""", """        let slots = unsafe { core::slice::from_raw_parts_mut(slots.as_ptr(), capacity) };
        let log = carve::<u64>(frames, window, noted)?;
        // SAFETY: as for the slots: frames carved for the note alone, never
        // given back, aligned, and holding integers, for which the zeroes the
        // allocator wrote are as good as anything.
        let log = unsafe { core::slice::from_raw_parts_mut(log.as_ptr(), noted) };
        Ok(Self {
            slots,
            used: 0,
            pending: 0,
            log,
            logged: 0,
            overflowed: false,
            settling: Settling::Nothing,
        })""")

rep("""            self.used += 1;
            self.pending += 1;
            slot
        };""", """            self.used += 1;
            self.pending += 1;
            self.note(page);
            slot
        };""")

rep("""    /// Moves every page not yet watched everywhere to the tier a barrier is
    /// being passed for, and answers how many are in it — those a barrier
    /// that could not be finished left there among them.
    pub(crate) fn settle(&mut self) -> u32 {
        let mut settling = 0;
        for slot in self.slots.iter_mut() {
            if slot.key != 0 && slot.tier != Tier::Tracked as u32 {
                slot.tier = Tier::Settling as u32;
                settling += 1;
            }
        }
        settling
    }

    /// The pages a barrier has just been passed for.
    pub(crate) fn settling(&self) -> impl Iterator<Item = PhysAddr> + '_ {
        self.slots
            .iter()
            .filter(|slot| slot.key != 0 && slot.tier == Tier::Settling as u32)
            .map(|slot| page(slot.key))
    }

    /// Moves every page a barrier has been passed for to the tier in which
    /// every processor writing it faults.
    pub(crate) fn settled(&mut self) {
        for slot in self.slots.iter_mut() {
            if slot.key != 0 && slot.tier == Tier::Settling as u32 {
                slot.tier = Tier::Tracked as u32;
                self.pending -= 1;
            }
        }
    }
""", """    /// Moves every page not yet watched everywhere to the tier a barrier is
    /// being passed for, and answers how many are in it.
    ///
    /// The pages that come in while the barrier is being passed stay pending,
    /// for the next one: their writes were taken away after it began.
    pub(crate) fn settle(&mut self) -> u32 {
        self.settling = Settling::Nothing;
        if self.pending == 0 {
            return 0;
        }
        let mut settling = 0;
        if self.overflowed {
            for slot in self.slots.iter_mut() {
                if slot.key != 0 && slot.tier != Tier::Tracked as u32 {
                    slot.tier = Tier::Settling as u32;
                    settling += 1;
                }
            }
            // Every page the note held is among them, and the note starts
            // over for those that come in meanwhile.
            self.overflowed = false;
            self.logged = 0;
            self.settling = Settling::Everything;
            return settling;
        }
        // Each page once, and only while it is still pending: the note is
        // kept down to exactly the pages this barrier is for, in front of
        // whatever is noted while it is being passed.
        let mut kept = 0;
        for at in 0..self.logged {
            let key = self.log[at];
            if let Some(slot) = self.find(page(key))
                && self.slots[slot].tier == Tier::Pending as u32
            {
                self.slots[slot].tier = Tier::Settling as u32;
                self.log[kept] = key;
                kept += 1;
                settling += 1;
            }
        }
        self.logged = kept;
        self.settling = Settling::Noted(kept);
        settling
    }

    /// The pages a barrier has just been passed for.
    pub(crate) fn settling(&self) -> impl Iterator<Item = PhysAddr> + '_ {
        let (noted, everything) = match self.settling {
            Settling::Nothing => (0, 0),
            Settling::Noted(noted) => (noted, 0),
            Settling::Everything => (0, self.slots.len()),
        };
        let slots = self.slots[..everything]
            .iter()
            .filter(|slot| slot.key != 0 && slot.tier == Tier::Settling as u32)
            .map(|slot| page(slot.key));
        let log = self.log[..noted]
            .iter()
            .map(|&key| page(key))
            .filter(|&page| self.tier(page) == Some(Tier::Settling));
        slots.chain(log)
    }

    /// Moves every page a barrier has been passed for to the tier in which
    /// every processor writing it faults.
    pub(crate) fn settled(&mut self) {
        match self.settling {
            Settling::Nothing => {}
            Settling::Noted(noted) => {
                for at in 0..noted {
                    if let Some(slot) = self.find(page(self.log[at]))
                        && self.slots[slot].tier == Tier::Settling as u32
                    {
                        self.slots[slot].tier = Tier::Tracked as u32;
                        self.pending -= 1;
                    }
                }
                self.log.copy_within(noted..self.logged, 0);
                self.logged -= noted;
            }
            Settling::Everything => {
                for slot in self.slots.iter_mut() {
                    if slot.key != 0 && slot.tier == Tier::Settling as u32 {
                        slot.tier = Tier::Tracked as u32;
                        self.pending -= 1;
                    }
                }
            }
        }
        self.settling = Settling::Nothing;
    }

    /// Puts every page a barrier that could not be finished was for back
    /// among those pending, for the next one.
    pub(crate) fn unsettled(&mut self) {
        match self.settling {
            Settling::Nothing => {}
            // Still noted, in front of the note.
            Settling::Noted(noted) => {
                for at in 0..noted {
                    if let Some(slot) = self.find(page(self.log[at])) {
                        self.unsettle(slot);
                    }
                }
            }
            // The note was started over for this barrier, so the next one
            // looks at every slot again.
            Settling::Everything => {
                self.overflowed = true;
                for slot in 0..self.slots.len() {
                    self.unsettle(slot);
                }
            }
        }
        self.settling = Settling::Nothing;
    }

    /// Puts the page in `slot` back among those pending, if a barrier was
    /// being passed for it.
    fn unsettle(&mut self, slot: usize) {
        if self.slots[slot].key != 0 && self.slots[slot].tier == Tier::Settling as u32 {
            self.slots[slot].tier = Tier::Pending as u32;
        }
    }

    /// Which tier `page` is in, or `None` where it is not in the table.
    fn tier(&self, page: PhysAddr) -> Option<Tier> {
        let slot = self.find(page)?;
        Some(match self.slots[slot].tier {
            0 => Tier::Pending,
            1 => Tier::Settling,
            _ => Tier::Tracked,
        })
    }

    /// Notes `page` as not yet watched everywhere, or that one went unnoted.
    fn note(&mut self, page: PhysAddr) {
        match self.log.get_mut(self.logged) {
            Some(entry) => {
                *entry = key(page);
                self.logged += 1;
            }
            None => self.overflowed = true,
        }
    }
""")

open(p, 'w', encoding='utf-8', newline='').write(s)
print('tracker ok')

p = 'crates/npt/src/nested/mod.rs'
s = open(p, encoding='utf-8').read()
rep("""        let tracker = Tracker::create(frames, window, TRACKED)?;""",
    """        let tracker = Tracker::create(frames, window, TRACKED, NOTED)?;""")
rep("""        let _one = self.settling.lock();
        if self.tracker.lock().settle() == 0 {
            return Ok(());
        }
        npt.settle()?;""", """        let _one = self.settling.lock();
        if self.pending() == 0 || self.tracker.lock().settle() == 0 {
            return Ok(());
        }
        if let Err(cause) = npt.settle() {
            self.tracker.lock().unsettled();
            return Err(cause);
        }""")
rep("""/// How many of the guest's pages may be pending before the barrier for them
/// is passed without waiting for a flush point.""", """/// How many of the guest's pages not yet watched everywhere the tracker notes
/// between two barriers for them: one frame of notes, and many times the
/// pages that ask for a barrier without waiting for a flush point.
const NOTED: usize = 512;

/// How many of the guest's pages may be pending before the barrier for them
/// is passed without waiting for a flush point.""")
rep("""            super::Tracker::create(&mut frames, machine.window, 16).expect("a tracker");""",
    """            super::Tracker::create(&mut frames, machine.window, 16, 4).expect("a tracker");""")
open(p, 'w', encoding='utf-8', newline='').write(s)
print('mod ok')
