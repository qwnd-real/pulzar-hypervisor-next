            coherence: Coherence::new(&[]),
            refusals: Refusals::new(),
        }
    }
@@@@
            coherence: Coherence::new(&[]),
            refusals: Refusals::new(),
            tracking: AtomicUsize::new(0),
            tightened: AtomicU64::new(0),
        }
    }
@@@@
    #[test]
    fn a_trapped_page_has_no_translation_and_every_access_to_it_is_reported() {
@@@@
    #[test]
    fn a_watched_page_is_its_memory_for_reads_and_reports_every_write() {
        let (mut frames, window) = reserved();
        let npt = Npt::create(&mut frames, window).expect("tables over the chunk");
        let page = PhysAddr::new(RAM + LARGE + FRAME_SIZE);
        describe(&npt, &mut frames, page);

        npt.frames.stock(&mut frames);
        npt.track(page).expect("a page of the guest's memory can be watched");

        let translation = translated(&npt, page);
        assert_eq!(
            (translation.spa, translation.span),
            (page, FRAME_SIZE),
            "the page is the memory it always was, described on its own"
        );
        assert!(
            translation.writable,
            "and the guest's to write: a watched write is performed, not refused"
        );
        assert!(
            npt.tree.tracked(page).expect("the tables can be walked"),
            "while the entry the processor walks lets no write through"
        );
        for offset in [0, 8, FRAME_SIZE - 1] {
            assert_eq!(
                npt.fault(page + offset, fault(true))
                    .expect("the fault can be answered"),
                Outcome::Tracked { page },
                "a write at {offset:#x} into it is reported by the page it lands in"
            );
        }
        assert_eq!(
            npt.fault(page, walk()).expect("the fault can be answered"),
            Outcome::Tracked { page },
            "and so is a walk's write of the bit recording an access"
        );
        assert_eq!(
            npt.fault(page, fault(false))
                .expect("the fault can be answered"),
            Outcome::Filled,
            "while a read that faulted on it is a stale translation, retried"
        );
        assert_eq!(
            translated(&npt, page + FRAME_SIZE).spa,
            page + FRAME_SIZE,
            "and the page beside it is ordinary memory still"
        );
    }

    #[test]
    fn watching_is_paid_for_out_of_its_own_budget_and_giving_it_up_owes_nothing() {
        let (mut frames, window) = reserved();
        let npt = Npt::create(&mut frames, window).expect("tables over the chunk");
        let page = PhysAddr::new(RAM + LARGE);
        describe(&npt, &mut frames, page);
        let tables = npt.tree.narrowing(page).expect("the tables can be walked");
        assert!(tables > 0, "ordinary memory is described coarser than a page");

        npt.frames.stock(&mut frames);
        npt.track(page).expect("a page of the guest's memory can be watched");
        assert_eq!(npt.tracking(), tables, "the tables breaking it out are counted");
        npt.track(page).expect("watching a watched page again is allowed");
        npt.frames.stock(&mut frames);
        npt.track(page + FRAME_SIZE)
            .expect("so is watching its neighbour");
        assert_eq!(
            npt.tracking(),
            tables,
            "and neither costs anything: the 2 MiB is described a page at a time already"
        );

        assert_eq!(
            npt.untrack(page),
            Ok(Change::Loosened),
            "giving the writes back grants permission, so no barrier is owed"
        );
        assert_eq!(
            npt.untrack(page),
            Ok(Change::None),
            "and giving them back twice changes nothing the second time"
        );
        assert_eq!(
            npt.fault(page, fault(true))
                .expect("the fault can be answered"),
            Outcome::Filled,
            "after which a write is described rather than reported"
        );
        assert!(translated(&npt, page).writable);
        assert_eq!(
            npt.tracking(),
            tables,
            "the tables stay, and stay counted: they still describe the memory finely"
        );

        assert_eq!(
            npt.track(frames.chunk_base() + LARGE),
            Err(NptError::Untrackable {
                gpa: frames.chunk_base().as_u64() + LARGE,
            }),
            "the hypervisor's own memory is nothing a guest writes, and cannot be watched"
        );

        npt.tracking.store(TRACKING_BUDGET, Ordering::Relaxed);
        let elsewhere = PhysAddr::new(RAM + 2 * HUGE);
        describe(&npt, &mut frames, elsewhere);
        assert!(
            matches!(
                npt.track(elsewhere),
                Err(NptError::TrackingBudget { tables, .. }) if tables > 0
            ),
            "a page that would cost tables past the budget is refused"
        );
        assert!(
            !npt.tree.tracked(elsewhere).expect("the tables can be walked"),
            "and left as it was"
        );
        npt.frames.stock(&mut frames);
        npt.track(page)
            .expect("while one that costs nothing more is watched whatever the budget says");
    }

    #[test]
    fn a_table_holding_a_watched_page_is_not_given_back() {
        let (mut frames, window) = reserved();
        let npt = Npt::create(&mut frames, window).expect("tables over the chunk");
        let watched = PhysAddr::new(REGISTER_PAGE + 2 * FRAME_SIZE);
        describe(&npt, &mut frames, watched);
        npt.frames.stock(&mut frames);
        npt.track(watched)
            .expect("a page of the guest's memory can be watched");
        let trapped = PhysAddr::new(REGISTER_PAGE);
        npt.protect(&mut frames, trapped, FRAME_SIZE, Trap::Everything)
            .map(|(_, change)| discharge(&npt, change))
            .expect("the page beside it can be trapped");

        let change = npt
            .release(trapped, FRAME_SIZE)
            .expect("the trap can be given back");
        discharge(&npt, change);

        assert_eq!(
            npt.fault(watched, fault(true))
                .expect("the fault can be answered"),
            Outcome::Tracked { page: watched },
            "the 2 MiB stops needing to be described finely for the trap, but not for the \
             watched page in it, whose writes would otherwise stop being seen"
        );
        assert_eq!(translated(&npt, watched).span, FRAME_SIZE);
    }

    #[test]
    fn only_a_barrier_owed_for_something_taken_away_is_counted_as_one() {
        let (mut frames, window) = reserved();
        let npt = Npt::create(&mut frames, window).expect("tables over the chunk");
        assert_eq!(npt.tightened(), 0);

        discharge(&npt, Change::None);
        discharge(&npt, Change::Loosened);
        assert_eq!(
            npt.tightened(),
            0,
            "nothing a processor holds was taken away, so nothing built on it is stale"
        );

        discharge(
            &npt,
            Change::Tightened {
                first: PhysAddr::new(RAM),
                bytes: FRAME_SIZE,
            },
        );
        assert_eq!(
            npt.tightened(),
            1,
            "while a barrier owed for a tightening counts itself"
        );
        assert_eq!(
            npt.epoch(),
            1,
            "and is a barrier like any other besides"
        );
    }

    #[test]
    fn a_trapped_page_has_no_translation_and_every_access_to_it_is_reported() {
