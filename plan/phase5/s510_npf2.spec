<<<OLD
    /// Says, once on this processor, that the guest's guest reached `l2`,
    /// which the guest's five-level tables may well translate and no composed
    /// table can hold: the fault the guest is handed for it is this
    /// hypervisor's limit rather than anything in the guest's tables, and a
    /// guest that finds its own tables permitting the access may go on
    /// retrying it.
    fn beyond_reach(&mut self, l2: PhysAddr) {
        if !core::mem::replace(&mut self.beyond_reach, true) {
            warn!(
===
    /// Counts the guest's guest reaching `l2`, which the guest's five-level
    /// tables may well translate and no composed table can hold, and says so
    /// the first time on this processor: the fault the guest is handed for it
    /// is this hypervisor's limit rather than anything in the guest's tables,
    /// and a guest that finds its own tables permitting the access may go on
    /// retrying it.
    fn beyond_reach(&mut self, l2: PhysAddr) {
        if self.census.beyond_reach() {
            warn!(
>>>
