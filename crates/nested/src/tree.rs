//! The nested paging a guest's guest runs with, where the guest runs it with
//! nested paging of its own.
//!
//! The guest's guest's physical addresses are what the guest's nested tables
//! translate, into what the guest calls physical — which means nothing to the
//! processor. So the guest's guest runs on tables composed of the guest's and
//! this hypervisor's ([`npt::nested`]), one tree for every set of the guest's
//! tables, found by everything its contents depend on: the guest's root table,
//! the format the guest's paging mode gives its tables, whether those can deny
//! execution, whether the guest's guest runs with the guest-mode execute trap,
//! and the guest's page-attribute table, whose entries the guest's leaves
//! select their memory types from.
//!
//! The trap is the processor's to enforce, on the composed tree: its leaves
//! carry what the guest's tables say of each region's user bit, which under
//! the trap decides whether the guest's guest's supervisor code may execute
//! there, and a tree without the trap never shares leaves with one under it.
//!
//! A slot holds the tree its block names for as long as the guest's block it
//! was built from asks for nested paging and names the same tables, and lets
//! go of it when that stops: when the block no longer asks for it or names
//! others, when the slot is emptied for another block of the guest's, and when
//! the guest's processor is reset. A tree no slot holds is kept for a while, on
//! the chance that the guest runs that guest again.
//!
//! The guest's guest's own page-attribute table is its own here, as it is on a
//! machine of the guest's: the processor takes the guest's guest's memory
//! types from it and the guest's tables, and the guest's own table is no part
//! of what its guest runs with.
//!
//! # Flush points
//!
//! A guest edits its nested tables with ordinary stores and is entitled to
//! see its edits take effect for its guest only where it flushes its guest's
//! translations: a `VMRUN` whose block asks for a flush, a `VMRUN` that moves
//! its guest to another address-space identifier — a flush by another name,
//! and the one some hypervisors use — and an `INVLPGA`, which names a linear
//! address and so cannot name the guest's tables, but is taken as one all the
//! same. At each, the guest's pages that are unsynced — written too often to
//! watch, or past what watching can afford — have what was composed from them
//! compared against them, the pages composed tables were derived from before
//! every processor writing them faulted are settled, and a tree in which
//! something could not be watched is emptied: so no edit of the guest's
//! survives one in a composed table that does not follow it.
//!
//! A flush of all address-space identifiers covers every composed tree of the
//! guest, including cached trees no slot holds, not just the tree entered.
//! Roots are shared across processors and are not keyed by an identifier;
//! clearing their fallback contents here does not flush another partition's
//! software cache or broadcast the guest's hardware TLB command.

use memory::NestedTables;
use npt::nested::{NptFormat, RootKey, RootRef};
use partition::Partition;
use svm::{ControlArea, SaveArea, intercept::TlbControl};
use vcpu::{AuxiliarySlot, Vcpu};
use x86_64::{
    PhysAddr,
    registers::control::{Cr0Flags, Cr4Flags, EferFlags},
};

use crate::{Nested, NestedError, compose, slot::SLOTS};

/// The tree a slot's guest's guest runs on, and the guest's tables it is
/// composed from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Paging {
    /// What the tree is found by.
    pub key: RootKey,
    /// The tree, held by the slot.
    pub root: RootRef,
    /// The guest's tables, as they are walked for its guest.
    pub tables: NestedTables,
}

/// The format the guest's nested tables have, under the paging state `save`
/// holds — or `None` where paging is off, which leaves nested tables no
/// format at all.
#[must_use]
pub fn format(save: &SaveArea) -> Option<NptFormat> {
    let cr0 = Cr0Flags::from_bits_retain(save.cr0);
    let cr4 = Cr4Flags::from_bits_retain(save.cr4);
    let efer = EferFlags::from_bits_retain(save.efer);
    if !cr0.contains(Cr0Flags::PAGING) {
        return None;
    }
    Some(if !cr4.contains(Cr4Flags::PHYSICAL_ADDRESS_EXTENSION) {
        NptFormat::Legacy2 {
            pse: cr4.contains(Cr4Flags::PAGE_SIZE_EXTENSION),
        }
    } else if !efer.contains(EferFlags::LONG_MODE_ACTIVE) {
        NptFormat::Pae3
    } else if cr4.contains(Cr4Flags::L5_PAGING) {
        NptFormat::Long5
    } else {
        NptFormat::Long4
    })
}

/// The guest's nested tables rooted where `nested_cr3` says, in the shape the
/// guest's own state `save` gives them and judged against `physical_bits` of
/// physical address, for a guest's guest running with the guest-mode execute
/// trap where `gmet` says so and with the supervisor shadow-stack check where
/// `shadow_stack` does — or `None` where the guest's paging is off.
///
/// The check is one the processor ignores for a guest whose own paging has no
/// no-execute bit to mark a page with, which is a guest without the physical
/// address extension or with no-execute disabled.
///
/// The root is kept to the bits that name it in that format: a page below
/// four gigabytes for legacy tables, the 32 bytes of the four pointers for
/// tables of the physical-address extension, and a page inside the physical
/// address width for long-mode tables. What the rest of the field holds is
/// the caching of the root's own access, or nothing.
#[must_use]
pub fn tables(
    nested_cr3: u64,
    gmet: bool,
    shadow_stack: bool,
    save: &SaveArea,
    physical_bits: u8,
) -> Option<NestedTables> {
    let format = format(save)?;
    let width = (1u64 << physical_bits.min(MAXIMUM_PHYSICAL_BITS)) - 1;
    let root = nested_cr3
        & match format {
            NptFormat::Legacy2 { .. } => LEGACY_ROOT,
            NptFormat::Pae3 => POINTERS_ROOT,
            NptFormat::Long4 | NptFormat::Long5 => width & !PAGE_OFFSET,
        };
    let nxe = save.efer & EferFlags::NO_EXECUTE_ENABLE.bits() != 0;
    Some(NestedTables {
        format,
        root,
        nxe,
        physical_bits,
        gib_pages: processor::features().contains(processor::Features::GIB_PAGES),
        gmet,
        shadow_stack: shadow_stack && nxe && !matches!(format, NptFormat::Legacy2 { .. }),
    })
}

/// The key the tree for `tables` is found by, with `pat` the guest's
/// page-attribute table.
#[must_use]
pub const fn key(tables: &NestedTables, pat: u64) -> RootKey {
    RootKey {
        l1_ncr3: PhysAddr::new_truncate(tables.root),
        format: tables.format,
        nxe: tables.nxe,
        gmet: tables.gmet,
        shadow_stack: tables.shadow_stack,
        l1_pat: pat,
    }
}

impl Nested {
    /// The tree the guest's guest whose block has `control` runs on in
    /// `slot`, held by the slot from here on — or `None` where the block does
    /// not ask for nested paging, in which case the slot lets go of whatever
    /// tree it held.
    ///
    /// A tree already held for the same tables is kept as it is. A new one is
    /// held before the old is let go of, so that a tree both name is never
    /// taken apart in between.
    ///
    /// # Errors
    ///
    /// [`NestedError::Uncomposed`] for a guest with no composed tables to run
    /// its guest on, or [`NestedError::Partition`] if no tree could be built.
    pub(crate) fn paging(
        &mut self,
        vcpu: &Vcpu,
        partition: &Partition,
        slot: AuxiliarySlot,
        control: &ControlArea,
    ) -> Result<Option<Paging>, NestedError> {
        let held = self.slots.slot(slot).paging();
        let guest = vcpu.primary_save();
        let wanted = control
            .nested_paging
            .enabled()
            .then(|| {
                tables(
                    control.nested_cr3,
                    control.nested_paging.guest_mode_execute_trap(),
                    control.nested_paging.supervisor_shadow_stack_check(),
                    guest,
                    self.limits.physical_bits,
                )
            })
            .flatten();
        let Some(tables) = wanted else {
            if let (Some(held), Some(composing)) = (held, partition.composing()) {
                composing.release(held.root);
            }
            self.slots.slot_mut(slot).set_paging(None);
            return Ok(None);
        };
        let composing = partition.composing().ok_or(NestedError::Uncomposed)?;
        let key = key(&tables, guest.g_pat);
        if let Some(held) = held.filter(|held| held.key == key) {
            return Ok(Some(held));
        }
        let root = composing.root(key)?;
        if let Some(held) = held {
            composing.release(held.root);
        }
        let paging = Paging { key, root, tables };
        self.slots.slot_mut(slot).set_paging(Some(paging));
        Ok(Some(paging))
    }

    /// Answers the flush point the guest's `VMRUN` of a block with `control`
    /// in `slot` is: a flush of all identifiers covers every composed tree
    /// of this guest, even where this entry uses none. A guest-only flush or
    /// identifier change covers the tree this entry uses.
    ///
    /// # Errors
    ///
    /// As [`flush_point`].
    pub(crate) fn flush_at_entry(
        &mut self,
        partition: &Partition,
        slot: AuxiliarySlot,
        control: &ControlArea,
    ) -> Result<(), NestedError> {
        let held = self.slots.slot(slot);
        let paging = held.paging();
        let flush = entry_flush(control, held.asid12());
        if paging.is_some() {
            self.slots.slot_mut(slot).set_asid12(control.asid);
        }
        let root = match flush {
            TlbControl::DoNothing => return Ok(()),
            TlbControl::FlushAll => None,
            TlbControl::FlushGuest | TlbControl::FlushGuestNonGlobal => {
                let Some(paging) = paging else {
                    return Ok(());
                };
                Some(paging.root)
            }
        };
        self.census.flush_point();
        flush_point(partition, root)?;
        Ok(())
    }

    /// Answers the guest's `INVLPGA` in `asid` as a flush point for every
    /// slot of this processor whose guest's guest last entered with it under
    /// nested paging of the guest's.
    ///
    /// # Errors
    ///
    /// As [`flush_point`].
    pub(crate) fn flush_asid(
        &mut self,
        partition: &Partition,
        asid: u32,
    ) -> Result<(), NestedError> {
        for slot in &self.slots.all()[..SLOTS] {
            if let Some(paging) = slot.paging()
                && slot.asid12() == Some(asid)
            {
                self.census.flush_point();
                flush_point(partition, Some(paging.root))?;
            }
        }
        Ok(())
    }

    /// Readies the tree the guest's guest in `slot` runs on for its entry,
    /// where it runs on one.
    ///
    /// Asked after this processor has said it is entering, which is what
    /// lets a tightening of the guest's own tables that it was not made to
    /// leave for be read here.
    pub fn entering(&self, partition: &Partition, slot: AuxiliarySlot) {
        if let (Some(paging), Some(composing)) =
            (self.slots.slot(slot).paging(), partition.composing())
        {
            composing.refresh(paging.root);
        }
    }
}

/// The flush requested at entry, including an identifier change's flush
/// point for the current tree.
fn entry_flush(control: &ControlArea, previous_asid: Option<u32>) -> TlbControl {
    if control.tlb_control == TlbControl::DoNothing && previous_asid != Some(control.asid) {
        TlbControl::FlushGuest
    } else {
        control.tlb_control
    }
}

/// Answers a flush point of the guest's for the tree `root`, or every built
/// tree of this guest where `root` is `None`. Every unsynced page has what
/// was composed from it compared against it, every page composed tables were
/// derived from before watching was in force everywhere is settled, and a
/// tree is emptied where something it was composed from could not be watched.
///
/// # Errors
///
/// [`NestedError::Uncomposed`] for a specific tree of a guest with no composed
/// tables, or [`NestedError::Partition`] if a processor did not leave the guest
/// for the barrier settling takes — which leaves edits of the guest's that a
/// processor still holding a writable translation made unseen.
fn flush_point(partition: &Partition, root: Option<RootRef>) -> Result<(), NestedError> {
    let Some(composing) = partition.composing() else {
        return root.map_or(Ok(()), |_| Err(NestedError::Uncomposed));
    };
    composing.sync(compose::keeps);
    composing.settle_pending(compose::keeps)?;
    if let Some(root) = root {
        composing.flush(root);
    } else {
        composing.flush_all();
    }
    Ok(())
}

/// The bits of a legacy root naming its table: a page below four gigabytes.
const LEGACY_ROOT: u64 = 0xFFFF_F000;

/// The bits of a root naming the four pointers of the physical-address
/// extension: 32 bytes below four gigabytes.
const POINTERS_ROOT: u64 = 0xFFFF_FFE0;

/// The bits of an address below its page.
const PAGE_OFFSET: u64 = 0xFFF;

/// The widest physical address any format names.
const MAXIMUM_PHYSICAL_BITS: u8 = 52;

#[cfg(test)]
mod tests {
    //! The guest's table format and root, and its entry's flush command scope.

    use npt::nested::NptFormat;
    use svm::{ControlArea, SaveArea, intercept::TlbControl};
    use x86_64::registers::control::{Cr0Flags, Cr4Flags, EferFlags};

    use super::{entry_flush, format, key, tables};

    /// A guest's state with paging on, under `cr4` and `efer`.
    fn paged(cr4: Cr4Flags, efer: EferFlags) -> SaveArea {
        let mut save = SaveArea::zeroed();
        save.cr0 = (Cr0Flags::PAGING | Cr0Flags::PROTECTED_MODE_ENABLE).bits();
        save.cr4 = cr4.bits();
        save.efer = efer.bits();
        save
    }

    #[test]
    fn an_entry_keeps_the_requested_asid_scope() {
        const ASID: u32 = 7;
        for command in [
            TlbControl::DoNothing,
            TlbControl::FlushAll,
            TlbControl::FlushGuest,
            TlbControl::FlushGuestNonGlobal,
        ] {
            let mut control = ControlArea::zeroed();
            control.asid = ASID;
            control.tlb_control = command;
            assert_eq!(entry_flush(&control, Some(ASID)), command);
            for previous in [None, Some(ASID + 1)] {
                let expected = if command == TlbControl::DoNothing {
                    TlbControl::FlushGuest
                } else {
                    command
                };
                assert_eq!(entry_flush(&control, previous), expected);
            }
        }
    }

    #[test]
    fn the_guests_paging_mode_gives_its_tables_their_format() {
        let long = EferFlags::LONG_MODE_ENABLE | EferFlags::LONG_MODE_ACTIVE;
        let pae = Cr4Flags::PHYSICAL_ADDRESS_EXTENSION;
        for (cr4, efer, expected) in [
            (
                Cr4Flags::empty(),
                EferFlags::empty(),
                NptFormat::Legacy2 { pse: false },
            ),
            (
                Cr4Flags::PAGE_SIZE_EXTENSION,
                EferFlags::empty(),
                NptFormat::Legacy2 { pse: true },
            ),
            (pae, EferFlags::empty(), NptFormat::Pae3),
            (pae, long, NptFormat::Long4),
            (pae | Cr4Flags::L5_PAGING, long, NptFormat::Long5),
        ] {
            assert_eq!(format(&paged(cr4, efer)), Some(expected));
        }
        assert_eq!(format(&SaveArea::zeroed()), None, "paging off");
    }

    #[test]
    fn the_root_is_kept_to_the_bits_that_name_it() {
        let legacy = paged(Cr4Flags::empty(), EferFlags::empty());
        let named = tables(0x1_2345_6018, false, false, &legacy, 48).expect("paging on");
        assert_eq!(named.root, 0x2345_6000, "a page below four gigabytes");
        let pae = paged(
            Cr4Flags::PHYSICAL_ADDRESS_EXTENSION,
            EferFlags::NO_EXECUTE_ENABLE,
        );
        let named = tables(0x1_2345_6FF8, false, false, &pae, 48).expect("paging on");
        assert_eq!(named.root, 0x2345_6FE0, "the pointers' 32 bytes");
        assert!(named.nxe);
        let long = paged(
            Cr4Flags::PHYSICAL_ADDRESS_EXTENSION,
            EferFlags::LONG_MODE_ENABLE | EferFlags::LONG_MODE_ACTIVE,
        );
        let named = tables(0xFFF0_1234_5678_9018, false, false, &long, 40).expect("paging on");
        assert_eq!(named.root, 0x34_5678_9000, "a page inside the width");
        assert!(!named.nxe);
        let trapped = tables(0xFFF0_1234_5678_9018, true, false, &long, 40).expect("paging on");
        assert!(trapped.gmet);
        assert_ne!(
            key(&trapped, 7),
            key(&named, 7),
            "the guest-mode execute trap is part of the key"
        );
        let marking = paged(
            Cr4Flags::PHYSICAL_ADDRESS_EXTENSION,
            EferFlags::LONG_MODE_ENABLE
                | EferFlags::LONG_MODE_ACTIVE
                | EferFlags::NO_EXECUTE_ENABLE,
        );
        let unchecked =
            tables(0xFFF0_1234_5678_9018, false, false, &marking, 40).expect("paging on");
        let checked = tables(0xFFF0_1234_5678_9018, false, true, &marking, 40).expect("paging on");
        assert_ne!(
            key(&checked, 7),
            key(&unchecked, 7),
            "the supervisor shadow-stack check is part of the key"
        );
        assert_eq!(
            key(&named, 7).l1_pat,
            7,
            "the guest's attribute table is part of the key"
        );
    }

    #[test]
    fn the_shadow_stack_check_needs_a_no_execute_bit_to_mark_a_page_with() {
        let long = EferFlags::LONG_MODE_ENABLE | EferFlags::LONG_MODE_ACTIVE;
        let pae = Cr4Flags::PHYSICAL_ADDRESS_EXTENSION;
        let checked = |save: &SaveArea| {
            tables(0x1000, false, true, save, 48)
                .expect("paging on")
                .shadow_stack
        };
        assert!(checked(&paged(pae, long | EferFlags::NO_EXECUTE_ENABLE)));
        assert!(checked(&paged(pae, EferFlags::NO_EXECUTE_ENABLE)));
        assert!(!checked(&paged(pae, long)), "no-execute disabled");
        assert!(
            !checked(&paged(Cr4Flags::empty(), EferFlags::NO_EXECUTE_ENABLE)),
            "legacy paging"
        );
        let unchecked = tables(0x1000, false, false, &paged(pae, long), 48).expect("paging on");
        assert!(!unchecked.shadow_stack, "and nothing asked for it");
    }
}
