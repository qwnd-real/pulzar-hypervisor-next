//! The branch records of the guest's guest.
//!
//! The processor records the control transfers a guest takes in registers — the
//! last branch and the last interrupt, and where it has the stack, a longer
//! history — and a hypervisor has it keep them apart for each guest by turning
//! on branch-record virtualization in the guest's block. This hypervisor does
//! that for every block it runs, the guest's own and the ones it runs the
//! guest's guests with, so that nothing it executes is ever recorded and no
//! guest reads another's. What a guest is owed is how it sees them: its guest's
//! records are held for it as a machine of its own would hold them, which
//! depends on whether the guest asked for that.
//!
//! # A guest that enabled the virtualization
//!
//! Its guest has records of its own, in the guest's block. They are read out of
//! it at the guest's `VMRUN` and written back into it at the exit, and the
//! guest's own records stay where they were, in the guest's own block, which is
//! what the processor puts back.
//!
//! The stack alone is not put back: the processor loads the guest's guest's
//! stack at entry and saves it at the exit, and restores nothing of the host's
//! — so what the guest finds in its stack once its guest exits is its guest's.
//! [`Records::leave`] is that.
//!
//! # A guest that did not
//!
//! The registers are shared. Its guest records into the guest's own, which are
//! loaded into the block it runs with at the entry and carried back into the
//! guest's own block at the exit, so that the guest reads the transfers its
//! guest took.
//!
//! The registers are only these when the machine has the stack for them to be
//! part of: where it has not, the stack's fields of a block are reserved, and
//! nothing here reads or writes one.

use svm::{
    SaveArea, VmcbPlace, VmcbView,
    save::{LBR_STACK_ENTRIES, LbrEntry},
};

/// What the branch-record registers hold.
#[derive(Clone, Copy, Debug)]
pub struct Records {
    debug_control: u64,
    branch_from: u64,
    branch_to: u64,
    exception_from: u64,
    exception_to: u64,
    stack: Option<Stack>,
}

/// The registers of the stack: whether it records, what it holds and what it
/// leaves out.
#[derive(Clone, Copy, Debug)]
struct Stack {
    control: u64,
    entries: [LbrEntry; LBR_STACK_ENTRIES],
    select: u64,
}

impl Records {
    /// What the block `save` belongs to holds, the stack's registers among them
    /// where the machine has `stack`.
    #[must_use]
    pub const fn of(save: &SaveArea, stack: bool) -> Self {
        Self {
            debug_control: save.dbgctl,
            branch_from: save.br_from,
            branch_to: save.br_to,
            exception_from: save.last_excp_from,
            exception_to: save.last_excp_to,
            stack: if stack {
                Some(Stack {
                    control: save.dbgextnctl,
                    entries: save.lbr_stack,
                    select: save.lbr_select,
                })
            } else {
                None
            },
        }
    }

    /// What the guest's block holds, read a field at a time.
    #[must_use]
    pub fn read(view: &VmcbView<'_>, stack: bool) -> Self {
        Self {
            debug_control: view.dbgctl(),
            branch_from: view.br_from(),
            branch_to: view.br_to(),
            exception_from: view.last_excp_from(),
            exception_to: view.last_excp_to(),
            stack: stack.then(|| Stack {
                control: view.dbgextnctl(),
                entries: view.lbr_stack(),
                select: view.lbr_select(),
            }),
        }
    }

    /// Puts these into `save`, answering whether the debug control or the last
    /// transfers — the part the processor caches under its clean field —
    /// changed.
    ///
    /// The stack's registers are not cached under any group, so a change to
    /// them is not reported.
    pub fn load(&self, save: &mut SaveArea) -> bool {
        let before = (
            save.dbgctl,
            save.br_from,
            save.br_to,
            save.last_excp_from,
            save.last_excp_to,
        );
        save.dbgctl = self.debug_control;
        save.br_from = self.branch_from;
        save.br_to = self.branch_to;
        save.last_excp_from = self.exception_from;
        save.last_excp_to = self.exception_to;
        if let Some(stack) = self.stack {
            save.dbgextnctl = stack.control;
            save.lbr_stack = stack.entries;
            save.lbr_select = stack.select;
        }
        before
            != (
                save.dbgctl,
                save.br_from,
                save.br_to,
                save.last_excp_from,
                save.last_excp_to,
            )
    }

    /// Writes these into the guest's block, each with one store.
    pub fn store(&self, place: &VmcbPlace<'_>) {
        place.set_dbgctl(self.debug_control);
        place.set_br_from(self.branch_from);
        place.set_br_to(self.branch_to);
        place.set_last_excp_from(self.exception_from);
        place.set_last_excp_to(self.exception_to);
        if let Some(stack) = self.stack {
            place.set_dbgextnctl(stack.control);
            place.set_lbr_stack(stack.entries);
            place.set_lbr_select(stack.select);
        }
    }

    /// Leaves what the processor leaves of the stack in `save` when a guest
    /// that has records of its own exits: its entries and what they leave out,
    /// and not whether it records, which the guest's own block holds and the
    /// processor puts back.
    pub fn leave(&self, save: &mut SaveArea) {
        if let Some(stack) = self.stack {
            save.lbr_stack = stack.entries;
            save.lbr_select = stack.select;
        }
    }
}

#[cfg(test)]
mod tests {
    //! Each way records move, against blocks whose every field differs, so that
    //! a field carried to the wrong place or left behind shows.

    use core::ptr::NonNull;

    use svm::{
        SaveArea, Vmcb, VmcbPlace, VmcbView,
        save::{LBR_STACK_ENTRIES, LbrEntry},
    };

    use super::Records;

    /// A save area whose records are 1 to 5, its stack's control 6, its
    /// entries 100 and up and its select 7, and whose other fields say they are
    /// not records.
    fn recording() -> SaveArea {
        let mut save = SaveArea::zeroed();
        save.dbgctl = 1;
        save.br_from = 2;
        save.br_to = 3;
        save.last_excp_from = 4;
        save.last_excp_to = 5;
        save.dbgextnctl = 6;
        for (index, entry) in save.lbr_stack.iter_mut().enumerate() {
            let index = index as u64;
            *entry = LbrEntry {
                from: 100 + 2 * index,
                to: 101 + 2 * index,
            };
        }
        save.lbr_select = 7;
        save.rip = 0xDEAD;
        save.spec_ctrl = 0xBEEF;
        save
    }

    #[test]
    fn records_are_loaded_whole_and_nothing_else_is() {
        let mut save = SaveArea::zeroed();
        save.rip = 0x1000;
        let changed = Records::of(&recording(), true).load(&mut save);
        let expected = recording();
        assert!(changed);
        assert_eq!(
            (
                save.dbgctl,
                save.br_from,
                save.br_to,
                save.last_excp_from,
                save.last_excp_to,
                save.dbgextnctl,
                save.lbr_select,
            ),
            (1, 2, 3, 4, 5, 6, 7)
        );
        assert_eq!(save.lbr_stack[0].from, expected.lbr_stack[0].from);
        assert_eq!(
            save.lbr_stack[LBR_STACK_ENTRIES - 1].to,
            expected.lbr_stack[LBR_STACK_ENTRIES - 1].to
        );
        assert_eq!(save.rip, 0x1000, "no register that is not a record");
        assert_eq!(save.spec_ctrl, 0);
    }

    #[test]
    fn a_change_to_the_cached_part_alone_is_reported() {
        let mut save = recording();
        assert!(!Records::of(&save, true).load(&mut save), "nothing changed");
        let mut other = recording();
        other.lbr_select = 8;
        other.lbr_stack[3].from = 0;
        other.dbgextnctl = 0;
        assert!(
            !Records::of(&other, true).load(&mut save),
            "the stack is not part of what the processor caches"
        );
        assert_eq!(save.lbr_select, 8);
        other.br_to = 9;
        assert!(Records::of(&other, true).load(&mut save));
    }

    #[test]
    fn a_machine_without_the_stack_has_none_of_its_registers_touched() {
        let mut save = SaveArea::zeroed();
        save.dbgextnctl = 0x11;
        save.lbr_select = 0x22;
        save.lbr_stack[1].to = 0x33;
        assert!(Records::of(&recording(), false).load(&mut save));
        assert_eq!(save.br_to, 3);
        assert_eq!(save.dbgextnctl, 0x11);
        assert_eq!(save.lbr_select, 0x22);
        assert_eq!(save.lbr_stack[1].to, 0x33);
    }

    #[test]
    fn records_go_into_a_block_and_come_back_out_of_it() {
        let mut vmcb = Vmcb::zeroed();
        vmcb.save.rsp = 0x7000;
        let from = recording();
        // SAFETY: the block is a local that outlives the place and the view,
        // and is aligned by its type.
        let place = unsafe { VmcbPlace::new(NonNull::from(&mut vmcb)) };
        Records::of(&from, true).store(&place);
        let view: VmcbView<'_> = place.view();
        let read = Records::read(&view, true);
        let mut back = SaveArea::zeroed();
        read.load(&mut back);
        assert_eq!(back.dbgctl, 1);
        assert_eq!(back.last_excp_to, 5);
        assert_eq!(back.dbgextnctl, 6);
        assert_eq!(back.lbr_stack[LBR_STACK_ENTRIES - 1].from, 130);
        assert_eq!(back.lbr_select, 7);
        assert_eq!(vmcb.save.rsp, 0x7000, "nothing beside the records");
        assert_eq!(vmcb.save.rip, 0);
    }

    #[test]
    fn leaving_a_guest_with_records_of_its_own_takes_only_its_stack() {
        let mut save = SaveArea::zeroed();
        save.dbgctl = 0x40;
        save.dbgextnctl = 0x50;
        save.br_from = 0x60;
        Records::of(&recording(), true).leave(&mut save);
        assert_eq!(save.lbr_stack[0].from, 100);
        assert_eq!(save.lbr_select, 7);
        assert_eq!(
            (save.dbgctl, save.dbgextnctl, save.br_from),
            (0x40, 0x50, 0x60),
            "what the processor puts back is not taken"
        );
        let mut without = SaveArea::zeroed();
        Records::of(&recording(), false).leave(&mut without);
        assert_eq!(without.lbr_select, 0);
    }
}
