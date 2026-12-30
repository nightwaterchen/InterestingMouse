use super::{session, GetCurrentProcess, GetGuiResources, TraceSpan, DROPPED};
use std::{
    fmt::Write,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HANDLE,
    System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    },
};

const BOUNDS_US: [u64; 10] = [
    1000, 2000, 4000, 8000, 12000, 16000, 25000, 33000, 50000, 100000,
];
const POINTER_ALERT_US: u64 = 50_000;

#[derive(Clone, Copy)]
pub enum Metric {
    Ui,
    Pointer,
    PointerInterval,
    PointerAge,
    Audio,
    Reveal,
    Covers,
    LayeredWindow,
    CaptureLatency,
}

const METRICS: [(Metric, &str); 9] = [
    (Metric::Ui, "ui"),
    (Metric::Pointer, "pointer"),
    (Metric::PointerInterval, "pointer_interval"),
    (Metric::PointerAge, "pointer_age"),
    (Metric::Audio, "audio"),
    (Metric::Reveal, "reveal"),
    (Metric::Covers, "covers"),
    (Metric::LayeredWindow, "layered_window"),
    (Metric::CaptureLatency, "capture_latency"),
];

struct Histogram {
    counts: [AtomicU64; BOUNDS_US.len() + 1],
    max_us: AtomicU64,
    late: AtomicU64,
}

impl Histogram {
    const fn new() -> Self {
        Self {
            counts: [const { AtomicU64::new(0) }; BOUNDS_US.len() + 1],
            max_us: AtomicU64::new(0),
            late: AtomicU64::new(0),
        }
    }

    fn record(&self, duration: Duration, late_after: Option<Duration>) {
        // Round up to keep the bucket cutoffs exact at sub-microsecond boundaries.
        let micros = duration.as_nanos().div_ceil(1000).min(u64::MAX as u128) as u64;
        let bucket = BOUNDS_US.partition_point(|bound| *bound < micros);
        self.counts[bucket].fetch_add(1, Relaxed);
        if micros > self.max_us.load(Relaxed) {
            self.max_us.fetch_max(micros, Relaxed);
        }
        if late_after.is_some_and(|threshold| duration > threshold) {
            self.late.fetch_add(1, Relaxed);
        }
    }

    fn take(&self) -> Window {
        // Writers keep running through the minute boundary. A sample at the
        // boundary can contribute its count and maximum to adjacent windows.
        Window {
            counts: self.counts.each_ref().map(|count| count.swap(0, Relaxed)),
            max_us: self.max_us.swap(0, Relaxed),
            late: self.late.swap(0, Relaxed),
        }
    }
}

static HISTOGRAMS: [Histogram; METRICS.len()] = [const { Histogram::new() }; METRICS.len()];

impl Metric {
    fn reference_period(self) -> Option<Duration> {
        match self {
            Self::Audio | Self::LayeredWindow | Self::CaptureLatency => None,
            _ => Some(Duration::from_nanos(16_666_667)),
        }
    }

    pub fn record(self, duration: Duration) {
        self.record_with_period(duration, self.reference_period());
    }

    pub(crate) fn record_with_period(self, duration: Duration, period: Option<Duration>) {
        HISTOGRAMS[self as usize].record(
            duration,
            period.map(|period| period.saturating_add(period / 2)),
        );
    }
}

/// Time work in the current scope. End the scope before a scheduling wait.
pub struct Timing {
    metric: Metric,
    started: Instant,
    period: Option<Duration>,
    _trace: TraceSpan,
}

impl Timing {
    pub fn start(metric: Metric) -> Self {
        Self {
            metric,
            started: Instant::now(),
            period: metric.reference_period(),
            _trace: TraceSpan::start(METRICS[metric as usize].1),
        }
    }

    pub fn with_period(metric: Metric, period: Duration) -> Self {
        Self {
            metric,
            started: Instant::now(),
            period: Some(period),
            _trace: TraceSpan::start(METRICS[metric as usize].1),
        }
    }
}

impl Drop for Timing {
    fn drop(&mut self) {
        self.metric
            .record_with_period(self.started.elapsed(), self.period);
    }
}

struct Window {
    counts: [u64; BOUNDS_US.len() + 1],
    max_us: u64,
    late: u64,
}

impl Window {
    fn percentile(&self, percent: u64, count: u64) -> Option<usize> {
        if count == 0 {
            return None;
        }
        let target = (count * percent).div_ceil(100);
        let mut accumulated = 0;
        self.counts.iter().position(|size| {
            accumulated += size;
            accumulated >= target
        })
    }

    fn percentile_ms(&self, percent: u64, count: u64) -> String {
        match self.percentile(percent, count) {
            Some(bucket) if bucket < BOUNDS_US.len() => (BOUNDS_US[bucket] / 1000).to_string(),
            Some(_) => ">100".into(),
            None => "-".into(),
        }
    }
}

pub(crate) fn process_memory(process: isize) -> Option<(usize, usize)> {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = std::mem::size_of_val(&counters) as u32;
    counters.cb = size;
    unsafe {
        GetProcessMemoryInfo(
            HANDLE(process as *mut _),
            std::ptr::from_mut(&mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            size,
        )
        .ok()?;
    }
    Some((counters.WorkingSetSize, counters.PrivateUsage))
}

pub(crate) fn gui_handles(process: isize) -> (u32, u32) {
    unsafe { (GetGuiResources(process, 0), GetGuiResources(process, 1)) }
}

pub(super) struct Reporter {
    cpu_100ns: Option<u64>,
    dropped: u64,
}

impl Reporter {
    pub(super) fn new() -> Self {
        Self {
            cpu_100ns: session::cpu_time(unsafe { GetCurrentProcess() }),
            dropped: DROPPED.load(Relaxed),
        }
    }

    pub(super) fn snapshot(&mut self) -> String {
        let process = unsafe { GetCurrentProcess() };
        let cpu = session::cpu_time(process);
        let cpu_ms = self.cpu_100ns.zip(cpu).map(|(before, after)| {
            format!("{:.2}", after.saturating_sub(before) as f64 / 10_000.0)
        });
        if cpu.is_some() {
            self.cpu_100ns = cpu;
        }
        let (gdi, user) = gui_handles(process);
        let (working_set, private) = process_memory(process).map_or_else(
            || ("-".into(), "-".into()),
            |(working_set, private)| (working_set.to_string(), private.to_string()),
        );
        let dropped = DROPPED.load(Relaxed);
        let dropped_delta = dropped.saturating_sub(self.dropped);
        self.dropped = dropped;
        let mut text = format!(
            "PERF cpu_delta_ms={} working_set_bytes={working_set} private_bytes={private} gdi={gdi} user={user} log_dropped={dropped} log_dropped_delta={dropped_delta}",
            cpu_ms.as_deref().unwrap_or("-")
        );
        for (metric, name) in METRICS {
            let window = HISTOGRAMS[metric as usize].take();
            let count = window.counts.iter().sum();
            let p99 = window.percentile_ms(99, count);
            if matches!(metric, Metric::Pointer)
                && window.percentile(99, count).is_some_and(|i| {
                    i >= BOUNDS_US.partition_point(|bound| *bound <= POINTER_ALERT_US)
                })
            {
                crate::native::signal_pointer_perf_alert(std::process::id());
            }
            let _ = write!(
                text,
                " {name}={{n:{count},p50_ms:{},p95_ms:{},p99_ms:{p99},max_us:{},late:{}}}",
                window.percentile_ms(50, count),
                window.percentile_ms(95, count),
                window.max_us,
                window.late,
            );
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn histogram_respects_bucket_boundaries_and_late_threshold() {
        let histogram = Histogram::new();
        let threshold = Some(Duration::from_millis(50));
        histogram.record(Duration::from_millis(1), threshold);
        histogram.record(Duration::from_millis(50), threshold);
        histogram.record(Duration::from_nanos(50_000_001), threshold);
        histogram.record(Duration::from_millis(150), threshold);
        let snapshot = histogram.take();
        assert_eq!(snapshot.percentile_ms(50, 4), "50");
        assert_eq!(snapshot.percentile_ms(95, 4), ">100");
        assert_eq!(snapshot.counts[0], 1);
        assert_eq!(snapshot.counts[9], 1);
        assert_eq!(snapshot.max_us, 150_000);
        assert_eq!(snapshot.late, 2);
        assert_eq!(histogram.take().percentile_ms(99, 0), "-");
    }
}
