//! The guest's counters where the processor keeps them for it: the
//! performance fields of its control block's save area.

use svm::SaveArea;

/// The save area's event select for counter `index`.
pub(crate) fn select(save: &mut SaveArea, index: usize) -> Option<&mut u64> {
    [
        &mut save.perf_ctl0,
        &mut save.perf_ctl1,
        &mut save.perf_ctl2,
        &mut save.perf_ctl3,
        &mut save.perf_ctl4,
        &mut save.perf_ctl5,
    ]
    .into_iter()
    .nth(index)
}

/// The save area's counter `index`.
pub(crate) fn counter(save: &mut SaveArea, index: usize) -> Option<&mut u64> {
    [
        &mut save.perf_ctr0,
        &mut save.perf_ctr1,
        &mut save.perf_ctr2,
        &mut save.perf_ctr3,
        &mut save.perf_ctr4,
        &mut save.perf_ctr5,
    ]
    .into_iter()
    .nth(index)
}
