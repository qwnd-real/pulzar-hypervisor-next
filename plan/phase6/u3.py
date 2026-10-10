exec(open('.tmp/phase6/lib_edit.py').read())

M = 'crates/npt/src/nested/mod.rs'
edit(M, [(
"""    fn a_table_written_without_pause_gives_its_tree_up_to_being_emptied_at_flushes() {
        let (_frames, machine, root) = Machine::held();
        machine.describe(root);
        for write in 1..=FLOOD {
            assert!(
                !machine.write(TABLES[3], 9, TARGETS[0]).flooded,
                "write {write}"
            );
        }
        assert!(machine.write(TABLES[3], 9, TARGETS[0]).flooded);
        assert_eq!(machine.composed(root), None, "the tree is emptied");
        let record = machine.composer.roots.get(root).expect("a root");
        assert!(record.flushed());

        assert!(
            machine.composer.flush(&machine.npt, root),
            "a flush point empties it"
        );
        assert!(!record.flushed(), "and starts watching again");
        assert!(!machine.composer.flush(&machine.npt, root));
    }""",
"""    fn a_table_written_without_pause_is_unsynced_and_compared_at_flush_points() {
        let (_frames, machine, root) = Machine::held();
        let (npt, composer) = (&machine.npt, &machine.composer);
        let table = PhysAddr::new(machine.ram + TABLES[3]);
        let follows =
            |shadowed: Shadowed| shadowed.leaf.frame.as_u64() == shadowed.entry & !0xFFF;
        machine.describe(root);
        for write in 1..=FLOOD {
            assert!(
                !machine.write(TABLES[3], 9, TARGETS[0]).flooded,
                "write {write}"
            );
        }
        assert!(machine.write(TABLES[3], 9, TARGETS[0]).flooded);
        assert!(!npt.watching(table), "its writes are given back");
        let record = composer.roots.get(root).expect("a root");
        assert!(!record.flushed(), "and its tree goes on being watched");
        assert_eq!(
            machine.composed(root),
            Some(machine.ram + TARGETS[0]),
            "and keeps what it holds"
        );

        // A write nothing reports, which the next flush point catches.
        machine.put(TABLES[3], 5, TARGETS[1]);
        composer.sync(npt, follows);
        assert_eq!(machine.composed(root), None, "what it made stale is gone");
        assert!(!npt.watching(table), "and a page that changed stays unsynced");

        composer.sync(npt, follows);
        assert!(npt.watching(table), "one found unchanged is watched again");
        assert_eq!(
            composer.unsynced.load(Ordering::Relaxed),
            0,
            "and is no longer unsynced"
        );
        assert!(
            composer.pending() > 0,
            "from now, which a barrier is owed for"
        );
    }

    #[test]
    fn a_page_is_unsynced_only_where_it_has_no_holder_and_there_is_room() {
        let (mut frames, machine) = Machine::new();
        let (npt, shadows) = (&machine.npt, &machine.composer.shadows);
        let mut tracker =
            super::Tracker::create(&mut frames, machine.window, 16, 4, 1).expect("a tracker");
        let page = |at: u64| PhysAddr::new(machine.ram + (16 + at) * PAGE);
        for at in 0..2 {
            npt.frames.stock(&mut frames);
            tracker
                .register(
                    shadows,
                    npt,
                    page(at),
                    super::Shadow {
                        table: u32::try_from(at).expect("a small index"),
                        which: 0,
                    },
                    super::Mapping::WHOLE,
                )
                .expect("room");
        }
        npt.frames.stock(&mut frames);
        tracker.hold(npt, page(1)).expect("room");
        assert!(!tracker.unsync(npt, page(1)), "a held page stays watched");
        assert!(tracker.unsync(npt, page(0)));
        assert!(!npt.watching(page(0)));
        assert_eq!(tracker.pending(), 1, "only the held page is pending now");
        tracker.unhold(npt, page(1));
        assert!(
            !tracker.unsync(npt, page(1)),
            "and no page is unsynced past the list's room"
        );
        assert_eq!(tracker.unsynced(0), Some(page(0)));
    }""")])
