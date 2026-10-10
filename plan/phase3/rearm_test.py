p = 'crates/npt/src/nested/mod.rs'
s = open(p, encoding='utf-8').read()


def rep(old, new):
    global s
    assert s.count(old) == 1, (old[:200], s.count(old))
    s = s.replace(old, new)


rep("""    #[test]
    fn the_tracker_finds_every_page_after_others_have_left() {""", """    #[test]
    fn a_page_these_tables_stopped_watching_is_watched_again_by_its_next_table() {
        let (mut frames, machine) = Machine::new();
        let npt = &machine.npt;
        let shadows = &machine.composer.shadows;
        let mut tracker =
            super::Tracker::create(&mut frames, machine.window, 16, 4).expect("a tracker");
        let page = PhysAddr::new(machine.ram + 16 * PAGE);
        let register = |tracker: &mut super::Tracker, frames: &mut Frames, table: u32| {
            npt.frames.stock(frames);
            tracker
                .register(
                    shadows,
                    npt,
                    page,
                    super::Shadow { table, which: 0 },
                    super::Mapping::WHOLE,
                )
                .expect("room");
        };
        let write = NestedPageFault::new().with_write(true);

        register(&mut tracker, &mut frames, 0);
        assert_eq!(tracker.settle(), 1);
        tracker.settled();
        assert_eq!(npt.fault(page, write), Ok(Outcome::Tracked { page }));

        // The page stops being the guest's memory for a while, and comes back
        // described as it was before anything watched it.
        let (_, change) = npt
            .protect(&mut frames, page, PAGE, crate::Trap::Everything)
            .expect("a region");
        npt.barrier(change).expect("a barrier");
        let change = npt.release(page, PAGE).expect("the region");
        npt.barrier(change).expect("nothing owed");
        assert!(!npt.watching(page));

        register(&mut tracker, &mut frames, 1);
        assert_eq!(
            npt.fault(page, write),
            Ok(Outcome::Tracked { page }),
            "the next table registered for it watches it again"
        );
        assert_eq!(
            (tracker.pending(), tracker.settle()),
            (1, 1),
            "from now, which the barrier passed before is not for"
        );
    }

    #[test]
    fn the_tracker_finds_every_page_after_others_have_left() {""")
open(p, 'w', encoding='utf-8', newline='').write(s)
print('ok')
