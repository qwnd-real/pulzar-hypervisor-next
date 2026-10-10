def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        assert s.count(old) == 1, (p, old[:200], s.count(old))
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='').write(s)


edit('crates/partition/src/lib.rs', [
("""use memory::{Linear, Physical};""", """use memory::{Composed, Linear, NestedTables, Physical, Viewed};"""),
("""use npt::{
    Answered, Change, Exposure, Npt, NptError, Outcome, RegionTag,
    nested::{Composer, RootKey, RootRef, Shadowed},
};""", """use npt::{
    Answered, Change, Exposure, Leaf, Npt, NptError, Outcome, RegionTag,
    nested::{Chain, ComposedLeaf, Composer, Fill, Installed, RootKey, RootRef, Shadowed},
};"""),
("""    /// Performs the instruction behind an access to a region this hypervisor
    /// answers for.
    ///
    /// `tag` is the region the access is in, which the caller has from the
    /// fault or from [`Partition::region`]. Nothing is decoded until
    /// something is known to answer for it: a region that is described as
    /// this hypervisor's with no device registered is a state the two
    /// decisions being independent allows, and decoding an instruction to
    /// dispatch into nothing would report the wrong thing about it.
    ///
    /// # Errors
    ///
    /// [`EmulateError::NoDevice`] if nothing answers for that region, or
    /// whatever performing the instruction reports.
    pub fn dispatch(
        &self,
        vcpu: &mut Vcpu,
        tag: RegionTag,
        gpa: PhysAddr,
        cause: NestedPageFault,
    ) -> Result<Performed, EmulateError> {
        let devices = self.devices.read();
        if !devices.answers(tag) {
            return Err(EmulateError::NoDevice {
                region: tag.number(),
            });
        }
        let addressing = Addressing::from_vcpu(vcpu);
        let physical = Physical::new(&self.npt, self.npt.window());
        devices.dispatch(vcpu, Linear::new(physical, addressing), gpa, cause)
    }""", """    /// Performs the instruction behind an access to a region this hypervisor
    /// answers for.
    ///
    /// `tag` is the region the access is in, which the caller has from the
    /// fault or from [`Partition::region`]. Nothing is decoded until
    /// something is known to answer for it: a region that is described as
    /// this hypervisor's with no device registered is a state the two
    /// decisions being independent allows, and decoding an instruction to
    /// dispatch into nothing would report the wrong thing about it.
    ///
    /// The instruction is the running guest's, and `gpa` an address of what
    /// it calls physical: the guest's own, or where `nested` names the
    /// guest's tables for a guest of its own that is running, that guest's —
    /// whose instruction is decoded and performed through those tables, and
    /// whose access reaches the device where the guest's tables send it.
    ///
    /// # Errors
    ///
    /// [`EmulateError::NoDevice`] if nothing answers for that region, or
    /// whatever performing the instruction reports.
    pub fn dispatch(
        &self,
        vcpu: &mut Vcpu,
        tag: RegionTag,
        gpa: PhysAddr,
        cause: NestedPageFault,
        nested: Option<NestedTables>,
    ) -> Result<Performed, EmulateError> {
        let devices = self.devices.read();
        if !devices.answers(tag) {
            return Err(EmulateError::NoDevice {
                region: tag.number(),
            });
        }
        let addressing = Addressing::from_vcpu(vcpu);
        let running = self.running(nested);
        devices.dispatch(vcpu, Linear::new(running, addressing), gpa, cause)
    }"""),
("""    /// Borrows this guest's memory as physical, the way the hardware behind a
    /// device sees it.""", """    /// Borrows the memory of whichever guest is running, translated the way
    /// that guest translates: the guest's own, or where `nested` names the
    /// guest's tables for a guest of its own that is running, that guest's
    /// through them.
    ///
    /// What decoding an instruction of the guest that exited needs, at either
    /// level, with the same per-entry coherence as [`Partition::with_memory`].
    pub fn with_running_memory<T>(
        &self,
        nested: Option<NestedTables>,
        addressing: Addressing,
        use_memory: impl for<'a> FnOnce(Linear<'a, Viewed<'a>>) -> T,
    ) -> T {
        use_memory(Linear::new(self.running(nested), addressing))
    }

    /// The physical memory of whichever guest is running, as `nested` says.
    fn running(&self, nested: Option<NestedTables>) -> Viewed<'_> {
        let physical = Physical::new(&self.npt, self.npt.window());
        match nested {
            Some(tables) => Viewed::Nested(Composed::new(physical, tables)),
            None => Viewed::Own(physical),
        }
    }

    /// Borrows this guest's memory as physical, the way the hardware behind a
    /// device sees it."""),
("""    /// Lets go of a tree a slot held.
    pub fn release(&self, root: RootRef) {
        self.composer.release(self.npt, root);
    }""", """    /// Lets go of a tree a slot held.
    pub fn release(&self, root: RootRef) {
        self.composer.release(self.npt, root);
    }

    /// Whether the tree `root` already lets the access `cause` describes
    /// reach the guest's guest's physical address `l2`.
    #[must_use]
    pub fn satisfies(&self, root: RootRef, l2: PhysAddr, cause: NestedPageFault) -> bool {
        self.composer.satisfies(root, l2, cause)
    }

    /// Starts describing an address of the guest's guest under `root`, before
    /// the guest's tables are walked for it.
    ///
    /// # Errors
    ///
    /// [`PartitionError::Npt`] if this processor cannot be given the frames a
    /// description can take, even once frames have been reclaimed.
    pub fn begin(&self, root: RootRef) -> Result<Fill, PartitionError> {
        Ok(self.composer.begin(self.npt, root)?)
    }

    /// Installs `leaf` in the tree `root`, derived from the guest's entries
    /// `chain` in a description that began as `fill`.
    ///
    /// # Errors
    ///
    /// [`PartitionError::Npt`] if `chain` and `leaf` are not what a walk of
    /// the tree's tables and a leaf a composed table can hold are, or a table
    /// could not be reached.
    pub fn install(
        &self,
        root: RootRef,
        leaf: ComposedLeaf,
        chain: &Chain,
        fill: Fill,
    ) -> Result<Installed, PartitionError> {
        Ok(self.composer.install(self.npt, root, leaf, chain, fill)?)
    }

    /// The leaf the guest's own tables describe the region `gpa` is in with,
    /// or `None` where nothing describes it yet.
    ///
    /// # Errors
    ///
    /// [`PartitionError::Npt`] if the tables could not be walked.
    pub fn leaf(&self, gpa: PhysAddr) -> Result<Option<Leaf>, PartitionError> {
        Ok(self.npt.leaf(gpa)?)
    }

    /// Stops relying on the guest's page `page` being watched: every tree
    /// composed from it is emptied now and at every flush point from here
    /// on, and its writes are given back once nothing composed from it is
    /// left.
    pub fn forsake(&self, page: PhysAddr) {
        self.composer.forsake(self.npt, page);
    }"""),
])

edit('crates/exits/src/npf.rs', [
("""    match partition.dispatch(vcpu, tag, gpa, cause) {""", """    match partition.dispatch(vcpu, tag, gpa, cause, None) {"""),
])
print('ok')
