//! Which of the guest's pages composed tables shadow, and which tables shadow
//! each.
//!
//! An open-addressed table keyed by the guest's page, in frames carved at
//! bring-up and never grown, with each page's tables threaded through their own
//! records rather than kept beside it — so a page any number of tables shadow
//! costs one slot, and registering one more costs a store.
//!
//! A page enters the table the first time a table is registered for it, which
//! is when its writes start being watched, and leaves it when the last one
//! goes, which is when they stop. Between the two it is in one of three tiers,
//! which say whether watching it is in force on every processor yet: watching
//! takes write permission away, which a processor still holding the writable
//! translation does not notice until a barrier has passed.
//!
//! A page whose writes cannot be watched, or are not worth it — watching it
//! would take more than the budget has left, or the guest writes it without
//! pause — is unsynced instead: its writes go unreported, it is noted on a
//! list of its own, and whoever keeps the composed tables compares what was
//! derived from it against what it says at every point the guest is entitled
//! to see its edits. A page found unchanged there is watched again.
//!
//! A page may also be held for its contents rather than for a table: by
//! something that keeps what it built out of the page for as long as no write
//! to it is reported. A held page stays in the table, watched, until the last
//! holder lets go of it as well — and where its writes have to be given back
//! while it is still held, it stays in a fourth tier, unwatched, so that
//! nothing takes its being in the table for its being watched.
//!
//! The pages not yet watched everywhere are also noted, in the order they
//! entered the table, so that settling them costs what there is to settle
//! rather than a look at every slot — which settling, asked at every point the
//! guest flushes its guest's translations, would otherwise cost each time.
//! Where more enter between two settlings than the note has room for, the
//! next settling looks at every slot instead.
//!
//! Everything here is done under one lock, taken to build or retire a
//! composed table, to hold a page or let it go, to pass on a write the guest
//! made to a watched page, and to compare composed tables against the guest's
//! — never to describe an address under tables that already exist.

use core::sync::atomic::Ordering;

use log::error;
use paging::{DirectMap, Frames};
use x86_64::PhysAddr;

use crate::{
    Npt, NptError,
    nested::{layout::Mapping, pool::carve, shadow::Shadows},
};

/// The pages composed tables shadow.
#[derive(Debug)]
pub(crate) struct Tracker {
    slots: &'static mut [Slot],
    /// How many slots hold a page.
    used: usize,
    /// How many pages are not yet watched on every processor.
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
    /// The pages unsynced, as slots hold them; a page may be listed after it
    /// has left the tier, or the table.
    unsynced: &'static mut [u64],
    /// How many of `unsynced` are in use.
    listed: usize,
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

/// One page, and the tables shadowing it.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
struct Slot {
    /// The page, or zero for a slot that holds none. Physical zero is never a
    /// page a composed table shadows: the guest's table there would be the
    /// one at its first frame, which a slot can hold as the frame plus one.
    key: u64,
    /// The first table on the page's list, as a [`Shadow`] number.
    head: u32,
    /// Which tier the page is in, as [`Tier`] numbers it.
    tier: u16,
    /// How many hold the page for its contents.
    holders: u16,
}

/// One registration of a composed table: which table, and which of its two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shadow {
    /// The table, as its frame's index in the pool.
    pub(crate) table: u32,
    /// Which of its registrations.
    pub(crate) which: usize,
}

impl Shadow {
    /// The number a list stores it as.
    const fn packed(self) -> u32 {
        // A table's index is below 2¹³ and `which` is one bit.
        #[expect(clippy::cast_possible_truncation, reason = "`which` is zero or one")]
        let which = self.which as u32;
        (self.table << 1) | which
    }

    /// What a list stores as `number`, or `None` for the end of the list.
    const fn unpacked(number: u32) -> Option<Self> {
        if number == END {
            return None;
        }
        Some(Self {
            table: number >> 1,
            which: (number & 1) as usize,
        })
    }
}

/// Whether watching a page is in force on every processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tier {
    /// Its write permission was taken away, and no barrier has passed since.
    Pending = 0,
    /// A barrier is being passed for it: a write it missed will be caught by
    /// comparing its tables against it afterwards.
    Settling = 1,
    /// Every processor writing it faults.
    Tracked = 2,
    /// Its writes were given back while it is still held: nothing about it
    /// is reported.
    Unwatched = 3,
    /// Its writes are not watched, and the composed entries derived from it
    /// are compared against it instead, wherever the guest flushes.
    Unsynced = 4,
}

/// Why a page could not be registered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// The table has no slot left.
    Full,
    /// The page's writes could not be watched.
    Untracked(NptError),
}

impl Tracker {
    /// A table of `capacity` slots, a note of `noted` pages not yet watched
    /// everywhere and a list of `unsynced` pages unsynced, carved out of
    /// `frames`, with no page in any.
    ///
    /// # Errors
    ///
    /// As [`carve`].
    pub(crate) fn create(
        frames: &mut Frames,
        window: DirectMap,
        capacity: usize,
        noted: usize,
        unsynced: usize,
    ) -> Result<Self, NptError> {
        let slots = carve::<Slot>(frames, window, capacity)?;
        // SAFETY: the frames were carved for this table alone and are never
        // given back, so this is the only reference to them there will ever
        // be; they are aligned to a frame, which is more than a slot needs, and
        // a slot is plain integers, valid as the zeroes the allocator wrote —
        // which is a slot holding no page.
        let slots = unsafe { core::slice::from_raw_parts_mut(slots.as_ptr(), capacity) };
        let log = carve::<u64>(frames, window, noted)?;
        // SAFETY: as for the slots: frames carved for the note alone, never
        // given back, aligned, and holding integers, for which the zeroes the
        // allocator wrote are as good as anything.
        let log = unsafe { core::slice::from_raw_parts_mut(log.as_ptr(), noted) };
        let list = carve::<u64>(frames, window, unsynced)?;
        // SAFETY: as for the note.
        let list = unsafe { core::slice::from_raw_parts_mut(list.as_ptr(), unsynced) };
        Ok(Self {
            slots,
            used: 0,
            pending: 0,
            log,
            logged: 0,
            overflowed: false,
            settling: Settling::Nothing,
            unsynced: list,
            listed: 0,
        })
    }

    /// How many pages are not yet watched on every processor.
    pub(crate) const fn pending(&self) -> u32 {
        self.pending
    }

    /// How many pages are in the table.
    pub(crate) const fn used(&self) -> usize {
        self.used
    }

    /// Registers `shadow` for `page`, which `shadows` keeps the list of, and
    /// starts watching the page's writes where nothing was watching them.
    ///
    /// A page already in the table is asked again whether its writes are
    /// watched, and is watched afresh where they are not: these tables
    /// describe a page some other way when it stops being the guest's memory
    /// for a while, and the tables shadowing it from before are emptied for
    /// that, but its slot may outlast them in a tree no processor has entered
    /// since.
    ///
    /// # Errors
    ///
    /// [`Refused::Full`] if the table has no slot left, or
    /// [`Refused::Untracked`] if the page's writes could not be watched — a
    /// page that is not the guest's memory, or more tables than the budget for
    /// watching has left where there is no room to unsync the page instead.
    /// Nothing is registered either way.
    pub(crate) fn register(
        &mut self,
        shadows: &Shadows,
        npt: &Npt,
        page: PhysAddr,
        shadow: Shadow,
        mapping: Mapping,
    ) -> Result<(), Refused> {
        let slot = self.enter(npt, page, true)?;
        if let Some(record) = shadows.get(shadow.table) {
            record.links[shadow.which].store(self.slots[slot].head, Ordering::Relaxed);
            record.registered(shadow.which, page, mapping);
        }
        self.slots[slot].head = shadow.packed();
        Ok(())
    }

    /// Takes `shadow`'s registration for `page` away, and stops watching the
    /// page's writes where that was the last one and nothing holds the page.
    pub(crate) fn unregister(
        &mut self,
        shadows: &Shadows,
        npt: &Npt,
        page: PhysAddr,
        shadow: Shadow,
    ) {
        let Some(slot) = self.find(page) else {
            return;
        };
        let packed = shadow.packed();
        let link = |table: Shadow| {
            shadows
                .get(table.table)
                .map(|record| &record.links[table.which])
        };
        let mut previous: Option<Shadow> = None;
        let mut at = Shadow::unpacked(self.slots[slot].head);
        while let Some(current) = at {
            let Some(next) = link(current) else {
                break;
            };
            let after = next.load(Ordering::Relaxed);
            if current.packed() == packed {
                match previous.and_then(link) {
                    Some(before) => before.store(after, Ordering::Relaxed),
                    None => self.slots[slot].head = after,
                }
                break;
            }
            previous = Some(current);
            at = Shadow::unpacked(after);
        }
        if let Some(record) = shadows.get(shadow.table) {
            record.unregistered(shadow.which);
        }
        self.leave(npt, slot, page);
    }

    /// Holds `page` for its contents, and starts watching its writes where
    /// nothing was watching them; answers whether watching it is in force on
    /// every processor already.
    ///
    /// # Errors
    ///
    /// As [`Tracker::register`], and [`Refused::Full`] for a page held as
    /// often as a count of holders can say. Nothing is held either way.
    pub(crate) fn hold(&mut self, npt: &Npt, page: PhysAddr) -> Result<bool, Refused> {
        let slot = self.enter(npt, page, false)?;
        let held = &mut self.slots[slot];
        held.holders = held.holders.checked_add(1).ok_or(Refused::Full)?;
        Ok(held.tier == Tier::Tracked as u16)
    }

    /// Lets go of one hold of `page`, and stops watching its writes where
    /// nothing else held or shadowed it.
    pub(crate) fn unhold(&mut self, npt: &Npt, page: PhysAddr) {
        let Some(slot) = self.find(page) else {
            return;
        };
        let held = &mut self.slots[slot];
        held.holders = held.holders.saturating_sub(1);
        self.leave(npt, slot, page);
    }

    /// Whether anything holds `page` for its contents.
    pub(crate) fn held(&self, page: PhysAddr) -> bool {
        self.find(page)
            .is_some_and(|slot| self.slots[slot].holders != 0)
    }

    /// Gives the writes of `page` back now, where something holds it for its
    /// contents, which leaves it unwatched until something watches it again;
    /// answers whether anything held it.
    ///
    /// Giving them back grants permission, so it owes nothing.
    pub(crate) fn unwatch(&mut self, npt: &Npt, page: PhysAddr) -> bool {
        let Some(slot) = self.find(page) else {
            return false;
        };
        if self.slots[slot].holders == 0 {
            return false;
        }
        if self.slots[slot].tier != Tier::Unwatched as u16 {
            if self.slots[slot].tier != Tier::Tracked as u16 {
                self.pending -= 1;
            }
            self.slots[slot].tier = Tier::Unwatched as u16;
            give_back(npt, page);
        }
        true
    }

    /// Stops watching the writes of `page`, written too often to be worth it,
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

    /// The tables registered for `page`, in no particular order.
    pub(crate) fn shadows<'a>(
        &self,
        shadows: &'a Shadows,
        page: PhysAddr,
    ) -> impl Iterator<Item = Shadow> + 'a {
        let mut at = self
            .find(page)
            .and_then(|slot| Shadow::unpacked(self.slots[slot].head));
        core::iter::from_fn(move || {
            let current = at?;
            at = shadows.get(current.table).and_then(|record| {
                Shadow::unpacked(record.links[current.which].load(Ordering::Relaxed))
            });
            Some(current)
        })
    }

    /// Moves every page not yet watched everywhere to the tier a barrier is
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
                if slot.key != 0
                    && (slot.tier == Tier::Pending as u16 || slot.tier == Tier::Settling as u16)
                {
                    slot.tier = Tier::Settling as u16;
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
                && self.slots[slot].tier == Tier::Pending as u16
            {
                self.slots[slot].tier = Tier::Settling as u16;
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
            .filter(|slot| slot.key != 0 && slot.tier == Tier::Settling as u16)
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
                        && self.slots[slot].tier == Tier::Settling as u16
                    {
                        self.slots[slot].tier = Tier::Tracked as u16;
                        self.pending -= 1;
                    }
                }
                self.log.copy_within(noted..self.logged, 0);
                self.logged -= noted;
            }
            Settling::Everything => {
                for slot in self.slots.iter_mut() {
                    if slot.key != 0 && slot.tier == Tier::Settling as u16 {
                        slot.tier = Tier::Tracked as u16;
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
        if self.slots[slot].key != 0 && self.slots[slot].tier == Tier::Settling as u16 {
            self.slots[slot].tier = Tier::Pending as u16;
        }
    }

    /// Which tier `page` is in, or `None` where it is not in the table.
    fn tier(&self, page: PhysAddr) -> Option<Tier> {
        let slot = self.find(page)?;
        Some(match self.slots[slot].tier {
            0 => Tier::Pending,
            1 => Tier::Settling,
            3 => Tier::Unwatched,
            4 => Tier::Unsynced,
            _ => Tier::Tracked,
        })
    }

    /// The slot holding `page`, put in the table where it is not, with its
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
                if !unsyncable || held {
                    return Err(Refused::Untracked(cause));
                }
                if was == Some(Tier::Unsynced as u16) {
                    return Ok(slot);
                }
                if !self.list(page) {
                    return Err(Refused::Untracked(cause));
                }
                Tier::Unsynced
            }
            Err(cause) => return Err(Refused::Untracked(cause)),
        };
        if let Some(was) = was {
            // Watched again from now, which no barrier already passed or being
            // passed is for — or unsynced, which none is for at all.
            let counted = was == Tier::Pending as u16 || was == Tier::Settling as u16;
            if tier == Tier::Pending && !counted {
                self.pending += 1;
            } else if tier == Tier::Unsynced && counted {
                self.pending -= 1;
            }
            self.slots[slot].tier = tier as u16;
        } else {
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
    }

    /// Takes the page in `slot`, which is `page`, out of the table where no
    /// table shadows it and nothing holds it any more, and stops watching its
    /// writes.
    fn leave(&mut self, npt: &Npt, slot: usize, page: PhysAddr) {
        let left = self.slots[slot];
        if left.head != END || left.holders != 0 {
            return;
        }
        if left.tier == Tier::Pending as u16 || left.tier == Tier::Settling as u16 {
            self.pending -= 1;
        }
        self.vacate(slot);
        if left.tier != Tier::Unwatched as u16 && left.tier != Tier::Unsynced as u16 {
            give_back(npt, page);
        }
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

    /// The slot holding `page`, or `None`.
    fn find(&self, page: PhysAddr) -> Option<usize> {
        let key = key(page);
        let mask = self.slots.len() - 1;
        let mut at = home(key, mask);
        for _ in 0..self.slots.len() {
            match self.slots[at].key {
                0 => return None,
                held if held == key => return Some(at),
                _ => at = (at + 1) & mask,
            }
        }
        None
    }

    /// An empty slot `page` would be found at, or `None` where the table is
    /// as full as it is allowed to get.
    fn vacancy(&self, page: PhysAddr) -> Option<usize> {
        // Never more than half full, so that a search ends at an empty slot
        // within a few steps.
        if self.used * 2 >= self.slots.len() {
            return None;
        }
        let mask = self.slots.len() - 1;
        let mut at = home(key(page), mask);
        while self.slots[at].key != 0 {
            at = (at + 1) & mask;
        }
        Some(at)
    }

    /// Empties a slot, moving back every page after it that would otherwise
    /// no longer be found past the gap.
    fn vacate(&mut self, mut gap: usize) {
        let mask = self.slots.len() - 1;
        let mut at = (gap + 1) & mask;
        while self.slots[at].key != 0 {
            let wanted = home(self.slots[at].key, mask);
            // Whether `wanted` lies cyclically outside (gap, at]: a page whose
            // own slot is at or before the gap may move into it.
            let outside = if gap <= at {
                wanted <= gap || wanted > at
            } else {
                wanted <= gap && wanted > at
            };
            if outside {
                self.slots.swap(gap, at);
                gap = at;
            }
            at = (at + 1) & mask;
        }
        self.slots[gap] = Slot {
            key: 0,
            head: END,
            tier: 0,
            holders: 0,
        };
        self.used -= 1;
    }
}

/// Gives the writes of `page` back, which grants permission and so owes
/// nothing.
///
/// A failure leaves the page watched by nothing, whose writes fault and are
/// let through by whoever answers them.
fn give_back(npt: &Npt, page: PhysAddr) {
    if let Err(cause) = npt.untrack(page).and_then(|change| npt.barrier(change)) {
        error!("npt: the writes of guest physical {page:#x} could not be given back: {cause}");
    }
}

/// The value a slot holds `page` as: the frame plus one, so that no page is
/// held as the zero an empty slot holds.
const fn key(page: PhysAddr) -> u64 {
    (page.as_u64() >> PAGE_SHIFT) + 1
}

/// The page a slot holding `key` is for.
const fn page(key: u64) -> PhysAddr {
    PhysAddr::new_truncate((key - 1) << PAGE_SHIFT)
}

/// The slot a search for `key` starts at, out of a table of `mask + 1` slots.
fn home(key: u64, mask: usize) -> usize {
    /// Knuth's multiplicative constant, which spreads consecutive frames.
    const SPREAD: u64 = 0x9E37_79B9_7F4A_7C15;
    paging::as_usize(key.wrapping_mul(SPREAD) >> 32) & mask
}

/// Bits of an address below its frame.
const PAGE_SHIFT: u32 = 12;

/// The end of a list of tables.
const END: u32 = u32::MAX;
