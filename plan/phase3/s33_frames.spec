    /// The list belonging to the processor asking.
    ///
    /// Indexed rather than searched, and indexed without a fallback: the array
    /// is as long as the roster and a processor's index is its position in that
    /// roster, so a position is always a list.
    fn mine(&self) -> &List {
        &self.lists[self.here()]
    }

    /// Which list that is.
    fn here(&self) -> usize {
        if self.lists.len() == 1 {
            // One list is every list, so there is nothing to ask — and asking
            // would read a `GS` base that a processor which has not attached
            // does not have. A cache this size is either a machine with one
            // processor or one whose roster was not taken before these tables
            // were built.
            return 0;
        }
        // SAFETY: a cache with a list per processor was sized by a roster,
        // which is taken before any processor attaches and long before any of
        // them enters a guest — and every path that fills a table is either a
        // guest's exit or the bring-up of the processor doing it, both of which
        // are past its own attach. So this processor's `GS` base points at its
        // own block.
        unsafe { cpu::current() }.index().get()
    }
}
@@@@
    /// The list belonging to the processor asking.
    ///
    /// Indexed rather than searched, and indexed without a fallback: the array
    /// is as long as the roster and a processor's index is its position in that
    /// roster, so a position is always a list.
    fn mine(&self) -> &List {
        &self.lists[here(self.lists.len())]
    }
}

/// Which of `shares` things kept one per processor is the calling processor's.
///
/// One share is every share, so there is nothing to ask — and asking would
/// read a `GS` base that a processor which has not attached does not have. A
/// set this size is either a machine with one processor or one whose roster
/// was not taken before the set was built.
pub(crate) fn here(shares: usize) -> usize {
    if shares == 1 {
        return 0;
    }
    // SAFETY: a set with a share per processor was sized by a roster, which is
    // taken before any processor attaches and long before any of them enters a
    // guest — and every path that reaches a share is either a guest's exit or
    // the bring-up of the processor doing it, both of which are past its own
    // attach. So this processor's `GS` base points at its own block.
    unsafe { cpu::current() }.index().get()
}
@@@@
#[derive(Debug)]
#[repr(align(64))]
struct List {
@@@@
#[derive(Debug)]
#[repr(align(64))]
pub(crate) struct List {
@@@@
    /// A list holding nothing.
    fn new() -> Self {
@@@@
    /// A list holding nothing.
    pub(crate) fn new() -> Self {
@@@@
    fn take(&self) -> Option<PhysAddr> {
@@@@
    pub(crate) fn take(&self) -> Option<PhysAddr> {
@@@@
    fn give(&self, frame: PhysAddr) -> bool {
@@@@
    pub(crate) fn give(&self, frame: PhysAddr) -> bool {
@@@@
    fn held(&self) -> usize {
@@@@
    pub(crate) fn held(&self) -> usize {
