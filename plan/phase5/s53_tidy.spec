<<<OLD
    let pausing = control.intercept_1.contains(Intercepts1::PAUSE);
    changed.put(
        CleanBits::INTERCEPTS,
        &mut vmcb02.pause_filter_count,
        if pausing && context.pause_filter.contains(SvmFeatures::PAUSE_FILTER) {
            control.pause_filter_count
        } else {
            0
        },
    );
    changed.put(
        CleanBits::INTERCEPTS,
        &mut vmcb02.pause_filter_threshold,
        if pausing
            && context
                .pause_filter
                .contains(SvmFeatures::PAUSE_FILTER_THRESHOLD)
        {
            control.pause_filter_threshold
        } else {
            0
        },
    );
    composed.route
===
    let pausing = control.intercept_1.contains(Intercepts1::PAUSE);
    let filter = |feature, value| {
        if pausing && context.pause_filter.contains(feature) {
            value
        } else {
            0
        }
    };
    changed.put(
        CleanBits::INTERCEPTS,
        &mut vmcb02.pause_filter_count,
        filter(SvmFeatures::PAUSE_FILTER, control.pause_filter_count),
    );
    changed.put(
        CleanBits::INTERCEPTS,
        &mut vmcb02.pause_filter_threshold,
        filter(
            SvmFeatures::PAUSE_FILTER_THRESHOLD,
            control.pause_filter_threshold,
        ),
    );
    composed.route
>>>
