use std::time::Instant;

const CAPACITY: usize = 4096;
const FRAME_BUDGET_NS: u64 = 6_944_000;
const ENABLED_AT_BUILD: bool = option_env!("AGENTSOUL_FRAME_PROFILER").is_some();

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameSample {
    pub cpu_ns: u64,
    pub interval_ns: u64,
    pub static_repaint: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[allow(dead_code)]
pub struct FrameProfileSummary {
    pub samples: usize,
    pub cpu_p50_ns: u64,
    pub cpu_p95_ns: u64,
    pub cpu_p99_ns: u64,
    pub interval_p50_ns: u64,
    pub interval_p95_ns: u64,
    pub interval_p99_ns: u64,
    pub over_budget_percent: f64,
    pub static_repaint_count: u64,
}

/// Fixed-capacity profiler. Setting `AGENTSOUL_FRAME_PROFILER` at build time enables timing.
#[derive(Debug, Clone)]
pub struct FrameTimeProfiler {
    enabled: bool,
    samples: Option<Box<[FrameSample; CAPACITY]>>,
    cursor: usize,
    len: usize,
    last_frame: Option<Instant>,
    static_repaint_count: u64,
}

impl Default for FrameTimeProfiler {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameTimeProfiler {
    pub fn new() -> Self {
        Self {
            enabled: ENABLED_AT_BUILD,
            samples: ENABLED_AT_BUILD.then(|| {
                Box::new([FrameSample {
                    cpu_ns: 0,
                    interval_ns: 0,
                    static_repaint: false,
                }; CAPACITY])
            }),
            cursor: 0,
            len: 0,
            last_frame: None,
            static_repaint_count: 0,
        }
    }

    #[cfg(test)]
    fn with_enabled(enabled: bool) -> Self {
        let mut profiler = Self::new();
        profiler.set_enabled(enabled);
        profiler
    }

    #[allow(dead_code)]
    pub fn set_enabled(&mut self, enabled: bool) {
        if enabled && self.samples.is_none() {
            self.samples = Some(Box::new([FrameSample::default(); CAPACITY]));
        }
        self.enabled = enabled;
    }

    #[inline]
    pub fn begin_frame(&self) -> Option<Instant> {
        if self.enabled {
            Some(Instant::now())
        } else {
            None
        }
    }

    #[inline]
    pub fn end_frame(&mut self, started: Option<Instant>, static_repaint: bool) {
        let Some(started) = started.filter(|_| self.enabled) else {
            return;
        };
        let now = Instant::now();
        let cpu_ns = now.saturating_duration_since(started).as_nanos().min(u64::MAX as u128) as u64;
        let interval_ns = self
            .last_frame
            .map(|last| now.saturating_duration_since(last).as_nanos().min(u64::MAX as u128) as u64)
            .unwrap_or(0);
        self.last_frame = Some(now);
        self.push_sample(FrameSample { cpu_ns, interval_ns, static_repaint });
    }

    fn push_sample(&mut self, sample: FrameSample) {
        let Some(samples) = self.samples.as_mut().filter(|_| self.enabled) else {
            return;
        };
        if sample.static_repaint {
            self.static_repaint_count = self.static_repaint_count.saturating_add(1);
        }
        samples[self.cursor] = sample;
        self.cursor = (self.cursor + 1) % CAPACITY;
        self.len = (self.len + 1).min(CAPACITY);
    }

    /// Statistics are sorted only when explicitly requested, outside the frame update path.
    #[allow(dead_code)]
    pub fn summary(&self) -> FrameProfileSummary {
        let Some(ring) = self.samples.as_ref().filter(|_| self.enabled) else {
            return FrameProfileSummary::default();
        };
        if self.len == 0 {
            return FrameProfileSummary::default();
        }
        let samples: Vec<_> = if self.len == CAPACITY {
            (0..CAPACITY)
                .map(|offset| ring[(self.cursor + offset) % CAPACITY])
                .collect()
        } else {
            ring[..self.len].to_vec()
        };
        let mut cpu = samples.iter().map(|sample| sample.cpu_ns).collect::<Vec<_>>();
        let mut intervals = samples.iter().map(|sample| sample.interval_ns).collect::<Vec<_>>();
        cpu.sort_unstable();
        intervals.sort_unstable();
        let over_budget = cpu.iter().filter(|&&value| value > FRAME_BUDGET_NS).count();
        FrameProfileSummary {
            samples: self.len,
            cpu_p50_ns: percentile(&cpu, 50),
            cpu_p95_ns: percentile(&cpu, 95),
            cpu_p99_ns: percentile(&cpu, 99),
            interval_p50_ns: percentile(&intervals, 50),
            interval_p95_ns: percentile(&intervals, 95),
            interval_p99_ns: percentile(&intervals, 99),
            over_budget_percent: 100.0 * over_budget as f64 / self.len as f64,
            static_repaint_count: self.static_repaint_count,
        }
    }
}

fn percentile(sorted: &[u64], percentile: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = (sorted.len() * percentile).div_ceil(100).max(1);
    sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiler_reports_percentiles_budget_share_and_static_repaints() {
        let mut profiler = FrameTimeProfiler::with_enabled(true);
        for cpu_ns in [1_000_000, 2_000_000, 3_000_000, 7_000_000, 9_000_000] {
            profiler.push_sample(FrameSample {
                cpu_ns,
                interval_ns: cpu_ns + 10,
                static_repaint: cpu_ns == 1_000_000,
            });
        }
        let summary = profiler.summary();
        assert_eq!(summary.samples, 5);
        assert_eq!(summary.cpu_p50_ns, 3_000_000);
        assert_eq!(summary.cpu_p95_ns, 9_000_000);
        assert_eq!(summary.cpu_p99_ns, 9_000_000);
        assert_eq!(summary.interval_p50_ns, 3_000_010);
        assert_eq!(summary.over_budget_percent, 40.0);
        assert_eq!(summary.static_repaint_count, 1);
    }

    #[test]
    fn disabled_profiler_does_not_collect_samples() {
        let mut profiler = FrameTimeProfiler::with_enabled(false);
        let started = profiler.begin_frame();
        profiler.end_frame(started, true);
        assert_eq!(profiler.summary(), FrameProfileSummary::default());
    }
}
