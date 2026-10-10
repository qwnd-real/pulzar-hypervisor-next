def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        assert s.count(old) == 1, (p, old[:200], s.count(old))
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='').write(s)


edit('crates/npt/src/nested/layout.rs', [(
"""/// The index of the entry at `level` of a composed table on the path to `l2`,""",
"""/// Whether the guest's leaf `value` records a write through it.
pub(crate) const fn dirty(value: u64) -> bool {
    value & DIRTY != 0
}

/// The index of the entry at `level` of a composed table on the path to `l2`,""")])

edit('crates/npt/src/nested/mod.rs', [
("""    layout::{Mapping, Plan, Source, masked, plan},""",
 """    layout::{Mapping, Plan, Source, dirty, masked, plan},"""),
("""            } else if let Some(child) = self.child(value, form.level) {
                self.shadows
                    .get(child)
                    .is_some_and(|below| below.parent() == masked(entry))
            } else {""",
 """            } else if let Some(child) = self.child(value, form.level) {
                // A split's leaves are writable only while the guest's large
                // page records a write, which the parent leaves out: one
                // cleaned by a write that slipped past takes them all away,
                // so that the next write through it is the guest's to see.
                self.shadows.get(child).is_some_and(|below| {
                    below.parent() == masked(entry)
                        && (dirty(entry)
                            || below.form().is_some_and(|form| form.kind != shadow::Kind::Split))
                })
            } else {"""),
("""    #[test]
    fn a_table_written_without_pause_gives_its_tree_up_to_being_emptied_at_flushes() {""",
 """    #[test]
    fn a_split_of_a_large_page_cleaned_unseen_is_taken_away_when_settled() {
        let (_frames, machine, root) = Machine::held();
        /// What makes the guest's directory entry describe 2 MiB.
        const LARGE: u64 = 1 << 7;
        /// What records a write through it.
        const DIRTY: u64 = 1 << 6;
        let large = machine.ram + (2 << 20);
        let directory = machine.entry(TABLES[2], 0);
        directory.store(large | OPEN | LARGE | DIRTY, Ordering::SeqCst);
        let mut chain = Chain::new();
        for (table, names) in [
            (TABLES[0], Some(TABLES[1])),
            (TABLES[1], Some(TABLES[2])),
            (TABLES[2], None),
        ] {
            // SAFETY: the guest's memory is reached through the window the
            // composer was built with.
            assert!(unsafe {
                chain.push(Link {
                    page: PhysAddr::new(machine.ram + table),
                    offset: 0,
                    value: machine.entry(table, 0).load(Ordering::SeqCst),
                    table: names.map(|names| PhysAddr::new(machine.ram + names)),
                })
            });
        }
        let leaf = ComposedLeaf {
            l2: PhysAddr::new(L2),
            level: Level::Page,
            frame: PhysAddr::new(large + L2),
            access: Access::all(),
            memory: PatIndex::WRITE_BACK,
        };
        let fill = machine.composer.begin(&machine.npt, root).expect("frames");
        assert_eq!(
            machine
                .composer
                .install(&machine.npt, root, leaf, &chain, fill),
            Ok(Installed::Placed { settle: false })
        );
        assert_eq!(machine.composed(root), Some(large + L2));

        // Cleaned by a write made before watching was in force everywhere.
        directory.fetch_and(!DIRTY, Ordering::SeqCst);
        machine
            .composer
            .settle_pending(&machine.npt, |_| true)
            .expect("a barrier with nobody inside the guest");
        assert_eq!(
            machine.composed(root),
            None,
            "the split, whose leaves may be writable, goes"
        );
    }

    #[test]
    fn a_table_written_without_pause_gives_its_tree_up_to_being_emptied_at_flushes() {"""),
])
print('ok')
