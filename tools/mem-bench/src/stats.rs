//! What a run of timed calls is summed up as.

use std::time::Duration;

/// How long a call took, in processor cycles, over a run of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Latency {
    pub(crate) calls: usize,
    pub(crate) min: u64,
    pub(crate) max: u64,
    pub(crate) mean: f64,
    pub(crate) deviation: f64,
    pub(crate) p50: u64,
    pub(crate) p90: u64,
    pub(crate) p99: u64,
    pub(crate) p999: u64,
}

impl Latency {
    /// The summary of `samples`, which are put in order, or `None` for no
    /// samples at all.
    pub(crate) fn of(samples: &mut [u64]) -> Option<Self> {
        samples.sort_unstable();
        let (&min, &max) = (samples.first()?, samples.last()?);
        let calls = samples.len();
        let count = float(calls as u64);
        let mean = samples.iter().map(|&sample| float(sample)).sum::<f64>() / count;
        let variance = samples
            .iter()
            .map(|&sample| (float(sample) - mean).powi(2))
            .sum::<f64>()
            / count;
        Some(Self {
            calls,
            min,
            max,
            mean,
            deviation: variance.sqrt(),
            p50: percentile(samples, 500),
            p90: percentile(samples, 900),
            p99: percentile(samples, 990),
            p999: percentile(samples, 999),
        })
    }
}

/// The value at or below which `per_mille` thousandths of the ordered
/// `samples` fall: the nearest-rank percentile, which is always a sample that
/// was taken.
fn percentile(ordered: &[u64], per_mille: usize) -> u64 {
    let rank = (per_mille * ordered.len()).div_ceil(1000);
    ordered[rank.clamp(1, ordered.len()) - 1]
}

/// A count as the float the report does its arithmetic in.
///
/// Counts of cycles and bytes in a run stay far below the 2^52 a float holds
/// exactly.
#[expect(
    clippy::cast_precision_loss,
    reason = "a count of cycles or bytes in one run is far below what a float holds exactly"
)]
pub(crate) const fn float(count: u64) -> f64 {
    count as f64
}

/// How fast the processor's cycle counter counts, in cycles per nanosecond.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Clock(pub(crate) f64);

impl Clock {
    /// Cycles as nanoseconds.
    pub(crate) fn nanos(self, cycles: f64) -> f64 {
        cycles / self.0
    }
}

/// Bytes moved in `elapsed`, in decimal gigabytes per second.
pub(crate) fn gigabytes_per_second(bytes: u64, elapsed: Duration) -> f64 {
    float(bytes) / elapsed.as_secs_f64() / 1e9
}

/// Bytes moved in `elapsed`, in binary gigabytes per second.
pub(crate) fn gibibytes_per_second(bytes: u64, elapsed: Duration) -> f64 {
    float(bytes) / elapsed.as_secs_f64() / f64::from(1_u32 << 30)
}

#[cfg(test)]
mod tests {
    //! The arithmetic a report stands on.

    use std::time::Duration;

    use super::{Clock, Latency, gibibytes_per_second, gigabytes_per_second, percentile};

    #[test]
    fn nothing_timed_is_no_summary() {
        assert_eq!(Latency::of(&mut []), None);
    }

    #[test]
    fn a_run_is_summed_up_in_order() {
        let mut samples: Vec<u64> = (1..=100).rev().collect();
        let latency = Latency::of(&mut samples).unwrap();
        assert_eq!((latency.calls, latency.min, latency.max), (100, 1, 100));
        assert_eq!((latency.p50, latency.p90, latency.p99), (50, 90, 99));
        assert_eq!(latency.p999, 100);
        assert!((latency.mean - 50.5).abs() < 1e-9);
        assert!((latency.deviation - 28.866).abs() < 1e-3);
    }

    #[test]
    fn one_sample_is_every_percentile() {
        let latency = Latency::of(&mut [7]).unwrap();
        assert_eq!(
            (latency.min, latency.p50, latency.p999, latency.max),
            (7, 7, 7, 7)
        );
        assert!(latency.deviation.abs() < f64::EPSILON);
        assert_eq!(percentile(&[1, 2], 0), 1);
    }

    #[test]
    fn cycles_become_nanoseconds_and_bytes_become_rates() {
        assert!((Clock(3.0).nanos(300.0) - 100.0).abs() < 1e-9);
        let second = Duration::from_secs(1);
        assert!((gigabytes_per_second(2_000_000_000, second) - 2.0).abs() < 1e-9);
        assert!((gibibytes_per_second(1 << 30, second) - 1.0).abs() < 1e-9);
    }
}
