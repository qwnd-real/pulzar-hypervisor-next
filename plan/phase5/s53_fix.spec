<<<OLD
    /// Whether the guest is told its guests' spins may be filtered.
    pub pause_filter: bool,
    /// Whether it is told the filter takes a cycle threshold as well.
    pub pause_threshold: bool,
===
    /// What of the spin filter the guest is told of: the filter, its cycle
    /// threshold, both or neither.
    pub pause_filter: SvmFeatures,
>>>
<<<OLD
        if pausing && context.pause_filter {
===
        if pausing && context.pause_filter.contains(SvmFeatures::PAUSE_FILTER) {
>>>
<<<OLD
        if pausing && context.pause_threshold {
===
        if pausing
            && context
                .pause_filter
                .contains(SvmFeatures::PAUSE_FILTER_THRESHOLD)
        {
>>>
<<<OLD
use svm::{
    CleanBits, ControlArea, InterruptState, SaveArea, Segment, Vmcb,
===
use processor::SvmFeatures;
use svm::{
    CleanBits, ControlArea, InterruptState, SaveArea, Segment, Vmcb,
>>>
<<<OLD
        pause_filter: true,
        pause_threshold: true,
        clear_rap: true,
===
        pause_filter: SvmFeatures::PAUSE_FILTER.union(SvmFeatures::PAUSE_FILTER_THRESHOLD),
        clear_rap: true,
>>>
<<<OLD
        let context = Context {
            pause_threshold: false,
            ..CONTEXT
        };
===
        let context = Context {
            pause_filter: SvmFeatures::PAUSE_FILTER,
            ..CONTEXT
        };
>>>
<<<OLD
        let context = Context {
            pause_filter: false,
            pause_threshold: false,
            ..CONTEXT
        };
===
        let context = Context {
            pause_filter: SvmFeatures::PAUSE_FILTER_THRESHOLD,
            ..CONTEXT
        };
>>>
<<<OLD
            (0, 0),
            "and so is a filter"
===
            (0, 0),
            "and so is a filter, whose threshold has nothing to apply to"
>>>
<<<OLD
    use descriptors::Vector;
    use svm::{
===
    use descriptors::Vector;
    use processor::SvmFeatures;
    use svm::{
>>>
