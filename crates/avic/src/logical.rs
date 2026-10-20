//! The logical table: which processor each logical destination of the older
//! face resolves to.
//!
//! The hardware resolves a logically addressed interrupt by indexing this table
//! with each bit of the destination — a bit per processor in the flat model, a
//! bit per member of one of fifteen clusters in the cluster model — and exits
//! if any entry it reaches is invalid. So the table is right exactly when every
//! valid entry names the one processor whose own registers claim that bit, and
//! every bit claimed by none, or by several, or in a way the table cannot
//! express, is invalid and left to the software path, which matches the
//! destination against every controller's registers.
//!
//! # Computed whole
//!
//! [`layout`] is a function of every running processor's logical identity, and
//! the table is recomputed from scratch whenever one of them moves. That makes
//! the table's correctness a property of one function of values, rather than
//! of a sequence of edits that each have to leave it right; and identities move
//! a handful of times per processor per boot.

use core::sync::atomic::{AtomicU32, Ordering};

use cpu::ApicId;
use svm::avic::{LogicalApicEntry, MAX_PHYSICAL_ID};

/// How many entries the table holds: fifteen clusters of four.
pub const ENTRIES: usize = 60;

/// How many processors one cluster of the cluster model holds.
const CLUSTER_MEMBERS: usize = 4;

/// The flat model's selector in the destination format register.
const FLAT: u32 = 0xF;

/// The cluster model's selector.
const CLUSTER: u32 = 0x0;

/// Bits the destination format register's model selector is shifted by.
const FORMAT_SHIFT: u32 = 28;

/// What one processor running the guest says about its logical identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Identity {
    /// A controller in the older face: its identifier, the logical identifier
    /// in the top byte of its logical destination register, and its
    /// destination format register.
    XApic {
        /// The processor's identifier.
        apic_id: ApicId,
        /// Its logical destination register.
        logical: u32,
        /// Its destination format register.
        format: u32,
    },
    /// A controller in the wider face, which derives its logical identifier
    /// from its identifier and never uses the table.
    X2Apic,
}

/// The table for a machine whose running processors have these identities.
///
/// Empty unless every one of them is in the older face and they all use the
/// same model — the sender's own model decides how the hardware reads a
/// destination, so a machine where models differ has no table that resolves
/// every destination the way every receiver would.
#[must_use]
pub fn layout(identities: impl IntoIterator<Item = Identity>) -> [u32; ENTRIES] {
    let mut claims = [0_u16; ENTRIES];
    let mut owners = [None::<ApicId>; ENTRIES];
    let mut model = None;
    for identity in identities {
        let Identity::XApic {
            apic_id,
            logical,
            format,
        } = identity
        else {
            return [INVALID; ENTRIES];
        };
        let this = format >> FORMAT_SHIFT;
        if !matches!(this, FLAT | CLUSTER) || model.is_some_and(|model| model != this) {
            return [INVALID; ENTRIES];
        }
        model = Some(this);
        for slot in slots(this, logical) {
            claims[slot] = claims[slot].saturating_add(1);
            owners[slot] = Some(apic_id);
        }
    }
    core::array::from_fn(|slot| match owners[slot] {
        Some(owner) if claims[slot] == 1 => entry(owner),
        _ => INVALID,
    })
}

/// An entry that names nothing.
const INVALID: u32 = 0;

/// The entry naming `owner`, or nothing where its identifier does not fit the
/// eight bits an entry and the older face have for it.
fn entry(owner: ApicId) -> u32 {
    u8::try_from(owner.get())
        .ok()
        .filter(|id| u16::from(*id) <= MAX_PHYSICAL_ID)
        .map_or(INVALID, |id| {
            LogicalApicEntry::new()
                .with_guest_apic_id(id)
                .with_valid(true)
                .into_bits()
        })
}

/// The table slots a logical destination register claims in `model`.
fn slots(model: u32, logical: u32) -> impl Iterator<Item = usize> {
    let identifier = logical >> 24;
    let (base, members) = if model == FLAT {
        (Some(0), identifier)
    } else {
        let cluster = (identifier >> 4) as usize;
        (
            (cluster < ENTRIES / CLUSTER_MEMBERS).then_some(cluster * CLUSTER_MEMBERS),
            identifier & 0xF,
        )
    };
    (0..u32::BITS)
        .filter(move |bit| members & (1 << bit) != 0)
        .filter_map(move |bit| base.map(|base| base + bit as usize))
}

/// The stores that move a table from `old` to `new`, in the order they must
/// be made.
///
/// Every changing entry is invalidated before any changing entry is made
/// valid, so between the first store and the last the table holds only entries
/// both layouts agree on: a resolution racing the move either finds the same
/// processors either layout would, or reaches an invalid entry and exits.
pub(crate) fn moves(
    old: &[u32; ENTRIES],
    new: &[u32; ENTRIES],
) -> impl Iterator<Item = (usize, u32)> {
    let changed = move |slot: &usize| old[*slot] != new[*slot];
    let withdrawn = (0..ENTRIES)
        .filter(changed)
        .filter(move |slot| old[*slot] != INVALID)
        .map(|slot| (slot, INVALID));
    let published = (0..ENTRIES)
        .filter(changed)
        .filter(move |slot| new[*slot] != INVALID)
        .map(move |slot| (slot, new[slot]));
    withdrawn.chain(published)
}

/// Brings `table` to `new`.
pub(crate) fn publish(table: &[AtomicU32; ENTRIES], new: &[u32; ENTRIES]) {
    let old = core::array::from_fn(|slot| table[slot].load(Ordering::Relaxed));
    for (slot, word) in moves(&old, new) {
        table[slot].store(word, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    //! The table is right when a resolution that does not exit reaches exactly
    //! the processors the software rule would, so each rule is asserted as the
    //! slots it produces.

    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicU32, Ordering};

    use cpu::ApicId;
    use svm::avic::LogicalApicEntry;

    use super::{ENTRIES, INVALID, Identity, layout, moves, publish};

    const FLAT: u32 = 0xFFFF_FFFF;
    const CLUSTER: u32 = 0x0FFF_FFFF;

    fn xapic(apic_id: u32, logical: u8, format: u32) -> Identity {
        Identity::XApic {
            apic_id: ApicId::new(apic_id),
            logical: u32::from(logical) << 24,
            format,
        }
    }

    fn names(table: &[u32; ENTRIES], slot: usize) -> Option<u8> {
        let entry = LogicalApicEntry::from_bits(table[slot]);
        entry.valid().then_some(entry.guest_apic_id())
    }

    fn valid(table: &[u32; ENTRIES]) -> Vec<(usize, u8)> {
        (0..ENTRIES)
            .filter_map(|slot| names(table, slot).map(|id| (slot, id)))
            .collect()
    }

    #[test]
    fn a_flat_identity_is_one_slot_per_bit() {
        let table = layout([xapic(0, 0x01, FLAT), xapic(1, 0x80, FLAT)]);
        assert_eq!(valid(&table), [(0, 0), (7, 1)]);
    }

    #[test]
    fn a_cluster_identity_is_its_cluster_and_its_members() {
        let table = layout([xapic(5, 0x21, CLUSTER), xapic(6, 0xE8, CLUSTER)]);
        assert_eq!(valid(&table), [(8, 5), (59, 6)]);
    }

    #[test]
    fn an_identity_with_several_bits_claims_each_of_them() {
        let table = layout([xapic(3, 0x06, FLAT)]);
        assert_eq!(valid(&table), [(1, 3), (2, 3)]);
    }

    #[test]
    fn a_slot_two_processors_claim_is_left_to_the_software() {
        // In either order, and whichever other slot either of them also claims.
        for identities in [
            [xapic(0, 0x03, FLAT), xapic(1, 0x02, FLAT)],
            [xapic(1, 0x02, FLAT), xapic(0, 0x03, FLAT)],
        ] {
            assert_eq!(valid(&layout(identities)), [(0, 0)]);
        }
    }

    #[test]
    fn the_broadcast_cluster_and_an_empty_identity_claim_nothing() {
        assert_eq!(valid(&layout([xapic(0, 0xF1, CLUSTER)])), []);
        assert_eq!(valid(&layout([xapic(0, 0x00, FLAT)])), []);
    }

    #[test]
    fn a_processor_the_older_face_cannot_name_leaves_its_slot_to_the_software() {
        // Its identifier does not fit the entry, or is the broadcast one.
        for apic_id in [0xFF, 0x100, 0x1FF] {
            assert_eq!(
                valid(&layout([xapic(apic_id, 0x01, FLAT)])),
                [],
                "{apic_id:#x}"
            );
        }
        assert_eq!(valid(&layout([xapic(0xFE, 0x01, FLAT)])), [(0, 0xFE)]);
    }

    #[test]
    fn processors_that_disagree_about_the_model_get_no_table() {
        assert_eq!(
            valid(&layout([xapic(0, 0x01, FLAT), xapic(1, 0x12, CLUSTER)])),
            []
        );
        // A model the architecture does not define.
        assert_eq!(valid(&layout([xapic(0, 0x01, 0x7FFF_FFFF)])), []);
        // A processor in the wider face anywhere.
        assert_eq!(valid(&layout([xapic(0, 0x01, FLAT), Identity::X2Apic])), []);
    }

    #[test]
    fn no_running_processor_is_no_table() {
        assert_eq!(layout([]), [INVALID; ENTRIES]);
    }

    #[test]
    fn a_move_withdraws_every_changing_entry_before_publishing_any() {
        // Processor 0 moves from slot 0 to slot 1 while processor 1 moves from
        // slot 1 to slot 0, and processor 2 stays in slot 2.
        let old = layout([
            xapic(0, 0x01, FLAT),
            xapic(1, 0x02, FLAT),
            xapic(2, 0x04, FLAT),
        ]);
        let new = layout([
            xapic(0, 0x02, FLAT),
            xapic(1, 0x01, FLAT),
            xapic(2, 0x04, FLAT),
        ]);
        let mut table = old;
        let mut publishing = false;
        for (slot, word) in moves(&old, &new) {
            assert_ne!(slot, 2, "an unchanged entry is not stored");
            if word == INVALID {
                assert!(!publishing, "slot {slot} withdrawn after a publication");
            } else {
                publishing = true;
            }
            table[slot] = word;
            // While entries are being withdrawn every valid one is still the old
            // layout's, and once they are being published every valid one is
            // the new layout's — which is only possible if every changing entry
            // was withdrawn before the first was published.
            for check in 0..ENTRIES {
                if table[check] == INVALID {
                    continue;
                }
                let expected = if publishing { new[check] } else { old[check] };
                assert_eq!(table[check], expected, "slot {check}");
            }
        }
        assert_eq!(table, new);

        let cells = old.map(AtomicU32::new);
        publish(&cells, &new);
        assert_eq!(cells.map(|cell| cell.load(Ordering::Relaxed)), new);
    }

    #[test]
    fn publishing_the_same_layout_stores_nothing() {
        let table = layout([xapic(0, 0x01, FLAT)]);
        assert_eq!(moves(&table, &table).count(), 0);
    }
}
