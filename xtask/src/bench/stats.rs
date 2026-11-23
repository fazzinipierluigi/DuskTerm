//! Summary statistics for benchmark samples.

use serde::Serialize;

/// Distribution summary of one metric.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Summary {
    pub n: usize,
    pub median: f64,
    pub p95: f64,
    pub min: f64,
    pub max: f64,
}

/// Summarizes samples, using nearest-rank for p95. Empty input yields `n == 0`.
#[must_use]
pub fn summarize(samples: &[f64]) -> Summary {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    let (Some(&min), Some(&max)) = (sorted.first(), sorted.last()) else {
        return Summary::default();
    };
    let median = if n.is_multiple_of(2) {
        f64::midpoint(sorted[n / 2 - 1], sorted[n / 2])
    } else {
        sorted[n / 2]
    };
    let rank = (n * 95).div_ceil(100).max(1);
    Summary {
        n,
        median,
        p95: sorted[rank - 1],
        min,
        max,
    }
}
