<<<OLD
    /// Whether the guest is told it may control them.
    pub tlbsync: bool,
===
    /// Whether the guest is told it may control them.
    pub tlbsync: bool,
    /// Whether the guest is told its guests' spins may be filtered.
    pub pause_filter: bool,
    /// Whether it is told the filter takes a cycle threshold as well.
    pub pause_threshold: bool,
>>>
<<<OLD
/// The intercepts the guest's guest runs with and how its exits are routed,
/// both composed from what the guest asked for, and the timestamp offset,
/// which shares their group.
fn intercepts(
===
/// The intercepts the guest's guest runs with and how its exits are routed,
/// both composed from what the guest asked for, and the timestamp offset and
/// the spin filter, which share their group.
///
/// The filter is the guest's own, run by the processor on its guest's block as
/// it would run it on the guest's: its count and threshold where the guest
/// intercepts `PAUSE` and was told of each, and neither otherwise — without
/// the intercept the processor reads neither, and without the feature the
/// guest's machine would have ignored the field.
fn intercepts(
>>>
<<<OLD
        context.tsc_offset.wrapping_add(control.tsc_offset),
    );
    composed.route
}
===
        context.tsc_offset.wrapping_add(control.tsc_offset),
    );
    let pausing = control.intercept_1.contains(Intercepts1::PAUSE);
    changed.put(
        CleanBits::INTERCEPTS,
        &mut vmcb02.pause_filter_count,
        if pausing && context.pause_filter {
            control.pause_filter_count
        } else {
            0
        },
    );
    changed.put(
        CleanBits::INTERCEPTS,
        &mut vmcb02.pause_filter_threshold,
        if pausing && context.pause_threshold {
            control.pause_filter_threshold
        } else {
            0
        },
    );
    composed.route
}
>>>
<<<OLD
    control::{InterruptControl, NestedPagingControl},
    intercept::{ErapControl, TlbControl},
};
===
    control::{InterruptControl, NestedPagingControl},
    intercept::{ErapControl, Intercepts1, TlbControl},
};
>>>
<<<OLD
        invlpgb: true,
        tlbsync: false,
        clear_rap: true,
===
        invlpgb: true,
        tlbsync: false,
        pause_filter: true,
        pause_threshold: true,
        clear_rap: true,
>>>
<<<OLD
    #[test]
    fn the_predictor_is_left_alone_where_it_cannot_be_emptied() {
===
    #[test]
    fn the_spin_filter_is_carried_where_it_is_asked_for_and_was_told_of() {
        let mut from = guest();
        from.control.pause_filter_count = 100;
        from.control.pause_filter_threshold = 40;
        let mut vmcb02 = Vmcb::zeroed();
        merge(&mut vmcb02, &from.control, &from.save, &CONTEXT);
        assert_eq!(
            (
                vmcb02.control.pause_filter_count,
                vmcb02.control.pause_filter_threshold
            ),
            (0, 0),
            "nothing is filtered where PAUSE is not intercepted"
        );

        from.control.intercept_1 |= Intercepts1::PAUSE;
        let merged = merge(&mut vmcb02, &from.control, &from.save, &CONTEXT);
        assert!(vmcb02.control.intercept_1.contains(Intercepts1::PAUSE));
        assert_eq!(
            (
                vmcb02.control.pause_filter_count,
                vmcb02.control.pause_filter_threshold
            ),
            (100, 40)
        );
        assert!(merged.soiled.contains(CleanBits::INTERCEPTS));

        let context = Context {
            pause_threshold: false,
            ..CONTEXT
        };
        merge(&mut vmcb02, &from.control, &from.save, &context);
        assert_eq!(
            (
                vmcb02.control.pause_filter_count,
                vmcb02.control.pause_filter_threshold
            ),
            (100, 0),
            "a threshold the guest was not told of is ignored"
        );
        let context = Context {
            pause_filter: false,
            pause_threshold: false,
            ..CONTEXT
        };
        merge(&mut vmcb02, &from.control, &from.save, &context);
        assert_eq!(
            (
                vmcb02.control.pause_filter_count,
                vmcb02.control.pause_filter_threshold
            ),
            (0, 0),
            "and so is a filter"
        );
    }

    #[test]
    fn the_predictor_is_left_alone_where_it_cannot_be_emptied() {
>>>
