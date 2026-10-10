def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        assert s.count(old) == 1, (p, old[:200], s.count(old))
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='').write(s)


edit('crates/npt/src/nested/mod.rs', [
("""    /// How many of the guest's pages are pending: watched only on the
    /// processors that entered the guest since watching began.""", """    /// Stops relying on the guest's page `page` being watched: every tree
    /// composed from it is emptied now and at every flush point from here on,
    /// and once nothing composed from it is left the page's writes are given
    /// back.
    ///
    /// What a write to the page that cannot be reported is answered with: one
    /// the guest makes in a way nothing can perform for it, or one its guest
    /// makes through a leaf the guest gave it onto a page of its own tables.
    /// The trees composed from the page stop counting on being told, and fall
    /// back on what a translation buffer owes the guest: nothing it edited
    /// survives its next flush point. A tree's root shadowing the page, which
    /// emptying leaves where it is, lets go of the page now and is registered
    /// again at the flush point that clears the mode; every other table
    /// composed from it goes with the emptying.
    pub fn forsake(&self, npt: &Npt, page: PhysAddr) {
        {
            let mut tracker = self.tracker.lock();
            for shadow in tracker.shadows(&self.shadows, page) {
                if let Some(tree) = self
                    .shadows
                    .get(shadow.table)
                    .and_then(shadow::Record::form)
                    .and_then(|form| self.roots.get(RootRef(form.root)))
                {
                    tree.flush_on_flush(true);
                    self.empty(tree);
                }
            }
            while let Some(root) = tracker.shadows(&self.shadows, page).find(|shadow| {
                self.shadows
                    .get(shadow.table)
                    .and_then(shadow::Record::form)
                    .is_some_and(|form| form.kind == shadow::Kind::Root)
            }) {
                tracker.unregister(&self.shadows, npt, page, root);
            }
            self.pending.store(tracker.pending(), Ordering::Relaxed);
        }
        self.retire(npt);
    }

    /// How many of the guest's pages are pending: watched only on the
    /// processors that entered the guest since watching began."""),
("""    #[test]
    fn a_barrier_for_what_an_address_means_empties_every_tree_built_before_it() {""", """    #[test]
    fn a_page_given_up_on_is_no_longer_watched_and_its_trees_are_flushed() {
        let (_frames, machine, root) = Machine::held();
        let (npt, composer) = (&machine.npt, &machine.composer);
        machine.describe(root);
        let write = NestedPageFault::new().with_write(true);
        for table in [TABLES[0], TABLES[3]] {
            let page = PhysAddr::new(machine.ram + table);
            composer.forsake(npt, page);
            let record = composer.roots.get(root).expect("a root");
            assert!(record.flushed(), "the tree is emptied at flush points");
            assert_eq!(machine.composed(root), None, "and emptied now");
            assert_eq!(
                npt.fault(page, write),
                Ok(Outcome::Filled),
                "and the guest's table at {table:#x} is no longer watched"
            );
            machine.describe(root);
            assert!(machine.composed(root).is_some(), "though described still");
        }
        assert!(composer.flush(npt, root), "a flush point empties the tree");
        machine.describe(root);
        let page = PhysAddr::new(machine.ram + TABLES[0]);
        assert_eq!(
            npt.fault(page, write),
            Ok(Outcome::Tracked { page }),
            "and from there on the root's page is watched again"
        );
    }

    #[test]
    fn a_barrier_for_what_an_address_means_empties_every_tree_built_before_it() {"""),
])
print('ok')
