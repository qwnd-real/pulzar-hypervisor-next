def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        assert s.count(old) == 1, (p, old[:200], s.count(old))
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='').write(s)


def cut(p, start, end):
    """Removes from the line containing `start` up to (not including) `end`."""
    s = open(p, encoding='utf-8').read()
    i = s.index(start)
    j = s.index(end, i)
    s = s[:i] + s[j:]
    open(p, 'w', encoding='utf-8', newline='').write(s)


edit('crates/nested/src/lib.rs', [
("""pub mod merge;
pub mod npf;
pub mod permissions;""", """pub mod merge;
pub mod permissions;"""),
("""//! - [`npf`] answers the nested page faults of a guest's guest the guest runs
//!   with nested paging of its own.
""", ""),
("""    /// The counts of the guest's guests' exits on this processor.
    census: NestedCensus,
    /// What this processor found to be ordinary memory of the guest's while
    /// walking the nested tables the guest keeps for its guests.
    remembered: Remembered,
}""", """    /// The counts of the guest's guests' exits on this processor.
    census: NestedCensus,
}"""),
("""            census: NestedCensus::new(),
            remembered: Remembered::new(),
        })""", """            census: NestedCensus::new(),
        })"""),
("""use memory::{MemoryError, NestedTables, Remembered};""", """use memory::{MemoryError, NestedTables};"""),
])

edit('crates/nested/src/events.rs', [
("""    pub(crate) fn synthesize(""", """    fn synthesize("""),
("""    pub(crate) fn undelivered(&mut self, vcpu: &mut Vcpu, slot: AuxiliarySlot) -> Event {""",
 """    fn undelivered(&mut self, vcpu: &mut Vcpu, slot: AuxiliarySlot) -> Event {"""),
])

cut('crates/partition/src/lib.rs',
    """    /// Whether the tree `root` already lets the access `cause` describes
    /// reach the guest's guest's physical address `l2`.""",
    """    /// The address a block names the tree `root` by, or `None` for a""")
edit('crates/partition/src/lib.rs', [
("""use npt::{
    Answered, Change, Exposure, Leaf, Npt, NptError, Outcome, RegionTag,
    nested::{Chain, ComposedLeaf, Composer, Fill, Installed, RootKey, RootRef, Shadowed},
};""", """use npt::{
    Answered, Change, Exposure, Npt, NptError, Outcome, RegionTag,
    nested::{Composer, RootKey, RootRef, Shadowed},
};"""),
])

s = open('crates/exits/src/inner.rs', encoding='utf-8').read()
i = s.index("        Answer::PageFault if running.is_some() => {")
j = s.index("        Answer::PageFault => npf::exit(vcpu, partition, None, &mut raised),")
s = s[:i] + s[j:]
s = s.replace("""    npf::Faulted,
""", "", 1)
open('crates/exits/src/inner.rs', 'w', encoding='utf-8', newline='').write(s)

cut('crates/exits/src/npf.rs',
    """/// Answers a nested page fault of a guest's guest the guest runs with nested
/// paging of its own, at an address the guest's tables `running` send to a""",
    """/// Lets the guest's write to a page whose writes are watched through, by""")
print('ok')
