use std::time::Instant;

const CAPACITY: usize = 4096;
/// 144 Hz 目标单帧预算（纳秒）：`6.944 ms`
pub const FRAME_BUDGET_144HZ_NS: u64 = 6_944_000;
/// 144 Hz 目标单帧预算（毫秒）
#[allow(dead_code)]
pub const FRAME_BUDGET_144HZ_MS: f64 = 6.944;
const FRAME_BUDGET_NS: u64 = FRAME_BUDGET_144HZ_NS;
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(dead_code)]
pub struct FrameBudgetVerdict {
    pub cpu_p95_within_budget: bool,
    pub cpu_p99_within_budget: bool,
    pub interval_p95_within_budget: bool,
    pub interval_p99_within_budget: bool,
    pub zero_static_repaints: bool,
    pub ok_144hz_cpu: bool,
    pub ok_144hz_present: bool,
    pub ok_all: bool,
}

#[allow(dead_code)]
impl FrameProfileSummary {
    pub const fn meets_144hz_cpu_budget(&self) -> bool {
        self.samples > 0
            && self.cpu_p95_ns <= FRAME_BUDGET_144HZ_NS
            && self.cpu_p99_ns <= FRAME_BUDGET_144HZ_NS
    }

    pub const fn meets_144hz_present_budget(&self) -> bool {
        self.samples > 0
            && self.interval_p95_ns <= FRAME_BUDGET_144HZ_NS
            && self.interval_p99_ns <= FRAME_BUDGET_144HZ_NS
    }

    pub const fn meets_144hz_p95_p99(&self) -> bool {
        self.meets_144hz_cpu_budget() && self.meets_144hz_present_budget()
    }

    pub const fn zero_static_repaints(&self) -> bool {
        self.static_repaint_count == 0
    }

    pub const fn evaluate_144hz_and_idle(&self) -> FrameBudgetVerdict {
        let cpu_p95_within_budget = self.samples > 0 && self.cpu_p95_ns <= FRAME_BUDGET_144HZ_NS;
        let cpu_p99_within_budget = self.samples > 0 && self.cpu_p99_ns <= FRAME_BUDGET_144HZ_NS;
        let interval_p95_within_budget =
            self.samples > 0 && self.interval_p95_ns <= FRAME_BUDGET_144HZ_NS;
        let interval_p99_within_budget =
            self.samples > 0 && self.interval_p99_ns <= FRAME_BUDGET_144HZ_NS;
        let zero_static_repaints = self.static_repaint_count == 0;
        let ok_144hz_cpu = cpu_p95_within_budget && cpu_p99_within_budget;
        let ok_144hz_present = interval_p95_within_budget && interval_p99_within_budget;
        FrameBudgetVerdict {
            cpu_p95_within_budget,
            cpu_p99_within_budget,
            interval_p95_within_budget,
            interval_p99_within_budget,
            zero_static_repaints,
            ok_144hz_cpu,
            ok_144hz_present,
            ok_all: ok_144hz_cpu && ok_144hz_present && zero_static_repaints,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(dead_code)]
pub struct FrameProfilerSelfAudit {
    pub ok: bool,
    pub budget_ms: f64,
    pub clean_summary: FrameProfileSummary,
    pub spike_rejected: bool,
    pub static_repaint_rejected: bool,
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

    #[allow(dead_code)]
    pub fn with_enabled(enabled: bool) -> Self {
        let mut profiler = Self::new();
        profiler.set_enabled(enabled);
        profiler
    }

    #[allow(dead_code)]
    pub fn record_sample(&mut self, sample: FrameSample) {
        self.push_sample(sample);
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

/// 无头自检：验证 144Hz P95/P99 (`<= 6.944ms`) 预算判定与 `0Hz` 静态重绘零容忍门禁。
#[allow(dead_code)]
pub fn run_144hz_budget_self_audit() -> FrameProfilerSelfAudit {
    let mut clean = FrameTimeProfiler::with_enabled(true);
    for idx in 0..100u64 {
        let cpu_ns = 1_800_000 + (idx % 10) * 350_000;
        let interval_ns = 6_600_000 + (idx % 5) * 80_000;
        clean.record_sample(FrameSample {
            cpu_ns,
            interval_ns,
            static_repaint: false,
        });
    }
    let clean_summary = clean.summary();
    let clean_verdict = clean_summary.evaluate_144hz_and_idle();

    let mut with_tail_spike = clean.clone();
    for _ in 0..6 {
        with_tail_spike.record_sample(FrameSample {
            cpu_ns: 8_500_000,
            interval_ns: 9_200_000,
            static_repaint: false,
        });
    }
    let spike_verdict = with_tail_spike.summary().evaluate_144hz_and_idle();
    let spike_rejected = !spike_verdict.ok_144hz_cpu
        && !spike_verdict.ok_144hz_present
        && !spike_verdict.ok_all;

    let mut with_static_repaint = clean;
    with_static_repaint.record_sample(FrameSample {
        cpu_ns: 900_000,
        interval_ns: 6_900_000,
        static_repaint: true,
    });
    let static_verdict = with_static_repaint.summary().evaluate_144hz_and_idle();
    let static_repaint_rejected = !static_verdict.zero_static_repaints && !static_verdict.ok_all;

    FrameProfilerSelfAudit {
        ok: clean_verdict.ok_all && spike_rejected && static_repaint_rejected,
        budget_ms: FRAME_BUDGET_144HZ_MS,
        clean_summary,
        spike_rejected,
        static_repaint_rejected,
    }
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

    #[test]
    fn profiler_144hz_budget_and_static_repaint_audit_gate() {
        let audit = run_144hz_budget_self_audit();
        assert!(audit.ok, "144Hz profiler self-audit must pass: {audit:?}");
        assert!((audit.budget_ms - 6.944).abs() < 1e-6);
        assert_eq!(audit.clean_summary.samples, 100);
        assert!(audit.clean_summary.meets_144hz_p95_p99());
        assert!(audit.clean_summary.zero_static_repaints());
        assert!(audit.spike_rejected);
        assert!(audit.static_repaint_rejected);
    }
}
