//! The last things that happened to a controller, in order: what the guest
//! wrote to it, the commands and events that passed, the interrupts that
//! arrived, and where the layer stopped it.
//!
//! For finding out what a controller was doing when something went wrong,
//! which its counters cannot say. A note costs a handful of relaxed stores and
//! is made from any context, an interrupt handler included.
//!
//! # Not exact
//!
//! Notes made at the same moment on two processors may be read torn: the
//! journal is read for a person to look at, never to decide anything by.

use core::sync::atomic::{AtomicU64, Ordering};

use super::Nanos;

/// Notes a journal keeps.
pub const JOURNAL: usize = 48;

/// What a note says happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Kind {
    /// The guest wrote a register: `a` names it, the value is what it wrote.
    Write = 1,
    /// A guest command was copied to the controller's ring: `a` is its TRB
    /// type, the value its parameter.
    Command = 2,
    /// An event reached a guest's Event Ring: `a` is its TRB type times 256
    /// plus its completion code, the value its parameter.
    Event = 3,
    /// An interrupt of interrupter `a` arrived: bit 0 of the value says the
    /// guest is owed it, bit 1 that the controller was busy, bit 2 that the
    /// events are shadowed.
    Arrival = 4,
    /// The layer made interrupter `a`'s interrupt: the value is 1 if it
    /// wrote the message, 2 if a mask held it back, 3 if the function does
    /// not signal by MSI-X.
    Message = 5,
    /// The function's configuration space changed: `a` is the change.
    Config = 6,
    /// The layer stopped the controller: `a` is the line that did.
    FailStop = 7,
    /// The guest reset the controller.
    Reset = 8,
}

/// One note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// When, on the layer's clock.
    pub at: Nanos,
    /// What, as [`Kind`] numbers it.
    pub kind: u32,
    /// Which, as the kind says.
    pub a: u32,
    /// The value, as the kind says.
    pub value: u64,
}

/// A note as it is kept.
#[derive(Debug)]
struct Slot {
    /// When.
    at: AtomicU64,
    /// The kind in the high half and `a` in the low half; zero for a slot
    /// never written.
    head: AtomicU64,
    /// The value.
    value: AtomicU64,
}

/// The last [`JOURNAL`] notes of one controller.
#[derive(Debug)]
pub(crate) struct Journal {
    /// How many notes were made.
    next: AtomicU64,
    /// The notes, the latest over the oldest.
    slots: [Slot; JOURNAL],
}

/// The factor that puts a kind above `a` in a note's head.
const KIND: u64 = 0x1_0000_0000;

impl Journal {
    /// A journal with nothing in it.
    pub(crate) const fn new() -> Self {
        Self {
            next: AtomicU64::new(0),
            slots: [const {
                Slot {
                    at: AtomicU64::new(0),
                    head: AtomicU64::new(0),
                    value: AtomicU64::new(0),
                }
            }; JOURNAL],
        }
    }

    /// Notes that, at `at`, `kind` happened to `a`, with `value`.
    pub(crate) fn note(&self, at: Nanos, kind: Kind, a: u32, value: u64) {
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        let index = usize::try_from(number % JOURNAL as u64).unwrap_or_default();
        if let Some(slot) = self.slots.get(index) {
            slot.at.store(at, Ordering::Relaxed);
            slot.value.store(value, Ordering::Relaxed);
            slot.head.store(
                u64::from(kind as u32) * KIND + u64::from(a),
                Ordering::Release,
            );
        }
    }

    /// The notes kept, the oldest first.
    pub(crate) fn entries(&self) -> heapless::Vec<Entry, JOURNAL> {
        let next = self.next.load(Ordering::Acquire);
        let first = next.saturating_sub(JOURNAL as u64);
        let mut entries = heapless::Vec::new();
        for number in first..next {
            let index = usize::try_from(number % JOURNAL as u64).unwrap_or_default();
            let Some(slot) = self.slots.get(index) else {
                continue;
            };
            let head = slot.head.load(Ordering::Acquire);
            let _ = entries.push(Entry {
                at: slot.at.load(Ordering::Relaxed),
                kind: u32::try_from(head / KIND).unwrap_or_default(),
                a: u32::try_from(head % KIND).unwrap_or_default(),
                value: slot.value.load(Ordering::Relaxed),
            });
        }
        entries
    }
}

#[cfg(test)]
mod tests {
    use super::{JOURNAL, Journal, Kind};

    #[test]
    fn the_last_notes_are_kept_oldest_first() {
        let journal = Journal::new();
        assert!(journal.entries().is_empty());
        for number in 0..(JOURNAL as u64 + 5) {
            journal.note(number, Kind::Write, 7, number * 2);
        }
        let entries = journal.entries();
        assert_eq!(entries.len(), JOURNAL);
        assert_eq!((entries[0].at, entries[0].value), (5, 10));
        assert_eq!(entries[JOURNAL - 1].at, JOURNAL as u64 + 4);
        assert!(entries.iter().all(|entry| (entry.kind, entry.a) == (1, 7)));
    }
}
