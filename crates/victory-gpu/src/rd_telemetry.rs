//! Opt-in JSONL measurements from the host Present path. All durations are
//! observations of the named subsystem and may overlap across threads.

use std::fmt::{self, Display};
use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows_sys::Win32::System::ProcessStatus::{
    K32GetPerformanceInfo, K32GetProcessMemoryInfo, PERFORMANCE_INFORMATION,
    PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_RD_TELEMETRY").is_some_and(|v| v == "1"))
}

#[derive(Clone, Copy)]
pub(crate) enum Present {
    Held,
    Called {
        hresult: i32,
        timing: Option<(Instant, Duration)>,
        fg_reported: Option<u32>,
    },
}

impl Present {
    pub(crate) fn accepted(self) -> bool {
        matches!(self, Self::Called { hresult: 0, .. })
    }
}

#[derive(Default)]
struct Counts {
    attempted: u64,
    succeeded: u64,
    failed: u64,
    other: u64,
    held: u64,
    fg_reported: Option<u64>,
    fg_samples: u64,
}

pub(crate) struct Window {
    counts: Counts,
    last_accepted: Option<Instant>,
    intervals_us: Vec<u64>,
    samples: Vec<[i64; 2]>,
    previous_title_frames: u64,
    draw_failures: crate::draw_failure::Snapshot,
}

pub(crate) struct Work {
    pub submission_us: [u64; 2],
    pub gpu_fence_wait_us: u64,
    pub preparing: [u64; 4],
    pub copy_back: [u64; 2],
    pub dropped: u64,
    pub skipped: u64,
    pub draw_packets: u64,
    pub gpu_stamps: Option<(u64, f64)>,
}

impl Window {
    pub(crate) fn new() -> Option<Self> {
        enabled().then(|| Self {
            counts: Counts::default(),
            last_accepted: None,
            intervals_us: Vec::with_capacity(128),
            samples: Vec::with_capacity(128),
            previous_title_frames: crate::frame::current(),
            draw_failures: crate::draw_failure::Snapshot::now(),
        })
    }

    pub(crate) fn record(&mut self, present: Present) {
        let Present::Called {
            hresult,
            timing,
            fg_reported,
        } = present
        else {
            self.counts.held += 1;
            return;
        };
        self.counts.attempted += 1;
        match hresult {
            0 => self.counts.succeeded += 1,
            i32::MIN..=-1 => self.counts.failed += 1,
            _ => self.counts.other += 1,
        }
        if let Some(fg_reported) = fg_reported {
            *self.counts.fg_reported.get_or_insert(0) += u64::from(fg_reported);
            self.counts.fg_samples += 1;
        }
        if let Some((returned, duration)) = timing {
            self.samples
                .push([i64::from(hresult), duration.as_micros() as i64]);
            if present.accepted()
                && let Some(last) = self.last_accepted.replace(returned)
            {
                self.intervals_us.push((returned - last).as_micros() as u64);
            }
        }
    }

    pub(crate) fn report(
        &mut self,
        elapsed: Duration,
        work: Work,
        video_memory: Option<[[u64; 4]; 2]>,
        device_hresult: i32,
        output: (u32, u32),
    ) {
        let title_now = crate::frame::current();
        let title_begun = title_now - self.previous_title_frames;
        self.previous_title_frames = title_now;
        let counts = std::mem::take(&mut self.counts);
        let percentile = percentiles(&self.intervals_us);
        let base_fps = counts.succeeded as f64 / elapsed.as_secs_f64();
        let [cpu, wait] = work.submission_us;
        let [upload_us, upload_bytes, texture_us, texture_bytes] = work.preparing;
        let [back_us, back_bytes] = work.copy_back;
        let qpc = crate::rd_residency::qpc();
        let commit = system_commit();
        let private = process_private_bytes();
        let pending = crate::pipeline::making();
        let draw_failures = self.draw_failures.delta();
        let texture_slots = crate::draw::texture_queue_slots();
        let (width, height) = output;

        write_row(format_args!(
            concat!(
                "{{\"schema_version\":1,\"event\":\"window\",\"pid\":{pid},\"sample_qpc\":{qpc},",
                "\"window_us\":{window},\"title_frames_begun\":{title_begun},\"render_frames_completed\":null,",
                "\"draw_packets_recorded\":{draw_packets},",
                "\"present_attempted\":{attempted},\"present_succeeded\":{succeeded},",
                "\"present_failed\":{failed},\"present_occluded_or_other_status\":{other},\"present_held\":{held},",
                "\"unique_base_frames_presented\":null,\"fg_reported_presented_frames\":{fg},\"fg_report_samples\":{fg_samples},",
                "\"base_fps\":{base_fps},\"frame_intervals_us\":{intervals:?},",
                "\"frame_interval_p50_us\":{p50},\"frame_interval_p95_us\":{p95},\"frame_interval_p99_us\":{p99},",
                "\"present_hresult_and_duration_us\":{samples:?},\"cpu_submission_us\":{cpu},",
                "\"gpu_submission_path_us\":{wait},\"gpu_fence_wait_us\":{fence_wait},",
                "\"gpu_timestamp_submissions\":{gpu_count},\"gpu_timestamp_busy_ms\":{gpu_ms},",
                "\"copy_back_us\":{back_us},\"copy_back_bytes\":{back_bytes},\"upload_us\":{upload_us},",
                "\"upload_bytes\":{upload_bytes},\"texture_staging_us\":{texture_us},\"texture_staging_bytes\":{texture_bytes},",
                "\"texture_upload_queue_slots\":{texture_slots},\"dropped_draws_without_pipeline\":{dropped},",
                "\"skipped_pipeline_uses\":{skipped},\"pending_pso_count\":{pending},\"draw_dispatch_failures\":{draw_failures},",
                "\"vram_local_usage_bytes\":{local_use},\"vram_local_budget_bytes\":{local_limit},",
                "\"vram_non_local_usage_bytes\":{shared_use},\"vram_non_local_budget_bytes\":{shared_limit},",
                "\"process_private_bytes\":{private},\"system_commit_usage_bytes\":{commit_use},",
                "\"system_commit_limit_bytes\":{commit_limit},\"device_removed_hresult\":{device_hresult},",
                "\"output_width\":{width},\"output_height\":{height}}}"
            ),
            pid = std::process::id(),
            qpc = JsonNumber(qpc),
            window = elapsed.as_micros(),
            title_begun = title_begun,
            draw_packets = work.draw_packets,
            attempted = counts.attempted,
            succeeded = counts.succeeded,
            failed = counts.failed,
            other = counts.other,
            held = counts.held,
            fg = JsonNumber(counts.fg_reported),
            fg_samples = counts.fg_samples,
            base_fps = base_fps,
            intervals = self.intervals_us,
            p50 = JsonNumber(percentile.map(|p| p[0])),
            p95 = JsonNumber(percentile.map(|p| p[1])),
            p99 = JsonNumber(percentile.map(|p| p[2])),
            samples = self.samples,
            cpu = cpu,
            wait = wait,
            fence_wait = work.gpu_fence_wait_us,
            gpu_count = JsonNumber(work.gpu_stamps.map(|(n, _)| n)),
            gpu_ms = JsonNumber(work.gpu_stamps.map(|(_, ms)| ms)),
            back_us = back_us,
            back_bytes = back_bytes,
            upload_us = upload_us,
            upload_bytes = upload_bytes,
            texture_us = texture_us,
            texture_bytes = texture_bytes,
            texture_slots = JsonNumber(texture_slots),
            dropped = work.dropped,
            skipped = work.skipped,
            pending = pending,
            draw_failures = draw_failures,
            local_use = JsonNumber(video_memory.map(|v| v[0][1])),
            local_limit = JsonNumber(video_memory.map(|v| v[0][0])),
            shared_use = JsonNumber(video_memory.map(|v| v[1][1])),
            shared_limit = JsonNumber(video_memory.map(|v| v[1][0])),
            private = JsonNumber(private),
            commit_use = JsonNumber(commit.map(|(used, _)| used)),
            commit_limit = JsonNumber(commit.map(|(_, limit)| limit)),
            device_hresult = device_hresult,
            width = width,
            height = height,
        ));
        if crate::rd_residency::enabled() {
            crate::rd_residency::report(qpc);
        }
        self.intervals_us.clear();
        self.samples.clear();
    }
}

fn percentiles(intervals: &[u64]) -> Option<[u64; 3]> {
    if intervals.is_empty() {
        return None;
    }
    let mut sorted = intervals.to_vec();
    sorted.sort_unstable();
    Some([50, 95, 99].map(|p| sorted[(sorted.len() * p).div_ceil(100) - 1]))
}

pub(crate) struct JsonNumber<T>(pub(crate) Option<T>);

impl<T: Display> Display for JsonNumber<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Some(value) => Display::fmt(value, f),
            None => f.write_str("null"),
        }
    }
}

pub(crate) fn process_private_bytes() -> Option<u64> {
    process_memory().map(|(_, private)| private)
}

pub(crate) fn process_memory() -> Option<(u64, u64)> {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    counters.cb = std::mem::size_of_val(&counters) as u32;
    // SAFETY: our own process and a correctly sized extended structure.
    let ok = unsafe {
        K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut counters).cast(), counters.cb)
    };
    (ok != 0).then_some((counters.WorkingSetSize as u64, counters.PrivateUsage as u64))
}

fn system_commit() -> Option<(u64, u64)> {
    let mut counters = PERFORMANCE_INFORMATION::default();
    // SAFETY: this API fills a structure of the provided size.
    let ok =
        unsafe { K32GetPerformanceInfo(&mut counters, std::mem::size_of_val(&counters) as u32) };
    (ok != 0).then(|| {
        let bytes = |pages: usize| pages as u64 * counters.PageSize as u64;
        (bytes(counters.CommitTotal), bytes(counters.CommitLimit))
    })
}

pub(crate) fn gpu_error(stage: &'static str, hresult: Option<i32>) {
    if enabled() {
        write_row(format_args!(
            "{{\"schema_version\":1,\"event\":\"gpu_error\",\"pid\":{},\"stage\":{stage:?},\"hresult\":{}}}",
            std::process::id(),
            JsonNumber(hresult)
        ));
    }
}

fn open() -> io::Result<BufWriter<File>> {
    let created = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let pid = std::process::id();
    let path = std::env::current_dir()?.join(format!("victory-rd-telemetry-{pid}-{created}.jsonl"));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    tracing::info!(path = %path.display(), "R&D telemetry JSONL");
    Ok(BufWriter::new(file))
}

pub(crate) fn write_row(row: fmt::Arguments<'_>) {
    static OUTPUT: OnceLock<Mutex<Option<BufWriter<File>>>> = OnceLock::new();
    let mut output = OUTPUT
        .get_or_init(|| {
            Mutex::new(
                open()
                    .inspect_err(|e| tracing::warn!(error = %e, "R&D telemetry open failed"))
                    .ok(),
            )
        })
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(writer) = output.as_mut()
        && let Err(error) = writeln!(writer, "{row}").and_then(|()| writer.flush())
    {
        tracing::warn!(%error, "R&D telemetry write failed");
        *output = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_failed_and_status_calls_do_not_supply_accepted_intervals() {
        let mut w = Window {
            counts: Counts::default(),
            last_accepted: None,
            intervals_us: Vec::new(),
            samples: Vec::new(),
            previous_title_frames: 0,
            draw_failures: crate::draw_failure::Snapshot::now(),
        };
        let start = Instant::now();
        let call = |ms, hresult, fg_reported| Present::Called {
            hresult,
            timing: Some((start + Duration::from_millis(ms), Duration::from_micros(20))),
            fg_reported,
        };
        w.record(Present::Held);
        w.record(call(1, 0, None));
        w.record(call(2, -1, None));
        w.record(call(3, 0x087a0001, None));
        w.record(call(5, 0, Some(0)));
        w.record(call(9, 0, Some(3)));
        assert_eq!(
            [
                w.counts.attempted,
                w.counts.succeeded,
                w.counts.failed,
                w.counts.other,
                w.counts.held
            ],
            [5, 3, 1, 1, 1]
        );
        assert_eq!(w.counts.fg_reported, Some(3));
        assert_eq!(w.counts.fg_samples, 2);
        assert_eq!(w.intervals_us, [4000, 4000]);
        assert_eq!(
            w.samples,
            [[0, 20], [-1, 20], [0x087a0001, 20], [0, 20], [0, 20]]
        );
    }

    #[test]
    fn percentiles_use_observed_intervals() {
        assert_eq!(percentiles(&[]), None);
        assert_eq!(percentiles(&[11]), Some([11; 3]));
        assert_eq!(percentiles(&[80, 20, 40, 10]), Some([20, 80, 80]));
    }
}
