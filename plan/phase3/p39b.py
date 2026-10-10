def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        assert s.count(old) == 1, (p, old[:200], s.count(old))
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='').write(s)


edit('crates/npt/src/nested/mod.rs', [
("""            self.pool.count() - self.pool.free() - self.pool.retired(),""",
 """            self.pool
                .count()
                .saturating_sub(self.pool.free())
                .saturating_sub(self.pool.retired()),"""),
("""        assert_eq!(machine.composed(root), None, "a tree starts empty");

        assert_eq!(machine.describe(root), Installed::Placed { settle: false });
""", """        assert_eq!(machine.composed(root), None, "a tree starts empty");

        assert_eq!(machine.describe(root), Installed::Placed { settle: false });
        assert_eq!(
            machine.composer.counts.placed.load(Ordering::Relaxed),
            1,
            "and is counted"
        );
        machine.composer.describe(&machine.npt, "test");
"""),
])

edit('crates/partition/src/lib.rs', [
("""        self.npt.describe(who);
        self.devices.read().describe(who);""", """        self.npt.describe(who);
        if let Some(composer) = &self.composer {
            composer.describe(&self.npt, who);
        }
        self.devices.read().describe(who);"""),
("""    /// Lets go of a tree a slot held.
    pub fn release(&self, root: RootRef) {
        self.composer.release(self.npt, root);
    }""", """    /// Lets go of a tree a slot held.
    pub fn release(&self, root: RootRef) {
        self.composer.release(self.npt, root);
    }

    /// Logs what the composed tables hold and have come to.
    pub fn describe(&self, who: &str) {
        self.composer.describe(self.npt, who);
    }"""),
])

edit('crates/nested/src/census.rs', [
("""//! is bouncing between the levels, and how often the guest's `VMRUN`s are
//! entered, refused, or ended by an exit this hypervisor made up.""", """//! is bouncing between the levels, and how often the guest's `VMRUN`s are
//! entered, refused, or ended by an exit this hypervisor made up. Where the
//! guest runs its guest with nested paging of its own, it counts how the
//! nested page faults were answered and how many flush points the guest
//! made, beside what the composed tables report of themselves."""),
("""use log::info;
use svm::ExitCode;
""", """use log::info;
use svm::ExitCode;

use crate::npf::Faulted;
"""),
("""    /// The guest's `VMRUN`s refused with `VMEXIT_INVALID`.
    refused: u64,""", """    /// The guest's `VMRUN`s refused with `VMEXIT_INVALID`.
    refused: u64,
    /// Nested page faults of a guest's guest on composed tables, by how they
    /// were answered: described, handed to the guest, served here.
    faults: [u64; FAULTED],
    /// Points at which the guest relied on its edits to its nested tables.
    flush_points: u64,"""),
("""            entered: 0,
            refused: 0,
            counted: 0,""", """            entered: 0,
            refused: 0,
            faults: [0; FAULTED],
            flush_points: 0,
            counted: 0,"""),
("""    /// Counts one exit of a guest's guest reporting `code` that went where
    /// `outcome` says, and writes a summary if enough have accumulated.
    pub fn exit(&mut self, code: ExitCode, outcome: Outcome) {""", """    /// Counts one exit of a guest's guest reporting `code` that went where
    /// `outcome` says, and writes a summary if enough have accumulated —
    /// answering whether it did, for whatever reports beside it.
    pub fn exit(&mut self, code: ExitCode, outcome: Outcome) -> bool {"""),
("""        if self.counted >= Self::INTERVAL {
            self.summarize();
        }
    }""", """        let due = self.counted >= Self::INTERVAL;
        if due {
            self.summarize();
        }
        due
    }

    /// Counts a nested page fault of a guest's guest on composed tables,
    /// answered as `faulted` says.
    pub const fn fault(&mut self, faulted: &Faulted) {
        let index = match faulted {
            Faulted::Resolved => 0,
            Faulted::Reflected => 1,
            Faulted::Served(_) => 2,
        };
        self.faults[index] = self.faults[index].saturating_add(1);
    }

    /// Counts a point at which the guest relied on its edits to the nested
    /// tables of a guest it runs with nested paging of its own.
    pub const fn flush_point(&mut self) {
        self.flush_points = self.flush_points.saturating_add(1);
    }"""),
("""        if self.others != 0 {
            info!("nested:   {} of other codes", self.others);
        }""", """        if self.others != 0 {
            info!("nested:   {} of other codes", self.others);
        }
        let [described, handed, served] = self.faults;
        if described + handed + served + self.flush_points != 0 {
            info!(
                "nested:   on composed tables, {described} faults described, {handed} handed to \\
                 the guest, {served} served here; {} flush points",
                self.flush_points
            );
        }"""),
("""/// How many places an exit can go.
const OUTCOMES: usize = 3;""", """/// How many places an exit can go.
const OUTCOMES: usize = 3;

/// How many ways a nested page fault on composed tables is answered.
const FAULTED: usize = 3;"""),
])

edit('crates/nested/src/tree.rs', [
("""        self.slots.slot_mut(slot).set_asid12(control.asid);
        if flushes {
            flush_point(partition, paging.root)?;
        }
        Ok(())""", """        self.slots.slot_mut(slot).set_asid12(control.asid);
        if flushes {
            self.census.flush_point();
            flush_point(partition, paging.root)?;
        }
        Ok(())"""),
("""    pub(crate) fn flush_asid(&self, partition: &Partition, asid: u32) -> Result<(), NestedError> {
        for slot in &self.slots.all()[..SLOTS] {
            if let Some(paging) = slot.paging()
                && slot.asid12() == Some(asid)
            {
                flush_point(partition, paging.root)?;
            }
        }
        Ok(())
    }""", """    pub(crate) fn flush_asid(
        &mut self,
        partition: &Partition,
        asid: u32,
    ) -> Result<(), NestedError> {
        for slot in &self.slots.all()[..SLOTS] {
            if let Some(paging) = slot.paging()
                && slot.asid12() == Some(asid)
            {
                self.census.flush_point();
                flush_point(partition, paging.root)?;
            }
        }
        Ok(())
    }"""),
])

edit('crates/exits/src/inner.rs', [
("""    nested.census().exit(code, outcome);""", """    if nested.census().exit(code, outcome)
        && let Some(composing) = partition.composing()
    {
        composing.describe("nested");
    }"""),
("""        Answer::PageFault if running.is_some() => {
            match nested.page_fault(vcpu, partition, slot)? {""", """        Answer::PageFault if running.is_some() => {
            let faulted = nested.page_fault(vcpu, partition, slot)?;
            nested.census().fault(&faulted);
            match faulted {"""),
])
print('ok')
