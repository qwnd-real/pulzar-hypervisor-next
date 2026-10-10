                meet.wait();
                if let Some(frame) = machine.composed(root) {
                    assert_eq!(
                        frame,
                        machine.ram + TARGETS[round % 2],
                        "round {round}: a composed leaf survived the write it was derived \
                         from before"
                    );
                }
            }
        });
    }
@@@@
                meet.wait();
                // Recorded rather than asserted here, which would leave the other
                // thread waiting at the next meeting for ever.
                if stale.is_none()
                    && machine
                        .composed(root)
                        .is_some_and(|frame| frame != machine.ram + TARGETS[round % 2])
                {
                    stale = Some(round);
                }
            }
        });
        assert_eq!(
            stale, None,
            "a composed leaf survived the write it was derived from before"
        );
    }
@@@@
        let meet = Barrier::new(2);

        std::thread::scope(|scope| {
@@@@
        let meet = Barrier::new(2);
        let mut stale = None;

        std::thread::scope(|scope| {
