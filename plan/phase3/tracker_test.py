p = 'crates/npt/src/nested/mod.rs'
s = open(p, encoding='utf-8').read()


def rep(old, new):
    global s
    assert s.count(old) == 1, (old[:200], s.count(old))
    s = s.replace(old, new)


rep("""    /// against the entry of the guest's that named the table; `judge` decides
    /// for every leaf.
    ///
    /// # Errors""", """    /// against the entry of the guest's that named the table; `judge` decides
    /// for every leaf, asked with the composer's locks held, and so must ask
    /// nothing of the composer itself.
    ///
    /// # Errors""")

rep("""    #[test]
    fn the_tracker_finds_every_page_after_others_have_left() {""", """    #[test]
    fn the_tracker_settles_what_it_noted_and_looks_at_every_slot_past_that() {
        let (mut frames, machine) = Machine::new();
        let shadows = &machine.composer.shadows;
        let mut tracker =
            super::Tracker::create(&mut frames, machine.window, 32, 4).expect("a tracker");
        let page = |at: u32| PhysAddr::new(machine.ram + (16 + u64::from(at)) * PAGE);
        let mut register = |tracker: &mut super::Tracker, at: u32| {
            machine.npt.frames.stock(&mut frames);
            tracker
                .register(
                    shadows,
                    &machine.npt,
                    page(at),
                    super::Shadow {
                        table: at,
                        which: 0,
                    },
                    super::Mapping::WHOLE,
                )
                .expect("room");
        };
        let settling = |tracker: &super::Tracker| {
            let mut pages = tracker.settling().collect::<std::vec::Vec<_>>();
            pages.sort();
            pages
        };

        register(&mut tracker, 0);
        register(&mut tracker, 1);
        assert_eq!(tracker.settle(), 2);
        register(&mut tracker, 2);
        assert_eq!(
            settling(&tracker),
            [page(0), page(1)],
            "a page coming in while the barrier is passed is not one it is for"
        );
        tracker.settled();
        assert_eq!(tracker.pending(), 1);

        assert_eq!(tracker.settle(), 1);
        tracker.unsettled();
        assert_eq!(
            tracker.settle(),
            1,
            "a barrier that could not be finished leaves its page for the next"
        );
        tracker.settled();
        assert_eq!(tracker.pending(), 0);
        assert_eq!(tracker.settle(), 0, "and with nothing pending, nothing");

        for at in 3..9 {
            register(&mut tracker, at);
        }
        assert_eq!(
            tracker.settle(),
            6,
            "more than the note holds, and every slot is looked at"
        );
        assert_eq!(settling(&tracker), (3..9).map(page).collect::<std::vec::Vec<_>>());
        tracker.unsettled();
        register(&mut tracker, 9);
        assert_eq!(
            tracker.settle(),
            7,
            "and looked at again where that barrier was not finished"
        );
        tracker.settled();
        assert_eq!(tracker.pending(), 0);
    }

    #[test]
    fn the_tracker_finds_every_page_after_others_have_left() {""")
open(p, 'w', encoding='utf-8', newline='').write(s)
print('ok')
