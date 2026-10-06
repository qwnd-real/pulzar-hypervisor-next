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
//! The pages not yet watched everywhere are also noted, in the order they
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
#[derive(Debug)]
#[repr(C)]
struct Slot {
    /// The page, or zero for a slot that holds none. Physical zero is never a
    /// page a composed table shadows: the guest's table there would be the
    /// one at its first frame, which a slot can hold as the frame plus one.
    key: u64,
    /// The first table on the page's list, as a [`Shadow`] number.
    head: u32,
    /// Which tier the page is in, as [`Tier`] numbers it.
    tier: u32,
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
    /// A table of `capacity` slots, and a note of `noted` pages not yet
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
        Ok(Self {
            slots,
            used: 0,
            pending: 0,
            log,
            logged: 0,
            overflowed: false,
            settling: Settling::Nothing,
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
    /// watching has left. Nothing is registered either way.
    pub(crate) fn register(
        &mut self,
        shadows: &Shadows,
        npt: &Npt,
        page: PhysAddr,
        shadow: Shadow,
        mapping: Mapping,
    ) -> Result<(), Refused> {
        let slot = if let Some(slot) = self.find(page) {
            if !npt.watching(page) {
                npt.track(page).map_err(Refused::Untracked)?;
                // Watched again from now, which no barrier already passed or
                // being passed is for.
                if self.slots[slot].tier == Tier::Tracked as u32 {
                    self.pending += 1;
                }
                self.slots[slot].tier = Tier::Pending as u32;
                self.note(page);
            }
            slot
        } else {
            let slot = self.vacancy(page).ok_or(Refused::Full)?;
            npt.track(page).map_err(Refused::Untracked)?;
            self.slots[slot] = Slot {
                key: key(page),
                head: END,
                tier: Tier::Pending as u32,
            };
            self.used += 1;
            self.pending += 1;
            self.note(page);
            slot
        };
        if let Some(record) = shadows.get(shadow.table) {
            record.links[shadow.which].store(self.slots[slot].head, Ordering::Relaxed);
            record.registered(shadow.which, page, mapping);
        }
        self.slots[slot].head = shadow.packed();
        Ok(())
    }

    /// Takes `shadow`'s registration for `page` away, and stops watching the
    /// page's writes where that was the last one.
    ///
    /// Giving the writes back grants permission, so it owes nothing; a failure
    /// to give them back leaves the page watched by nothing, whose writes fault
    /// and are let through by whoever answers them.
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
        if self.slots[slot].head != END {
            return;
        }
        if self.slots[slot].tier != Tier::Tracked as u32 {
            self.pending -= 1;
        }
        self.vacate(slot);
        match npt.untrack(page).and_then(|change| npt.barrier(change)) {
            Ok(()) => {}
            Err(cause) => error!(
                "npt: the writes of guest physical {page:#x} could not be given back once nothing \
                 shadowed it: {cause}"
            ),
        }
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
        };
        self.used -= 1;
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
