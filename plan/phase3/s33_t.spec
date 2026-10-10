        let again = composer.root(npt, machine.key()).expect("a root");
        assert!(
            composer
                .roots
                .get(again)
                .is_some_and(|record| record.zaps() == 0),
            "past the trees kept, the one let go of longest ago was taken apart, and the \
             tree found for it now is new"
        );
@@@@
        let again = composer.root(npt, machine.key()).expect("a root");
        assert_eq!(
            machine.composed(again),
            None,
            "past the trees kept, the one let go of longest ago was taken apart, and the \
             tree built for it now is empty"
        );
