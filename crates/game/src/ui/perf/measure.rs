//! Measuring: frame times, the game update and simulation steps, their statistics, and the process's CPU and memory
//! (sampled on a worker thread once a second).

use super::*;

/// Frame and simulation timings while the panel shows.
#[derive(Resource, Default)]
pub(super) struct Frames {
    /// (real time at the end of the frame (s), frame time (ms)), oldest
    /// first.
    pub(super) times: VecDeque<(f64, f32)>,
    pub(super) main_start: Option<Instant>,
    /// Game-update time since the last text update: (sum ms, frames).
    pub(super) main: (f64, u32),
    pub(super) sim_start: Option<Instant>,
    /// Simulation steps: (real time (s), ms), oldest first.
    pub(super) steps: VecDeque<(f64, f32)>,
    /// (real time, tick), oldest first, for steps a second.
    pub(super) ticks: VecDeque<(f64, u64)>,
    /// The clock the tick samples were taken at.
    pub(super) clock: Option<SimClock>,
    pub(super) text_t: f32,
    pub(super) graph_t: f32,
    /// The full graph's scale (ms).
    pub(super) scale: f32,
}

pub(super) fn main_begin(mut f: ResMut<Frames>) {
    f.main_start = Some(Instant::now());
}

pub(super) fn main_end(mut f: ResMut<Frames>) {
    if let Some(s) = f.main_start.take() {
        f.main.0 += s.elapsed().as_secs_f64() * 1000.0;
        f.main.1 += 1;
    }
}

pub(super) fn sim_begin(mut f: ResMut<Frames>) {
    f.sim_start = Some(Instant::now());
}

pub(super) fn sim_end(mut f: ResMut<Frames>, time: Res<Time<Real>>, clock: Res<SimClock>) {
    // Per step (a fixed update runs `steps_per_tick` of them; none while
    // paused).
    let steps = clock.steps_per_tick();
    if let Some(s) = f.sim_start.take()
        && steps > 0
    {
        let ms = s.elapsed().as_secs_f64() as f32 * 1000.0 / steps as f32;
        let now = time.elapsed_secs_f64();
        f.steps.push_back((now, ms));
        while f.steps.front().is_some_and(|s| now - s.0 > RATE_S) {
            f.steps.pop_front();
        }
    }
}

pub(super) fn record_frame(time: Res<Time<Real>>, mut f: ResMut<Frames>) {
    let dt = time.delta_secs_f64();
    if dt <= 0.0 {
        return;
    }
    let now = time.elapsed_secs_f64();
    f.times.push_back((now, (dt * 1000.0) as f32));
    while f.times.front().is_some_and(|s| now - s.0 > KEEP_S) {
        f.times.pop_front();
    }
}

/// Frame figures over the kept frames.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameStats {
    /// Frames a second and mean frame time over the last half second.
    pub fps: f32,
    pub ms: f32,
    /// Frames a second over everything kept (up to ten seconds).
    pub fps_avg: f32,
    /// Frames a second of the slowest 1 % of frames (their mean time).
    pub low_1: f32,
    /// The slowest frame kept (ms).
    pub max_ms: f32,
}

pub fn frame_stats(times: &VecDeque<(f64, f32)>, now: f64) -> Option<FrameStats> {
    if times.is_empty() {
        return None;
    }
    let (mut n, mut sum) = (0u32, 0f64);
    for &(at, ms) in times.iter().rev() {
        if now - at > NOW_S && n > 0 {
            break;
        }
        n += 1;
        sum += ms as f64;
    }
    let ms = (sum / n as f64) as f32;
    let total: f64 = times.iter().map(|s| s.1 as f64).sum();
    let mut sorted: Vec<f32> = times.iter().map(|s| s.1).collect();
    sorted.sort_by(|a, b| b.total_cmp(a));
    let worst = (sorted.len() / 100).max(1);
    let low = sorted.iter().take(worst).map(|&v| v as f64).sum::<f64>() / worst as f64;
    Some(FrameStats {
        fps: 1000.0 / ms.max(1e-3),
        ms,
        fps_avg: (times.len() as f64 * 1000.0 / total.max(1e-6)) as f32,
        low_1: (1000.0 / low.max(1e-6)) as f32,
        max_ms: sorted[0],
    })
}

/// The slowest frame time (ms) in each of `cols` equal slices of the last
/// `span` seconds, oldest first; a frame counts in every slice it lasted
/// into (a long stall is as wide as it was long); -1 where nothing is
/// known yet. Slices are fixed in time so columns do not reshuffle.
pub fn columns(times: &VecDeque<(f64, f32)>, now: f64, span: f64, cols: usize) -> Vec<f32> {
    let w = span / cols as f64;
    let last = (now / w).floor() as i64;
    let first = last - cols as i64 + 1;
    let mut out = vec![-1.0f32; cols];
    for &(end, ms) in times.iter().rev() {
        let start = end - ms as f64 / 1000.0;
        let (a, b) = ((start / w).floor() as i64, (end / w).floor() as i64);
        if b < first {
            break;
        }
        for k in a.max(first)..=b.min(last) {
            let c = &mut out[(k - first) as usize];
            *c = c.max(ms);
        }
    }
    out
}

/// The smallest scale that holds `max` with a little room.
pub fn graph_scale(max: f32) -> f32 {
    SCALES
        .iter()
        .copied()
        .find(|s| max * 1.1 <= *s)
        .unwrap_or(SCALES[SCALES.len() - 1])
}

/// The game process: sampled once a second on a worker thread while the
/// full panel shows (`sysinfo`; a CPU figure needs two samples).
#[derive(Resource, Default)]
pub(super) struct Proc {
    pub(super) system: Option<sysinfo::System>,
    pub(super) task: Option<Task<Result<(sysinfo::System, ProcSample), &'static str>>>,
    pub(super) last: Option<ProcSample>,
    pub(super) at: Option<f32>,
    /// The system information could not be had (`sysinfo` does not
    /// support this system): the panel leaves those figures out and stops
    /// asking.
    pub(super) unavailable: bool,
}

#[derive(Debug, Clone, Default)]
pub(super) struct ProcSample {
    /// CPU cores' worth the game used since the sample before (None for
    /// the first sample).
    pub(super) cores: Option<f32>,
    /// Logical cores of the machine.
    pub(super) threads: usize,
    /// Resident memory of the game (bytes), if the process was found.
    pub(super) memory: Option<u64>,
    /// Used and total system memory (bytes), if reported.
    pub(super) system: Option<(u64, u64)>,
    pub(super) cpu_name: String,
}

pub(super) fn take_sample(
    sys: Option<sysinfo::System>,
    first: bool,
) -> Result<(sysinfo::System, ProcSample), &'static str> {
    use sysinfo::{CpuRefreshKind, MemoryRefreshKind, ProcessRefreshKind, ProcessesToUpdate};
    let mut sys = match sys {
        Some(s) => s,
        None if !sysinfo::IS_SUPPORTED_SYSTEM => return Err("not supported on this system"),
        None => sysinfo::System::new(),
    };
    // The CPU list first: refreshing it later would reset the baseline the
    // process CPU figure is measured against.
    if first {
        sys.refresh_cpu_list(CpuRefreshKind::nothing());
    }
    let pid = sysinfo::get_current_pid().ok();
    if let Some(pid) = pid {
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing().with_cpu().with_memory(),
        );
    }
    sys.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
    let process = pid.and_then(|p| sys.process(p));
    let sample = ProcSample {
        cores: process.filter(|_| !first).map(|p| p.cpu_usage() / 100.0),
        threads: std::thread::available_parallelism().map_or(1, |n| n.get()),
        memory: process.map(|p| p.memory()),
        system: (sys.total_memory() > 0).then(|| (sys.used_memory(), sys.total_memory())),
        cpu_name: sys
            .cpus()
            .first()
            .map(|c| c.brand().trim().to_string())
            .unwrap_or_default(),
    };
    Ok((sys, sample))
}

pub(super) fn sample_process(time: Res<Time<Real>>, mut p: ResMut<Proc>) {
    let now = time.elapsed_secs();
    if let Some(task) = &mut p.task {
        if !task.is_finished() {
            return;
        }
        if let Some(task) = p.task.take() {
            match block_on(task) {
                Ok((sys, mut s)) => {
                    if s.cpu_name.is_empty()
                        && let Some(prev) = &p.last
                    {
                        s.cpu_name = prev.cpu_name.clone();
                    }
                    p.system = Some(sys);
                    p.last = Some(s);
                }
                Err(e) => {
                    warn!("performance panel: no system information ({e}); its process figures are left out");
                    p.unavailable = true;
                }
            }
        }
    }
    if p.unavailable || p.at.is_some_and(|a| now - a < PROC_S) {
        return;
    }
    p.at = Some(now);
    let first = p.system.is_none();
    let sys = p.system.take();
    p.task = Some(AsyncComputeTaskPool::get().spawn(async move { take_sample(sys, first) }));
}
