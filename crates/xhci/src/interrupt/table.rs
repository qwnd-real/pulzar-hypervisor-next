//! The guest's MSI-X table, as the layer keeps it.
//!
//! The table is in the controller's register space, and the layer sees every
//! write the guest makes to it; the controller sees them too, so that its own
//! messages are the guest's. The layer's copy is what it writes messages from
//! when it makes an interrupt the controller did not raise, and what the
//! routes are made from. It is read without a lock: an entry the guest changes
//! while it is unmasked is changing under the reader, as it would under the
//! function, and the specification asks software to mask an entry first.
//!
//! Entry `k` is interrupter `k`'s (xHCI §4.17.1). A reset leaves every entry
//! masked (PCI Local Bus Specification §6.8.2.9).

use alloc::boxed::Box;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use super::message::Message;
use crate::mmio::{Width, high, join, low};

/// Bytes of an entry (PCI Local Bus Specification §6.8.2).
const ENTRY: u64 = 16;

/// Interrupters whose messages can be held back.
const WORDS: usize = 16;

/// One entry.
#[derive(Debug)]
struct Entry {
    /// Message Address.
    address: AtomicU64,
    /// Message Data.
    data: AtomicU32,
    /// Vector Control's Mask Bit.
    masked: AtomicBool,
}

/// What a write to the table changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Written {
    /// The entry, which is the interrupter.
    pub(crate) interrupter: u16,
    /// Whether the entry went from masked to unmasked.
    pub(crate) unmasked: bool,
}

/// The interrupters whose message waits for a mask to lift.
#[derive(Debug, Default)]
pub(crate) struct Held([AtomicU64; WORDS]);

impl Held {
    /// Interrupter `index`'s message waits.
    pub(crate) fn hold(&self, index: u16) {
        if let Some((word, bit)) = place(index) {
            self.0[word].fetch_or(bit, Ordering::AcqRel);
        }
    }

    /// Whether interrupter `index`'s message waited; it no longer does.
    pub(crate) fn take(&self, index: u16) -> bool {
        place(index).is_some_and(|(word, bit)| {
            let before = self.0[word].fetch_and(!bit, Ordering::AcqRel);
            before / bit % 2 == 1
        })
    }

    /// Every message that waited, one bit per interrupter, 64 to a word; none
    /// waits now.
    pub(crate) fn take_all(&self) -> [u64; WORDS] {
        core::array::from_fn(|word| self.0[word].swap(0, Ordering::AcqRel))
    }

    /// Forgets what waited.
    pub(crate) fn clear(&self) {
        let _ = self.take_all();
    }
}

/// The word of the held set interrupter `index` is in, and its bit.
fn place(index: u16) -> Option<(usize, u64)> {
    let word = usize::from(index / 64);
    let bit = 1_u64.checked_shl(u32::from(index % 64))?;
    (word < WORDS).then_some((word, bit))
}

/// The table.
#[derive(Debug)]
pub(crate) struct MsixTable {
    /// The entries.
    entries: Box<[Entry]>,
}

impl MsixTable {
    /// A table of `entries` entries, all masked.
    pub(crate) fn new(entries: usize) -> Self {
        Self {
            entries: (0..entries)
                .map(|_| Entry {
                    address: AtomicU64::new(0),
                    data: AtomicU32::new(0),
                    masked: AtomicBool::new(true),
                })
                .collect(),
        }
    }

    /// The number of entries.
    pub(crate) fn len(&self) -> u16 {
        u16::try_from(self.entries.len()).unwrap_or(u16::MAX)
    }

    /// The message of entry `index`, and whether the entry is masked.
    pub(crate) fn message(&self, index: u16) -> Option<(Message, bool)> {
        let entry = self.entries.get(usize::from(index))?;
        // Unmasking publishes the guest's preceding address and data writes.
        // Acquire it before reading the payload, including a held retry.
        let masked = entry.masked.load(Ordering::Acquire);
        Some((
            Message {
                address: entry.address.load(Ordering::Acquire),
                data: entry.data.load(Ordering::Acquire),
            },
            masked,
        ))
    }

    /// The guest writes `value` to `width` bytes at `offset` into the table;
    /// `None` if that is no write the layer follows: a byte or a word, an
    /// access across two fields, or an offset outside the table.
    pub(crate) fn write(&self, offset: u64, width: Width, value: u64) -> Option<Written> {
        let interrupter = u16::try_from(offset / ENTRY).ok()?;
        let entry = self.entries.get(usize::from(interrupter))?;
        let was_masked = entry.masked.load(Ordering::Acquire);
        let dword = |entry: &Entry, field: u64, value: u32| match field {
            0 => {
                let address = entry.address.load(Ordering::Acquire);
                entry
                    .address
                    .store(join(value, high(address)), Ordering::Release);
            }
            4 => {
                let address = entry.address.load(Ordering::Acquire);
                entry
                    .address
                    .store(join(low(address), value), Ordering::Release);
            }
            8 => entry.data.store(value, Ordering::Release),
            _ => entry.masked.store(value % 2 == 1, Ordering::Release),
        };
        match (width, offset % ENTRY) {
            (Width::Dword, field @ (0 | 4 | 8 | 12)) => dword(entry, field, low(value)),
            (Width::Qword, 0) => entry.address.store(value, Ordering::Release),
            (Width::Qword, 8) => {
                dword(entry, 8, low(value));
                dword(entry, 12, high(value));
            }
            _ => return None,
        }
        Some(Written {
            interrupter,
            unmasked: was_masked && !entry.masked.load(Ordering::Acquire),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Held, MsixTable, WORDS, Written};
    use crate::{interrupt::Message, mmio::Width};

    #[test]
    fn a_table_starts_masked_and_empty() {
        let table = MsixTable::new(4);
        assert_eq!(table.message(3), Some((Message::default(), true)));
        assert_eq!(table.message(4), None);
    }

    #[test]
    fn dwords_and_qwords_make_an_entry() {
        let table = MsixTable::new(4);
        assert_eq!(
            table.write(16 + 4, Width::Dword, 0x1),
            Some(Written {
                interrupter: 1,
                unmasked: false
            })
        );
        table.write(16, Width::Dword, 0xFEE0_3000);
        table.write(16 + 8, Width::Dword, 0x41);
        assert_eq!(
            table.message(1),
            Some((
                Message {
                    address: 0x1_FEE0_3000,
                    data: 0x41
                },
                true
            ))
        );
        // Unmasking is reported once; a qword writes data and control.
        assert_eq!(
            table.write(16 + 12, Width::Dword, 0),
            Some(Written {
                interrupter: 1,
                unmasked: true
            })
        );
        assert_eq!(
            table.write(16 + 12, Width::Dword, 0),
            Some(Written {
                interrupter: 1,
                unmasked: false
            })
        );
        table.write(16 + 8, Width::Qword, 0x1_0000_0042);
        assert_eq!(
            table
                .message(1)
                .map(|(message, masked)| (message.data, masked)),
            Some((0x42, true))
        );
        table.write(16, Width::Qword, 0xFEE0_1000);
        assert_eq!(
            table.message(1).map(|(message, _)| message.address),
            Some(0xFEE0_1000)
        );
    }

    #[test]
    fn what_the_layer_does_not_follow_changes_nothing() {
        let table = MsixTable::new(2);
        assert_eq!(table.write(0, Width::Byte, 0xFF), None);
        assert_eq!(table.write(0, Width::Word, 0xFFFF), None);
        assert_eq!(table.write(4, Width::Qword, 0xFFFF), None);
        assert_eq!(table.write(32, Width::Dword, 0xFFFF), None);
        assert_eq!(table.message(0), Some((Message::default(), true)));
    }

    #[test]
    fn a_held_message_is_taken_once() {
        let held = Held::default();
        assert_eq!(held.take_all(), [0; WORDS]);
        held.hold(0);
        held.hold(70);
        held.hold(1023);
        assert!(held.take(70));
        assert!(!held.take(70));
        let all = held.take_all();
        assert_eq!(all[0], 1);
        assert_eq!(all[15], u64::MAX / 2 + 1);
        assert_eq!(held.take_all(), [0; WORDS]);
        held.hold(5);
        held.clear();
        assert_eq!(held.take_all(), [0; WORDS]);
    }
}
