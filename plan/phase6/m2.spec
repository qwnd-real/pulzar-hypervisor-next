<<<OLD
    use super::{
        Chain, ComposedLeaf, Composer, FLOOD, Installed, Link, NptFormat, RootKey, RootRef,
        Shadowed, WARM,
    };
===
    use super::{
        Chain, ComposedLeaf, Composer, FLOOD, Held, Installed, Link, NptFormat, RootKey, RootRef,
        Shadowed, WARM,
    };
>>>
<<<OLD
    #[test]
    fn the_tracker_finds_every_page_after_others_have_left() {
===
    #[test]
    fn a_page_held_for_its_contents_is_watched_until_let_go_and_its_writes_counted() {
        let (mut frames, machine) = Machine::new();
        let (npt, composer) = (&machine.npt, &machine.composer);
        let page = PhysAddr::new(machine.ram + 16 * PAGE);
        let write = NestedPageFault::new().with_write(true);

        npt.frames.stock(&mut frames);
        assert_eq!(composer.hold(npt, page), Some(Held::Pending));
        assert_eq!(npt.fault(page, write), Ok(Outcome::Tracked { page }));
        composer
            .settle_pending(npt, |_| true)
            .expect("a barrier with nobody else running");
        assert_eq!(
            composer.hold(npt, page),
            Some(Held::Everywhere),
            "held again, once watching is in force everywhere"
        );

        let before = composer.rewritten();
        let _ = composer.written(npt, page, 0..8);
        assert_eq!(composer.rewritten(), before + 1, "a write is counted");

        composer.unhold(npt, page);
        assert_eq!(
            npt.fault(page, write),
            Ok(Outcome::Tracked { page }),
            "watched while anything holds it"
        );
        composer.unhold(npt, page);
        assert!(!npt.watching(page), "and given back once nothing does");
        let _ = composer.written(npt, page, 0..8);
        assert_eq!(
            composer.rewritten(),
            before + 1,
            "the writes of a page nothing holds are not counted"
        );
    }

    #[test]
    fn a_held_page_given_up_on_is_given_back_and_its_holders_told() {
        let (mut frames, machine) = Machine::new();
        let (npt, composer) = (&machine.npt, &machine.composer);
        let page = PhysAddr::new(machine.ram + 16 * PAGE);

        npt.frames.stock(&mut frames);
        assert_eq!(composer.hold(npt, page), Some(Held::Pending));
        let before = composer.rewritten();
        composer.forsake(npt, page);
        assert!(
            !npt.watching(page),
            "its writes are given back however many hold it"
        );
        assert_eq!(composer.rewritten(), before + 1, "and its holders are told");
        assert_eq!(composer.pending(), 0, "nothing is pending for it any more");

        npt.frames.stock(&mut frames);
        assert_eq!(
            composer.hold(npt, page),
            Some(Held::Pending),
            "the next hold watches it again"
        );
        composer.unhold(npt, page);
        composer.unhold(npt, page);
        assert!(!npt.watching(page));
        assert_eq!(composer.pending(), 0);
    }

    #[test]
    fn the_tracker_finds_every_page_after_others_have_left() {
>>>
