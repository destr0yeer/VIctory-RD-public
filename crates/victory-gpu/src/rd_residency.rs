//! R&D-002 observations. Memory calls only update counters and a bounded
//! buffer of slow operations. The frame meter writes the resulting window.

use std::fmt::{self, Display, Write};
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

#[derive(Clone, Copy)]
pub(crate) enum Site {
    TextureHeap,
    PlacedTexture,
    CommittedTexture,
    ReservedTexture,
    DepthTwin,
    UploadBuffer,
    WritebackBuffer,
    GpuBuffer,
    TexturePrefetch,
    Staging,
}

const SITES: [&str; 10] = [
    "texture_heap",
    "placed_texture",
    "committed_texture",
    "reserved_texture",
    "depth_twin",
    "upload_buffer",
    "writeback_buffer",
    "gpu_buffer",
    "texture_prefetch",
    "staging",
];

#[derive(Clone, Copy)]
pub(crate) enum Phase {
    Create,
    UploadMap,
    MakeResident,
    MappingMutex,
    MappingFence,
    MappingTotal,
    InvalidAllocationInfo,
    PoolGrowthBackoff,
    CommitReserve,
    OomBackoff,
    NoHandle,
    PoolIneligible,
    PoolDeclined,
    PoolSizeLimit,
}

const PHASES: [&str; 14] = [
    "create",
    "upload_map",
    "make_resident",
    "mapping_mutex",
    "mapping_fence",
    "mapping_total",
    "invalid_allocation_info",
    "pool_growth_backoff",
    "commit_reserve",
    "oom_backoff",
    "no_handle",
    "pool_ineligible",
    "pool_declined",
    "pool_size_limit",
];

// calls, total microseconds, max microseconds, number of errors/refusals.
type Counters = [AtomicU64; 4];
static COUNTERS: [[Counters; PHASES.len()]; SITES.len()] =
    [const { [const { [const { AtomicU64::new(0) }; 4] }; PHASES.len()] }; SITES.len()];

struct Event {
    site: Site,
    phase: Phase,
    qpc: i64,
    thread_id: u32,
    us: u64,
    hresult: Option<i32>,
}

static SLOW: Mutex<Vec<Event>> = Mutex::new(Vec::new());
static LOST: AtomicU64 = AtomicU64::new(0);

pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        crate::rd_telemetry::enabled()
            && std::env::var_os("VICTORY_RD_RESIDENCY_TELEMETRY").is_none_or(|v| v != "0")
    })
}

pub(crate) fn start() -> Option<Instant> {
    enabled().then(Instant::now)
}

pub(crate) fn qpc() -> Option<i64> {
    let mut value = 0;
    // SAFETY: the counter is written to a live out parameter.
    (unsafe { windows_sys::Win32::System::Performance::QueryPerformanceCounter(&mut value) } != 0)
        .then_some(value)
}

pub(crate) fn timed<T>(
    site: Site,
    phase: Phase,
    operation: impl FnOnce() -> windows::core::Result<T>,
) -> windows::core::Result<T> {
    let started = start();
    let result = operation();
    finish(site, phase, started, &result);
    result
}

pub(crate) fn finish<T>(
    site: Site,
    phase: Phase,
    started: Option<Instant>,
    result: &windows::core::Result<T>,
) {
    if let Some(started) = started {
        let error = result.as_ref().err().map(|e| e.code().0);
        record(
            site,
            phase,
            started.elapsed().as_micros() as u64,
            error.is_some(),
            error,
        );
    }
}

pub(crate) fn refusal(site: Site, phase: Phase) {
    if enabled() {
        record(site, phase, 0, true, None);
    }
}

pub(crate) fn route(site: Site, phase: Phase) {
    if enabled() {
        record(site, phase, 0, false, None);
    }
}

fn record(site: Site, phase: Phase, us: u64, failed: bool, hresult: Option<i32>) {
    let [calls, total, max, failures] = &COUNTERS[site as usize][phase as usize];
    calls.fetch_add(1, Relaxed);
    total.fetch_add(us, Relaxed);
    max.fetch_max(us, Relaxed);
    if failed {
        failures.fetch_add(1, Relaxed);
    }
    if us < 16_000 && hresult.is_none() {
        return;
    }
    if let Ok(mut events) = SLOW.try_lock()
        && events.len() < 128
        && let Some(qpc) = qpc()
    {
        // SAFETY: this query has no inputs.
        let thread_id = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        events.push(Event {
            site,
            phase,
            qpc,
            thread_id,
            us,
            hresult,
        });
    } else {
        LOST.fetch_add(1, Relaxed);
    }
}

fn pool_json(pool: Option<crate::pool::PoolSnapshot>) -> String {
    if let Some(p) = pool {
        format!(
            "{{\"blocks\":{},\"free_bytes\":{},\"largest_free_bytes\":{},\"resting_bytes\":{},\"packing_active\":{}}}",
            p.blocks, p.free_bytes, p.largest_free_bytes, p.resting_bytes, p.packing_active
        )
    } else {
        "null".to_owned()
    }
}

struct Number<T>(Option<T>);

impl<T: Display> Display for Number<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Some(value) => value.fmt(f),
            None => f.write_str("null"),
        }
    }
}

pub(crate) fn report(sample_qpc: Option<i64>) {
    let [texture, staging] = crate::pool::snapshots().map(pool_json);
    let queue_age = Number(
        crate::draw::texture_queue_slots()
            .map(|_| crate::draw::HEAP_TEXTURES_QUEUE[4].load(Relaxed)),
    );
    let (physical, commit) = crate::residency::rd_headroom();
    let mut row = format!(
        concat!(
            "{{\"schema_version\":2,\"event\":\"residency_window\",\"pid\":{},\"sample_qpc\":{},",
            "\"texture_pool\":{},\"staging_pool\":{},\"oldest_due_unuploaded_slot_age_title_frames\":{},",
            "\"physical_available_bytes\":{},\"available_commit_bytes\":{},\"host_pressure\":{},",
            "\"packing_redirects\":{},\"operations\":["
        ),
        std::process::id(),
        Number(sample_qpc),
        texture,
        staging,
        queue_age,
        Number(physical),
        Number(commit),
        crate::residency::pressured(),
        crate::pool::take_packing_redirects()
    );
    let mut separator = "";
    for (site, stages) in SITES.iter().zip(&COUNTERS) {
        for (phase, counters) in PHASES.iter().zip(stages) {
            let [calls, us, max, refused] = counters.each_ref().map(|c| c.swap(0, Relaxed));
            if calls == 0 && us == 0 && max == 0 && refused == 0 {
                continue;
            }
            let _ = write!(
                row,
                "{separator}{{\"site\":\"{site}\",\"phase\":\"{phase}\",\"calls\":{calls},\"total_us\":{us},\"max_us\":{max},\"failures_or_refusals\":{refused}}}"
            );
            separator = ",";
        }
    }
    row.push_str("],\"slow_or_failed\":[");
    // Swap out the record buffer so formatting never holds the producer lock.
    let events = std::mem::take(&mut *SLOW.lock().unwrap_or_else(|e| e.into_inner()));
    for (i, e) in events.iter().enumerate() {
        if i > 0 {
            row.push(',');
        }
        let _ = write!(
            row,
            "{{\"site\":\"{}\",\"phase\":\"{}\",\"end_qpc\":{},\"thread_id\":{},\"us\":{},\"hresult\":{}}}",
            SITES[e.site as usize],
            PHASES[e.phase as usize],
            e.qpc,
            e.thread_id,
            e.us,
            Number(e.hresult)
        );
    }
    let _ = write!(row, "],\"events_lost\":{}}}", LOST.swap(0, Relaxed));
    crate::rd_telemetry::write_row(format_args!("{row}"));
}
