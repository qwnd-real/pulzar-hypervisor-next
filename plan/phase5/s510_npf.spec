<<<OLD
        if l2.as_u64() >= paging.tables.format.limit() {
            self.reflect_fault(vcpu, partition, slot, cause, l2, false, false)?;
            return Ok(Faulted::Reflected);
        }
===
        if l2.as_u64() >= paging.tables.format.limit() {
            if paging.tables.format == NptFormat::Long5 {
                self.beyond_reach(l2);
            }
            self.reflect_fault(vcpu, partition, slot, cause, l2, false, false)?;
            return Ok(Faulted::Reflected);
        }
>>>
<<<OLD
    /// Hands the guest the nested page fault its tables owe its guest in
===
    /// Says, once on this processor, that the guest's guest reached `l2`,
    /// which the guest's five-level tables may well translate and no composed
    /// table can hold: the fault the guest is handed for it is this
    /// hypervisor's limit rather than anything in the guest's tables, and a
    /// guest that finds its own tables permitting the access may go on
    /// retrying it.
    fn beyond_reach(&mut self, l2: PhysAddr) {
        if !core::mem::replace(&mut self.beyond_reach, true) {
            warn!(
                "nested: the guest's guest reached {:#x}, past the four levels composed tables \
                 hold for the guest's five-level ones; handed to the guest as a fault, and \
                 not reported again on this processor",
                l2.as_u64()
            );
        }
    }

    /// Hands the guest the nested page fault its tables owe its guest in
>>>
<<<OLD
use memory::{Access, NestedLeaf, Walked, walk_nested};
use npt::{
    Leaf, Level, Outcome,
    nested::{Chain, ComposedLeaf, Installed},
};
===
use log::warn;
use memory::{Access, NestedLeaf, Walked, walk_nested};
use npt::{
    Leaf, Level, Outcome,
    nested::{Chain, ComposedLeaf, Installed, NptFormat},
};
>>>
