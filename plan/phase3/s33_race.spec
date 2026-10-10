        std::thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..ROUNDS {
                    meet.wait();
                    for _ in 0..4 {
                        let fill = machine.composer.begin(&machine.npt, root).expect("frames");
                        let chain = machine.chain();
                        machine
                            .composer
                            .install(&machine.npt, root, Machine::leaf(&chain), &chain, fill)
                            .expect("an install");
                    }
                    meet.wait();
                }
            });
            for round in 0..ROUNDS {
                meet.wait();
                machine.write(TABLES[3], 5, TARGETS[round % 2]);
                meet.wait();
@@@@
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for round in 0..ROUNDS {
                    meet.wait();
                    // One description a round, with the write landing at a
                    // different moment of it each time: before the walk,
                    // between the walk and the install, or after.
                    let fill = machine.composer.begin(&machine.npt, root).expect("frames");
                    let chain = machine.chain();
                    pause(round % SPREAD);
                    machine
                        .composer
                        .install(&machine.npt, root, Machine::leaf(&chain), &chain, fill)
                        .expect("an install");
                    meet.wait();
                }
            });
            for round in 0..ROUNDS {
                meet.wait();
                pause(round * 7 % SPREAD);
                machine.write(TABLES[3], 5, TARGETS[round % 2]);
                meet.wait();
@@@@
    /// A read of the guest's guest's final address.
@@@@
    /// How far apart, in spins, the two sides of the race are spread.
    const SPREAD: usize = 64;

    /// Waits `spins` spins.
    fn pause(spins: usize) {
        for _ in 0..spins {
            core::hint::spin_loop();
        }
    }

    /// A read of the guest's guest's final address.
