    #[test]
    fn a_description_racing_a_write_never_leaves_a_stale_leaf() {
@@@@
    #[test]
    fn a_description_overtaken_by_a_barrier_or_an_emptying_is_taken_back() {
        let (_frames, machine, root) = Machine::held();
        let record = machine.composer.roots.get(root).expect("a root");
        let fill = machine.composer.begin(&machine.npt, root).expect("frames");
        let chain = machine.chain();
        machine
            .npt
            .barrier(crate::Change::Tightened {
                first: PhysAddr::new(machine.ram),
                bytes: PAGE,
            })
            .expect("a barrier");
        assert_eq!(
            machine.composer.install(
                &machine.npt,
                root,
                Machine::leaf(&chain),
                &chain,
                fill
            ),
            Ok(Installed::Raced),
            "what these tables said when the description began may no longer be so"
        );
        assert_eq!(machine.composed(root), None);

        let fill = machine.composer.begin(&machine.npt, root).expect("frames");
        machine.composer.empty(record);
        assert_eq!(
            machine.composer.install(
                &machine.npt,
                root,
                Machine::leaf(&chain),
                &chain,
                fill
            ),
            Ok(Installed::Raced),
            "and a tree emptied meanwhile stays empty of what was derived before"
        );
        assert_eq!(machine.composed(root), None);
    }

    #[test]
    fn a_description_racing_a_write_never_leaves_a_stale_leaf() {
