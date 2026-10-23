//! Nested page faults of a guest's guest the guest runs with nested paging of
//! its own.
//!
//! Such a guest's guest runs on tables composed of the guest's and this
//! hypervisor's ([`crate::tree`]), and a composed table starts out describing
//! nothing: so its nested page faults are mostly the composed tables being
//! asked for a leaf for the first time. Each is answered in one of three ways.
//!
//! - **The guest's.** The guest's own tables refuse the access — an entry not
//!   present, a reserved bit, a permission one of them withholds — or the
//!   address is past what anything composed for the guest's guest can hold —
//!   and the guest is handed the fault as its guest's exit, as the processor
//!   would hand it on a machine of the guest's: what it says of the access is
//!   the processor's report of it, what it says of the entry the walk stopped
//!   at is the walk's, and the fetched instruction bytes are the processor's.
//! - **This hypervisor's to describe.** The guest's tables permit the access
//!   and this hypervisor's own tables describe what they arrive at: a leaf is
//!   composed of the two ([`crate::compose`]) and installed, and the guest's
//!   guest resumes. The leaf is as large as both levels' leaves allow, so that
//!   a guest's guest touching a large page of memory faults once for it.
//! - **This hypervisor's to serve.** The guest's tables permit the access and
//!   this hypervisor answers the address they arrive at itself — a device it
//!   answers for, its own memory, nothing at all: the access is answered as the
//!   guest's own access there would be, with the guest's guest's instruction
//!   read and performed through the guest's tables.
//!
//! Under the guest-mode execute trap the guest's tables tell the guest's
//! guest's supervisor fetches from its user ones, and so does everything here:
//! the processor reports which a fault was, and a fetch reported as a user's
//! from a guest's guest whose block says it ran at a supervisor privilege is
//! taken for a supervisor's — on some processors only the block says so, and
//! taking a supervisor's fetch for a user's would answer a fault the
//! processor raises again for ever.
//!
//! A write of the guest's guest to a page of the guest's own nested tables,
//! which the guest gave it a writable leaf onto, is the one that is neither:
//! the page's writes are watched for the trees composed from it, and the
//! guest's guest's write could only be reported by performing its instruction
//! for it. So the trees stop relying on the page being watched and are
//! emptied at the guest's flush points instead, the page's writes are given
//! back, and the guest's guest's write goes through once it tries again.

use log::warn;
use memory::{Access, NestedAccess, NestedLeaf, Walked, walk_nested};
use npt::{
    Leaf, Level, Outcome,
    nested::{Chain, ComposedLeaf, Installed, NptFormat},
};
use partition::Partition;
use svm::{ExitCode, exit::NestedPageFault};
use vcpu::{AuxiliarySlot, Vcpu};
use x86_64::PhysAddr;

use crate::{Nested, NestedError, compose, reflect::ExitInfo};

/// What a nested page fault of a guest's guest came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Faulted {
    /// The tree the guest's guest runs on lets the access through now, or
    /// the access is to be made again and asked about again.
    Resolved,
    /// The guest's tables refuse the access, and the guest has been handed
    /// the fault: the guest runs next.
    Reflected,
    /// The guest's tables permit the access, and this hypervisor answers the
    /// guest's own access where they arrive as `outcome` says.
    Served(Outcome),
}

impl Nested {
    /// Answers the nested page fault the guest's guest in `slot` exited
    /// with, which runs with nested paging of the guest's.
    ///
    /// # Errors
    ///
    /// [`NestedError::Uncomposed`] if the slot's guest's guest runs on no
    /// composed tables, or [`NestedError`] if the guest's memory or the
    /// composed tables could not be reached, or the barrier settling the
    /// guest's pages takes could not be finished.
    pub fn page_fault(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        slot: AuxiliarySlot,
    ) -> Result<Faulted, NestedError> {
        let paging = self
            .slots
            .slot(slot)
            .paging()
            .ok_or(NestedError::Uncomposed)?;
        let composing = partition.composing().ok_or(NestedError::Uncomposed)?;
        let control = vcpu.control();
        let reported = NestedPageFault::from_bits(control.exit_info_1);
        let supervisor =
            paging.tables.gmet && (!reported.user() || vcpu.save().cpl < USER_PRIVILEGE);
        // Every access is a user's at the nested level but under the trap,
        // and a shadow-stack access is one the tables judge only under the
        // supervisor shadow-stack check.
        let cause = reported
            .with_user(!supervisor)
            .with_shadow_stack(reported.shadow_stack() && paging.tables.shadow_stack);
        // Never one the processor reports, whose physical addresses all fit.
        let Ok(l2) = PhysAddr::try_new(control.exit_info_2) else {
            return Ok(Faulted::Served(Outcome::Unaddressable));
        };
        // An address the composed tables cannot hold — past what the guest's
        // format translates, or past the four levels the processor walks — is
        // one the guest's guest has no memory at as far as anything composed
        // for it can say, and the guest is told so as a fault its tables owe.
        // Stopping on it instead, as on an address the guest itself cannot
        // have, would let a guest's guest stop the processor.
        if l2.as_u64() >= paging.tables.format.limit() {
            if paging.tables.format == NptFormat::Long5 {
                self.beyond_reach(l2);
            }
            self.reflect_fault(vcpu, partition, slot, cause, l2, (false, false, false))?;
            return Ok(Faulted::Reflected);
        }
        if composing.satisfies(paging.root, l2, cause) {
            return Ok(Faulted::Resolved);
        }
        let access = nested_access(cause, supervisor);
        for _ in 0..ATTEMPTS {
            let fill = composing.begin(paging.root)?;
            let mut chain = Chain::new();
            let remembered = &mut self.remembered;
            let walked = partition.with_physical(|guest| {
                walk_nested(
                    guest,
                    remembered,
                    paging.tables,
                    l2.as_u64(),
                    access,
                    true,
                    &mut chain,
                )
            })?;
            let leaf = match walked {
                Walked::Leaf(leaf) => leaf,
                Walked::Refused {
                    present,
                    reserved,
                    supervisor_shadow_stack,
                } => {
                    let entry = (present, reserved, supervisor_shadow_stack);
                    self.reflect_fault(vcpu, partition, slot, cause, l2, entry)?;
                    return Ok(Faulted::Reflected);
                }
                Walked::Beyond => {
                    self.reflect_fault(vcpu, partition, slot, cause, l2, (false, false, false))?;
                    return Ok(Faulted::Reflected);
                }
            };
            let l1 = leaf.base + (l2.as_u64() & (leaf.size - 1));
            let answer = match composing.leaf(l1)? {
                Some(answer) if permits(&answer, access.access) => answer,
                // This hypervisor answers the guest's own access there as it
                // answers it for the guest — describing it, where nothing did
                // yet.
                _ => match partition.resolve(l1, cause)? {
                    Outcome::Filled => continue,
                    Outcome::Tracked { page } => {
                        composing.forsake(page);
                        return Ok(Faulted::Resolved);
                    }
                    outcome => return Ok(Faulted::Served(outcome)),
                },
            };
            if withholds(paging.tables.shadow_stack, cause, &leaf, &answer) {
                if answer.tracked {
                    composing.forsake(l1.align_down(PAGE));
                    return Ok(Faulted::Resolved);
                }
                let entry = (true, false, true);
                self.reflect_fault(vcpu, partition, slot, cause, l2, entry)?;
                return Ok(Faulted::Reflected);
            }
            let composed = composed(
                paging.key.l1_pat,
                paging.tables.shadow_stack,
                &leaf,
                &answer,
                l2,
                l1,
            );
            match composing.install(paging.root, composed, &chain, fill)? {
                Installed::Placed { settle } => {
                    if settle {
                        composing.settle_pending(compose::keeps)?;
                    }
                    return Ok(Faulted::Resolved);
                }
                Installed::Raced => {}
            }
        }
        // Overtaken every time: the guest's guest makes the access again, and
        // whatever kept changing under the descriptions is asked again then.
        Ok(Faulted::Resolved)
    }

    /// Counts the guest's guest reaching `l2`, which the guest's five-level
    /// tables may well translate and no composed table can hold, and says so
    /// the first time on this processor: the fault the guest is handed for it
    /// is this hypervisor's limit rather than anything in the guest's tables,
    /// and a guest that finds its own tables permitting the access may go on
    /// retrying it.
    fn beyond_reach(&mut self, l2: PhysAddr) {
        if self.census.beyond_reach() {
            warn!(
                "nested: the guest's guest reached {:#x}, past the four levels composed tables \
                 hold for the guest's five-level ones; handed to the guest as a fault, and \
                 not reported again on this processor",
                l2.as_u64()
            );
        }
    }

    /// Hands the guest the nested page fault its tables owe its guest in
    /// `slot`, at `l2`, for the access `cause` describes — a user's but under
    /// the guest-mode execute trap: `entry` says what the entry the walk
    /// stopped at was, whether it was present, whether a reserved bit of it
    /// was set, and whether it marked its page for a supervisor shadow stack.
    fn reflect_fault(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        slot: AuxiliarySlot,
        cause: NestedPageFault,
        l2: PhysAddr,
        entry: (bool, bool, bool),
    ) -> Result<(), NestedError> {
        let (present, reserved, supervisor_shadow_stack) = entry;
        let info1 = NestedPageFault::new()
            .with_present(present)
            .with_write(cause.write())
            .with_user(cause.user())
            .with_reserved_bit(reserved)
            .with_instruction_fetch(cause.instruction_fetch())
            .with_shadow_stack(cause.shadow_stack())
            .with_final_address(cause.final_address())
            .with_page_table_walk(cause.page_table_walk())
            .with_supervisor_shadow_stack(supervisor_shadow_stack);
        let control = vcpu.control();
        let fetched = (control.fetched_bytes, control.instruction_bytes);
        let interrupted = self.undelivered(vcpu, slot);
        let exit = ExitInfo {
            code: ExitCode::NPF,
            info1: info1.into_bits(),
            info2: l2.as_u64(),
            interrupted,
            next_rip: 0,
            fetched,
        };
        self.synthesize(vcpu, partition, slot, exit)
    }
}

/// The access the guest's tables are asked about for the nested page fault
/// `cause`, made at a supervisor privilege where `supervisor` says so.
///
/// A walk of the guest's guest's own page tables writes them at the nested
/// level, to record what it did.
fn nested_access(cause: NestedPageFault, supervisor: bool) -> NestedAccess {
    let access = if cause.write() || cause.page_table_walk() {
        Access::Write
    } else if cause.instruction_fetch() {
        Access::Execute
    } else {
        Access::Read
    };
    NestedAccess {
        access,
        supervisor,
        shadow_stack: cause.shadow_stack(),
    }
}

/// Whether the shadow-stack access `cause` describes, to a page the guest's
/// `leaf` marks for a shadow stack under the check where `checked` says so,
/// is one this hypervisor cannot let through: a shadow-stack write goes
/// through such a leaf whatever it says of writes, so a page this
/// hypervisor's `answer` does not let be written, and must see every write
/// to, cannot be described as one.
fn withholds(checked: bool, cause: NestedPageFault, leaf: &NestedLeaf, answer: &Leaf) -> bool {
    checked
        && leaf.shadow_stack
        && cause.shadow_stack()
        && !answer.access.contains(npt::Access::WRITE)
}

/// Whether this hypervisor's leaf `answer` permits the access.
fn permits(answer: &Leaf, access: Access) -> bool {
    match access {
        Access::Read => true,
        Access::Write => answer.access.contains(npt::Access::WRITE),
        Access::Execute => answer.access.contains(npt::Access::EXECUTE),
    }
}

/// The composed leaf for the guest's guest's `l2`, out of the guest's `leaf`
/// translating it to `l1` and this hypervisor's `answer` for `l1`, with `pat`
/// the guest's page-attribute table.
///
/// As large as both leaves allow — a region of that size around `l2` lies in
/// the guest's leaf and around `l1` in this hypervisor's, at the same offset,
/// because both leaves are aligned to their own sizes — and permitting what
/// both permit, a write only where the guest's leaf records one — and marked
/// supervisor where the guest's leaf is, which only the guest-mode execute
/// trap or a page marked for a shadow stack lets a walk end at.
///
/// Under the supervisor shadow-stack check, `checked`, a leaf that is
/// no-execute and marked supervisor is a shadow stack's, to the processor. So
/// such a leaf is marked supervisor only where the guest's is a shadow
/// stack's and this hypervisor's tables let the page be written; any other
/// leaf that would be no-execute is marked user, which the trap treats the
/// same.
fn composed(
    pat: u64,
    checked: bool,
    leaf: &NestedLeaf,
    answer: &Leaf,
    l2: PhysAddr,
    l1: PhysAddr,
) -> ComposedLeaf {
    let room = leaf.size.min(answer.size());
    let level = [Level::Pointer, Level::Directory, Level::Page]
        .into_iter()
        .find(|level| span(*level) <= room)
        .unwrap_or(Level::Page);
    let block = l1.align_down(span(level));
    let mut access = leaf.access.intersection(answer.access);
    if !leaf.dirty {
        access.remove(npt::Access::WRITE);
    }
    let supervisor = if checked {
        let shadow_stack = leaf.shadow_stack && answer.access.contains(npt::Access::WRITE);
        shadow_stack || (!leaf.user && access.contains(npt::Access::EXECUTE))
    } else {
        !leaf.user
    };
    ComposedLeaf {
        l2,
        level,
        frame: answer.frame + (block - answer.base),
        access,
        memory: compose::memory(pat, leaf.memory),
        supervisor,
    }
}

/// Bytes a leaf at `level` describes.
const fn span(level: Level) -> u64 {
    match level {
        Level::Page => 1 << 12,
        Level::Directory => 1 << 21,
        Level::Pointer => 1 << 30,
        Level::Root => 1 << 39,
    }
}

/// How many descriptions of one address are made before the guest's guest is
/// left to fault on it again.
const ATTEMPTS: usize = 8;

/// The privilege of user code.
const USER_PRIVILEGE: u8 = 3;

/// Bytes in a page.
const PAGE: u64 = 1 << 12;

#[cfg(test)]
mod tests {
    //! The composed leaf out of the two levels' leaves.

    use memory::NestedLeaf;
    use npt::{Access, Leaf, Level};
    use paging::cpu::{MemoryType, PAT_AT_RESET, PatIndex};
    use x86_64::PhysAddr;

    use super::composed;

    /// The guest's leaf of `size` from `base`, writable and dirty where `dirty`
    /// says so.
    fn guests(base: u64, size: u64, dirty: bool) -> NestedLeaf {
        NestedLeaf {
            base: PhysAddr::new(base),
            size,
            access: Access::all(),
            user: true,
            dirty,
            memory: 0,
            shadow_stack: false,
        }
    }

    /// This hypervisor's leaf at `level` from `base`, to `frame`.
    fn answer(base: u64, level: Level, frame: u64, access: Access) -> Leaf {
        Leaf {
            base: PhysAddr::new(base),
            level,
            frame: PhysAddr::new(frame),
            access,
            tracked: false,
        }
    }

    #[test]
    fn the_leaf_is_as_large_as_both_levels_allow_and_lands_where_they_send_it() {
        // The guest maps a gigabyte at 3 GiB to its 1 GiB; this hypervisor
        // describes its 1 GiB a 2 MiB page at a time, identically.
        let l2 = PhysAddr::new((3 << 30) + 0x0034_5678);
        let l1 = PhysAddr::new((1 << 30) + 0x0034_5678);
        let leaf = guests(1 << 30, 1 << 30, true);
        let here = answer(
            (1 << 30) + (2 << 20),
            Level::Directory,
            (1 << 30) + (2 << 20),
            Access::all(),
        );
        let made = composed(PAT_AT_RESET, false, &leaf, &here, l2, l1);
        assert_eq!(made.level, Level::Directory);
        assert_eq!(made.frame, PhysAddr::new((1 << 30) + (2 << 20)));
        assert_eq!(made.access, Access::all());
        assert_eq!(made.memory, PatIndex::WRITE_BACK);

        // Where this hypervisor's leaf is a page, so is the composed one, and
        // it goes where that page goes.
        let page = answer(
            l1.align_down(4096u64).as_u64(),
            Level::Page,
            0x7000,
            Access::EXECUTE,
        );
        let made = composed(PAT_AT_RESET, false, &leaf, &page, l2, l1);
        assert_eq!(
            (made.level, made.frame),
            (Level::Page, PhysAddr::new(0x7000))
        );
        assert_eq!(made.access, Access::EXECUTE, "and permits what both do");
    }

    #[test]
    fn a_write_is_permitted_only_where_the_guests_leaf_records_one() {
        let l1 = PhysAddr::new(0x5000);
        let here = answer(0x5000, Level::Page, 0x5000, Access::all());
        let clean = composed(
            PAT_AT_RESET,
            false,
            &guests(0x5000, 4096, false),
            &here,
            l1,
            l1,
        );
        assert!(!clean.access.contains(Access::WRITE));
        let dirty = composed(
            PAT_AT_RESET,
            false,
            &guests(0x5000, 4096, true),
            &here,
            l1,
            l1,
        );
        assert!(dirty.access.contains(Access::WRITE));
    }

    #[test]
    fn a_source_watch_affects_new_leaves_but_not_the_previously_composed_value() {
        let l1 = PhysAddr::new(0x5000);
        let leaf = guests(0x5000, 4096, true);
        let before = answer(0x5000, Level::Page, 0x5000, Access::all());
        let installed = composed(PAT_AT_RESET, false, &leaf, &before, l1, l1);
        let tracked = Leaf {
            access: before.access.difference(Access::WRITE),
            tracked: true,
            ..before
        };
        let rebuilt = composed(PAT_AT_RESET, false, &leaf, &tracked, l1, l1);
        assert!(installed.access.contains(Access::WRITE));
        assert!(!rebuilt.access.contains(Access::WRITE));
        assert_eq!(installed.frame, rebuilt.frame);
    }

    #[test]
    fn the_leaf_is_marked_supervisor_where_the_guests_is() {
        let l1 = PhysAddr::new(0x5000);
        let here = answer(0x5000, Level::Page, 0x5000, Access::all());
        let user = composed(
            PAT_AT_RESET,
            false,
            &guests(0x5000, 4096, true),
            &here,
            l1,
            l1,
        );
        assert!(!user.supervisor);
        let leaf = NestedLeaf {
            user: false,
            ..guests(0x5000, 4096, true)
        };
        let supervisor = composed(PAT_AT_RESET, false, &leaf, &here, l1, l1);
        assert!(supervisor.supervisor);
        assert_eq!(supervisor.access, Access::all(), "and permits all the rest");
    }

    #[test]
    fn under_the_check_a_leaf_is_marked_supervisor_only_for_a_shadow_stack_or_to_execute_from() {
        let l1 = PhysAddr::new(0x5000);
        let open = answer(0x5000, Level::Page, 0x5000, Access::all());
        let read_only = answer(0x5000, Level::Page, 0x5000, Access::EXECUTE);
        // The guest's leaf for a shadow stack: no-execute, supervisor, and
        // writable beneath entries that all permit a write.
        let stack = NestedLeaf {
            user: false,
            access: Access::WRITE,
            shadow_stack: true,
            ..guests(0x5000, 4096, true)
        };
        let made = composed(PAT_AT_RESET, true, &stack, &open, l1, l1);
        assert!(made.supervisor);
        assert_eq!(made.access, Access::WRITE, "and permits no execution");
        let made = composed(PAT_AT_RESET, true, &stack, &read_only, l1, l1);
        assert!(
            !made.supervisor,
            "not where this hypervisor must see the writes a shadow stack's would skip"
        );
        assert!(!made.access.contains(Access::EXECUTE));
        let made = composed(PAT_AT_RESET, false, &stack, &open, l1, l1);
        assert!(made.supervisor, "and without the check it is the guest's");

        // A supervisor leaf of the guest's that is no shadow stack executes,
        // or it would look like one.
        let code = NestedLeaf {
            user: false,
            ..guests(0x5000, 4096, true)
        };
        assert!(composed(PAT_AT_RESET, true, &code, &open, l1, l1).supervisor);
        let data = answer(0x5000, Level::Page, 0x5000, Access::WRITE);
        let made = composed(PAT_AT_RESET, true, &code, &data, l1, l1);
        assert!(!made.access.contains(Access::EXECUTE));
        assert!(
            !made.supervisor,
            "it is user, whose data the trap leaves alone"
        );
    }

    #[test]
    fn the_memory_type_is_what_the_guests_leaf_selects_of_its_table() {
        let l1 = PhysAddr::new(0x5000);
        let here = answer(0x5000, Level::Page, 0x5000, Access::all());
        let leaf = NestedLeaf {
            memory: 1,
            ..guests(0x5000, 4096, true)
        };
        let made = composed(PAT_AT_RESET, false, &leaf, &here, l1, l1);
        assert_eq!(made.memory, PatIndex::of(MemoryType::WriteThrough));
    }
}
