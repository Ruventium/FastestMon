//! Offline frame-time + telemetry session loader, downsampler and spike diagnoser.
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

const MAX_BINS: usize = 120;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChartMode {
    #[default]
    Thermal,
    Power,
    Latency,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bin {
    pub t_s: f64,
    pub avg_ms: f64,
    pub max_ms: f64,
    pub cpu_load: Option<f64>,
    pub gpu_load: Option<f64>,
    pub cpu_c: Option<f64>,
    pub gpu_c: Option<f64>,
    pub cpu_mhz: Option<u32>,
    pub gpu_mhz: Option<f64>,
    pub ram_mb: Option<u64>,
    pub vram_mb: Option<u64>,
    pub power_w: Option<f64>,
    pub bat_w: Option<f64>,
    pub bat_pct: Option<f64>,
    pub display_latency_ms: Option<f64>,
    pub input_latency_ms: Option<f64>,
    pub stutter: bool,
    pub source_change: bool,
    pub background_sdk: bool,
    pub throttling: bool,
    pub source: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    Throttle,
    SourceSwitch,
    Stutter,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub bin_index: usize,
    pub t_s: f64,
    pub frame_ms: f64,
    pub kind: EventKind,
    pub cause_en: &'static str,
    pub cause_ru: &'static str,
}

impl Event {
    pub fn short_label(&self) -> (&'static str, &'static str) {
        match self.kind {
            EventKind::Throttle => ("CPU throttle", "Троттлинг CPU"),
            EventKind::SourceSwitch => ("Source handoff", "Смена захвата"),
            EventKind::Stutter => {
                if self.cause_en.starts_with("GPU-bound") {
                    ("GPU-bound", "Упор в GPU")
                } else if self.cause_en.starts_with("CPU bottleneck") {
                    ("CPU bottleneck", "Упор в CPU")
                } else if self.cause_en.starts_with("GPU temp") {
                    ("GPU >= 88 °C", "GPU >= 88 °C")
                } else if self.cause_en.starts_with("CPU temp") {
                    ("CPU >= 90 °C", "CPU >= 90 °C")
                } else {
                    ("Frame spike", "Фриз кадра")
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionData {
    pub name: String,
    pub count: usize,
    pub duration_s: f64,
    pub avg_fps: f64,
    pub low_1: Option<f64>,
    pub low_01: Option<f64>,
    pub mean_ms: f64,
    pub max_ms: f64,
    pub stability_pct: f64,
    pub gpu_c_avg: Option<f64>,
    pub gpu_c_peak: Option<f64>,
    pub cpu_c_avg: Option<f64>,
    pub cpu_c_peak: Option<f64>,
    pub gpu_load_avg: Option<f64>,
    pub cpu_load_avg: Option<f64>,
    pub vram_peak_mb: Option<u64>,
    pub ram_peak_mb: Option<u64>,
    pub power_is_battery: bool,
    pub power_w_avg: Option<f64>,
    pub power_w_peak: Option<f64>,
    pub fps_per_watt: Option<f64>,
    pub bat_start_pct: Option<u8>,
    pub bat_end_pct: Option<u8>,
    pub bat_drain_pct_hr: Option<f64>,
    pub est_battery_h: Option<f64>,
    pub stutters: usize,
    pub skipped_rows: usize,
    pub source_changes: usize,
    pub throttle_frames: usize,
    pub bins: Vec<Bin>,
    pub events: Vec<Event>,
}

pub fn diagnose_bin(b: &Bin) -> (&'static str, &'static str) {
    if b.throttling {
        ("CPU thermal throttling", "Тепловой троттлинг CPU")
    } else if b.background_sdk {
        ("Background SDK · check FPS", "SDK в фоне · проверьте FPS")
    } else if b.source_change {
        ("Capture source handoff", "Смена источника захвата")
    } else if b.gpu_c.is_some_and(|c| c >= 88.0) {
        ("GPU temp >= 88 °C", "Нагрев GPU >= 88 °C")
    } else if b.cpu_c.is_some_and(|c| c >= 90.0) {
        ("CPU temp >= 90 °C", "Нагрев CPU >= 90 °C")
    } else if b.gpu_load.is_some_and(|g| g >= 95.0) {
        ("GPU-bound (>= 95%)", "Упор в GPU (>= 95%)")
    } else if b.cpu_load.is_some_and(|c| c >= 85.0)
        || (b.stutter
            && b.gpu_load.is_some_and(|g| g < 80.0)
            && b.cpu_load.is_some_and(|c| c >= 40.0))
    {
        ("CPU bottleneck", "Упор в CPU")
    } else if b.stutter {
        ("Frame spike", "Фриз кадра")
    } else if b.gpu_load.is_some() || b.cpu_load.is_some() {
        ("Smooth frame pacing", "Ровное время кадра")
    } else {
        (
            "Timing only (no telemetry)",
            "Только кадры (без телеметрии)",
        )
    }
}

fn recording_name(stem: &str) -> Option<(u64, Option<&str>)> {
    let mut parts = stem.strip_prefix("frames-")?.splitn(3, '-');
    let ns = parts.next()?.parse().ok()?;
    parts.next()?.parse::<u32>().ok()?;
    Some((ns, parts.next()))
}

pub fn session_label(path: &Path) -> (String, String) {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    if let Some((ns, name)) = recording_name(&stem) {
        let game = name
            .filter(|n| !n.is_empty())
            .map(|n| n.to_string())
            .or_else(|| {
                fs::read_to_string(path.with_extension("game.txt"))
                    .ok()
                    .map(|name| name.trim().to_owned())
            })
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| crate::locale::tr("Unknown game", "Неизвестная игра").to_owned());
        let ticks = ns / 100 + 116444736000000000;
        use windows_sys::Win32::{
            Foundation::{FILETIME, SYSTEMTIME},
            System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
        };
        let ft = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut utc = SYSTEMTIME::default();
        let mut local = SYSTEMTIME::default();
        let time = if unsafe {
            FileTimeToSystemTime(&ft, &mut utc) != 0
                && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) != 0
        } {
            format!(
                "{:02}.{:02}.{} {:02}:{:02}",
                local.wDay, local.wMonth, local.wYear, local.wHour, local.wMinute
            )
        } else {
            "—".to_owned()
        };
        (game, time)
    } else {
        (stem.into_owned(), "CSV".to_owned())
    }
}

pub fn list_sessions(folder: &Path) -> Vec<PathBuf> {
    let dir = folder.join("benchmarks");
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut entries: Vec<(SystemTime, String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_file()
                || !p
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
            {
                return None;
            }
            let modified = e
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let name = p
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let started = p
                .file_stem()
                .and_then(|v| v.to_str())
                .and_then(recording_name)
                .and_then(|(ns, _)| {
                    SystemTime::UNIX_EPOCH.checked_add(std::time::Duration::from_nanos(ns))
                })
                .unwrap_or(modified);
            Some((started, name, p))
        })
        .collect();
    entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));

    entries.into_iter().map(|(_, _, p)| p).collect()
}

struct FrameRow {
    t_s: f64,
    ms: f64,
    source_change: bool,
    background_sdk: bool,
    source: String,
    cpu_load: Option<f64>,
    gpu_load: Option<f64>,
    cpu_c: Option<f64>,
    gpu_c: Option<f64>,
    cpu_mhz: Option<u32>,
    gpu_mhz: Option<f64>,
    ram_mb: Option<u64>,
    vram_mb: Option<u64>,
    power_w: Option<f64>,
    bat_w: Option<f64>,
    bat_pct: Option<u8>,
    display_latency_ms: Option<f64>,
    input_latency_ms: Option<f64>,
    bat_wh: Option<f64>,
    bat_rem_s: Option<u32>,
    throttling: bool,
}

fn col_opt_f64(row: &csv::StringRecord, idx: Option<usize>) -> Option<f64> {
    idx.and_then(|i| row.get(i))
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

fn col_opt_u64(row: &csv::StringRecord, idx: Option<usize>) -> Option<u64> {
    idx.and_then(|i| row.get(i))
        .and_then(|s| s.trim().parse::<u64>().ok())
}

fn avg_opt<I: Iterator<Item = f64>>(it: I) -> Option<f64> {
    let (mut sum, mut n) = (0.0, 0usize);
    for v in it {
        sum += v;
        n += 1;
    }
    if n > 0 { Some(sum / n as f64) } else { None }
}

fn avg_opt_u64<I: Iterator<Item = u64>>(it: I) -> Option<u64> {
    let (mut sum, mut n) = (0u128, 0u128);
    for v in it {
        sum += u128::from(v);
        n += 1;
    }
    (n > 0).then(|| (sum / n) as u64)
}

pub fn load_session(path: &Path) -> io::Result<SessionData> {
    let mut rdr = csv::ReaderBuilder::new().flexible(true).from_path(path)?;
    let headers = rdr.headers()?.clone();
    let find = |candidates: &[&str]| {
        headers.iter().position(|h| {
            let trimmed = h.trim();
            candidates.iter().any(|c| trimmed.eq_ignore_ascii_case(c))
        })
    };
    let ms_col =
        find(&["frame_ms", "msbetweenpresents", "frametime"]).ok_or(io::ErrorKind::InvalidData)?;
    let src_col = find(&["source"]);
    let focus_col = find(&["foreground_at_poll"]);
    let cpu_load_col = find(&["cpu_load"]);
    let gpu_load_col = find(&["gpu_load"]);
    let cpu_c_col = find(&["cpu_c"]);
    let gpu_c_col = find(&["gpu_c"]);
    let cpu_mhz_col = find(&["cpu_mhz"]);
    let gpu_mhz_col = find(&["gpu_mhz"]);
    let ram_mb_col = find(&["ram_mb"]);
    let vram_mb_col = find(&["vram_mb"]);
    let throt_col = find(&["throttling"]);
    let cpu_w_col = find(&["cpu_w"]);
    let gpu_w_col = find(&["gpu_w"]);
    let bat_pct_col = find(&["bat_pct"]);
    let bat_w_col = find(&["bat_w"]);
    let bat_wh_col = find(&["bat_wh"]);
    let bat_rem_s_col = find(&["bat_rem_s"]);
    let display_latency_col = find(&["display_latency_ms"]);
    let input_latency_col = find(&["input_latency_ms"]);

    let mut rows = Vec::new();
    let mut times = Vec::new();
    let mut total_ms = 0.0;
    let mut previous = String::new();
    let mut source_changes = 0usize;
    let mut skipped_rows = 0usize;
    let mut throttle_frames = 0usize;
    let mut rec = csv::StringRecord::new();

    loop {
        match rdr.read_record(&mut rec) {
            Ok(false) => break,
            Err(e) => {
                if e.is_io_error() {
                    return Err(e.into());
                }
                skipped_rows += 1;
                continue;
            }
            Ok(true) => {}
        }
        let Some(ms) = rec
            .get(ms_col)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
        else {
            skipped_rows += 1;
            continue;
        };
        let src = src_col
            .and_then(|c| rec.get(c))
            .map(|s| s.trim().to_owned())
            .unwrap_or_default();
        let mut source_change = false;
        if !rows.is_empty() && !src.is_empty() && src != previous {
            source_change = true;
            source_changes += 1;
        }
        if !src.is_empty() {
            previous.clear();
            previous.push_str(&src);
        }
        let throttling = throt_col
            .and_then(|c| rec.get(c))
            .is_some_and(|v| matches!(v.trim(), "1" | "true"));
        if throttling {
            throttle_frames += 1;
        }
        let cpu_w = col_opt_f64(&rec, cpu_w_col).filter(|&w| w >= 0.0);
        let gpu_w = col_opt_f64(&rec, gpu_w_col).filter(|&w| w >= 0.0);
        let bat_w = col_opt_f64(&rec, bat_w_col).filter(|&w| w > 0.0);
        let power_w = bat_w.or(match (cpu_w, gpu_w) {
            (Some(c), Some(g)) => Some(c + g),
            (Some(c), None) => Some(c),
            (None, Some(g)) => Some(g),
            (None, None) => None,
        });
        let bat_pct = col_opt_u64(&rec, bat_pct_col)
            .filter(|&p| p <= 100)
            .map(|p| p as u8);
        let bat_wh = col_opt_f64(&rec, bat_wh_col).filter(|&v| v > 0.0);
        let bat_rem_s = col_opt_u64(&rec, bat_rem_s_col)
            .filter(|&v| v > 0)
            .and_then(|v| u32::try_from(v).ok());
        total_ms += ms;
        times.push(ms);
        rows.push(FrameRow {
            t_s: total_ms / 1000.0,
            ms,
            source_change,
            background_sdk: src == "PresentMon SDK"
                && focus_col.and_then(|c| rec.get(c)) == Some("0"),
            source: src,
            cpu_load: col_opt_f64(&rec, cpu_load_col),
            gpu_load: col_opt_f64(&rec, gpu_load_col),
            cpu_c: col_opt_f64(&rec, cpu_c_col),
            gpu_c: col_opt_f64(&rec, gpu_c_col),
            cpu_mhz: col_opt_u64(&rec, cpu_mhz_col).map(|v| v as u32),
            gpu_mhz: col_opt_f64(&rec, gpu_mhz_col),
            ram_mb: col_opt_u64(&rec, ram_mb_col),
            vram_mb: col_opt_u64(&rec, vram_mb_col),
            power_w,
            bat_w,
            bat_pct,
            bat_wh,
            bat_rem_s,
            display_latency_ms: col_opt_f64(&rec, display_latency_col)
                .filter(|v| *v > 0. && *v <= 5000.),
            input_latency_ms: col_opt_f64(&rec, input_latency_col)
                .filter(|v| *v > 0. && *v <= 5000.),
            throttling,
        });
    }

    let count = rows.len();
    if count == 0 || !total_ms.is_finite() || total_ms <= 0.0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let duration_s = total_ms / 1000.0;
    let mean_ms = total_ms / count as f64;
    let avg_fps = 1000.0 / mean_ms;
    let stutter_limit = (mean_ms * 2.0).max(25.0);
    let stutters = times.iter().filter(|&&v| v >= stutter_limit).count();
    let steady_limit = (mean_ms / 0.9).max(mean_ms + 1.5);
    let steady = times.iter().filter(|&&v| v <= steady_limit).count();
    let stability_pct = 100.0 * steady as f64 / count as f64;
    let gpu_c_avg = avg_opt(rows.iter().filter_map(|r| r.gpu_c));
    let gpu_c_peak = rows.iter().filter_map(|r| r.gpu_c).reduce(f64::max);
    let cpu_c_avg = avg_opt(rows.iter().filter_map(|r| r.cpu_c));
    let cpu_c_peak = rows.iter().filter_map(|r| r.cpu_c).reduce(f64::max);
    let gpu_load_avg = avg_opt(rows.iter().filter_map(|r| r.gpu_load));
    let cpu_load_avg = avg_opt(rows.iter().filter_map(|r| r.cpu_load));
    let vram_peak_mb = rows.iter().filter_map(|r| r.vram_mb).max();
    let ram_peak_mb = rows.iter().filter_map(|r| r.ram_mb).max();
    let power_is_battery = rows.iter().any(|r| r.bat_w.is_some());
    let bat_w_avg = avg_opt(rows.iter().filter_map(|r| r.bat_w));
    let (power_w_avg, power_w_peak) = if power_is_battery {
        (
            bat_w_avg,
            rows.iter().filter_map(|r| r.bat_w).reduce(f64::max),
        )
    } else {
        (
            avg_opt(rows.iter().filter_map(|r| r.power_w)),
            rows.iter().filter_map(|r| r.power_w).reduce(f64::max),
        )
    };
    let fps_per_watt = power_w_avg.filter(|&w| w >= 0.5).map(|w| avg_fps / w);
    let bat_start_pct = rows.iter().find_map(|r| r.bat_pct);
    let bat_end_pct = rows.iter().rev().find_map(|r| r.bat_pct);
    let bat_drain_pct_hr = bat_start_pct.zip(bat_end_pct).and_then(|(s, e)| {
        (duration_s >= 30.0 && s > e).then(|| f64::from(s - e) / (duration_s / 3600.0))
    });
    let est_battery_h = rows
        .iter()
        .rev()
        .find_map(|r| r.bat_wh)
        .zip(bat_w_avg.filter(|&w| w >= 0.5))
        .map(|(wh, w)| wh / w)
        .or_else(|| {
            bat_end_pct
                .zip(bat_drain_pct_hr.filter(|&d| d >= 0.5))
                .map(|(pct, drain)| f64::from(pct) / drain)
        })
        .or_else(|| {
            rows.iter()
                .rev()
                .find_map(|r| r.bat_rem_s)
                .map(|sec| f64::from(sec) / 3600.0)
        });

    let n_low_1 = count.div_ceil(100);
    let k_1 = count - n_low_1;
    times.select_nth_unstable_by(k_1, f64::total_cmp);
    let low_1 = (count >= 100).then(|| {
        let worst = &times[k_1..];
        1000.0 * worst.len() as f64 / worst.iter().sum::<f64>()
    });
    let n_low_01 = count.div_ceil(1000);
    let k_01 = count - n_low_01;
    times.select_nth_unstable_by(k_01, f64::total_cmp);
    let worst_01 = &times[k_01..];
    let low_01 =
        (count >= 1000).then(|| 1000.0 * worst_01.len() as f64 / worst_01.iter().sum::<f64>());
    let max_ms = worst_01.iter().copied().fold(0.0_f64, f64::max);

    let num_bins = count.min(MAX_BINS);
    let mut bins = Vec::with_capacity(num_bins);
    for b in 0..num_bins {
        let lo = b * count / num_bins;
        let hi = ((b + 1) * count / num_bins).max(lo + 1);
        let slice = &rows[lo..hi];
        let avg_bin_ms = slice.iter().map(|r| r.ms).sum::<f64>() / slice.len() as f64;
        let max_bin_ms = slice.iter().map(|r| r.ms).fold(0.0_f64, f64::max);
        let source = slice
            .iter()
            .rev()
            .find(|r| !r.source.is_empty())
            .map(|r| r.source.clone())
            .unwrap_or_default();
        bins.push(Bin {
            t_s: slice.last().map_or(0.0, |r| r.t_s),
            avg_ms: avg_bin_ms,
            max_ms: max_bin_ms,
            cpu_load: avg_opt(slice.iter().filter_map(|r| r.cpu_load)),
            gpu_load: avg_opt(slice.iter().filter_map(|r| r.gpu_load)),
            cpu_c: avg_opt(slice.iter().filter_map(|r| r.cpu_c)),
            gpu_c: avg_opt(slice.iter().filter_map(|r| r.gpu_c)),
            cpu_mhz: avg_opt_u64(slice.iter().filter_map(|r| r.cpu_mhz.map(u64::from)))
                .map(|v| v as u32),
            gpu_mhz: avg_opt(slice.iter().filter_map(|r| r.gpu_mhz)),
            ram_mb: avg_opt_u64(slice.iter().filter_map(|r| r.ram_mb)),
            vram_mb: avg_opt_u64(slice.iter().filter_map(|r| r.vram_mb)),
            power_w: avg_opt(slice.iter().filter_map(|r| r.power_w)),
            bat_w: avg_opt(slice.iter().filter_map(|r| r.bat_w)),
            bat_pct: avg_opt(slice.iter().filter_map(|r| r.bat_pct.map(f64::from))),
            display_latency_ms: avg_opt(slice.iter().filter_map(|r| r.display_latency_ms)),
            input_latency_ms: avg_opt(slice.iter().filter_map(|r| r.input_latency_ms)),
            stutter: max_bin_ms >= stutter_limit,
            source_change: slice.iter().any(|r| r.source_change),
            background_sdk: slice.iter().any(|r| r.background_sdk),
            throttling: slice.iter().any(|r| r.throttling),
            source,
        });
    }

    let mut candidates: Vec<(usize, u8, f64, Event)> = Vec::new();
    for (idx, bin) in bins.iter().enumerate() {
        let (kind, priority) = if bin.throttling {
            (EventKind::Throttle, 3)
        } else if bin.source_change {
            (EventKind::SourceSwitch, 2)
        } else if bin.stutter {
            (EventKind::Stutter, 1)
        } else {
            continue;
        };
        let (cause_en, cause_ru) = diagnose_bin(bin);
        candidates.push((
            idx,
            priority,
            bin.max_ms,
            Event {
                bin_index: idx,
                t_s: bin.t_s,
                frame_ms: bin.max_ms,
                kind,
                cause_en,
                cause_ru,
            },
        ));
    }
    candidates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.2.total_cmp(&a.2)));
    let mut events: Vec<Event> = Vec::new();
    for (idx, _, _, ev) in candidates {
        if events
            .iter()
            .any(|kept| kept.kind == ev.kind && kept.bin_index.abs_diff(idx) < 3)
        {
            continue;
        }
        events.push(ev);
        if events.len() == 4 {
            break;
        }
    }
    events.sort_by_key(|e| e.bin_index);

    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());

    Ok(SessionData {
        name,
        count,
        duration_s,
        avg_fps,
        low_1,
        low_01,
        mean_ms,
        max_ms,
        stability_pct,
        gpu_c_avg,
        gpu_c_peak,
        cpu_c_avg,
        cpu_c_peak,
        gpu_load_avg,
        cpu_load_avg,
        vram_peak_mb,
        ram_peak_mb,
        power_is_battery,
        power_w_avg,
        power_w_peak,
        fps_per_watt,
        bat_start_pct,
        bat_end_pct,
        bat_drain_pct_hr,
        est_battery_h,
        stutters,
        skipped_rows,
        source_changes,
        throttle_frames,
        bins,
        events,
    })
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameMetric {
    #[default]
    Fps,
    Mean,
    Peak,
}
impl FrameMetric {
    pub fn value(self, bin: &Bin) -> f64 {
        match self {
            Self::Fps => 1000.0 / bin.avg_ms.max(0.1),
            Self::Mean => bin.avg_ms,
            Self::Peak => bin.max_ms,
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::Fps => Self::Mean,
            Self::Mean => Self::Peak,
            Self::Peak => Self::Fps,
        }
    }
}

#[derive(Default)]
pub struct AnalyzerState {
    pub active: bool,
    pub files: Vec<PathBuf>,
    pub labels: Vec<(String, String, usize)>,
    pub selected: usize,
    pub compare: Option<usize>,
    pub session: Option<SessionData>,
    pub other: Option<SessionData>,
    pub cursor: usize,
    pub pinned: bool,
    pub metric: FrameMetric,
    pub chart_mode: ChartMode,
    pub revision: u64,
}

impl AnalyzerState {
    pub fn refresh(&mut self, folder: &Path) {
        let prev_a = self.files.get(self.selected).cloned();
        let prev_b = self.compare.and_then(|i| self.files.get(i).cloned());
        self.files = list_sessions(folder);
        let mut counts = std::collections::HashMap::new();
        self.labels = self
            .files
            .iter()
            .rev()
            .map(|p| {
                let (game, time) = session_label(p);
                let count = counts.entry(game.to_lowercase()).or_insert(0);
                *count += 1;
                (game, time, *count)
            })
            .collect();
        self.labels.reverse();
        self.selected = prev_a
            .and_then(|p| self.files.iter().position(|x| x == &p))
            .unwrap_or(0);
        self.compare = prev_b
            .and_then(|p| self.files.iter().position(|x| x == &p))
            .filter(|&i| i != self.selected);
        self.reload();
    }

    pub fn select(&mut self, index: usize) {
        if index < self.files.len() {
            self.selected = index;
            if self.compare == Some(index) {
                self.compare = None;
            }
            self.reload();
        }
    }

    pub fn toggle_compare(&mut self) {
        if self.files.len() < 2 || self.compare.is_some() {
            self.compare = None;
            self.other = None;
        } else {
            let next = (self.selected + 1) % self.files.len();
            self.compare = Some(next);
            self.other = load_session(&self.files[next]).ok();
        }
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn toggle_pin(&mut self) {
        self.pinned = !self.pinned;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn set_cursor(&mut self, idx: usize) {
        if let Some(s) = &self.session
            && !s.bins.is_empty()
        {
            let next = idx.min(s.bins.len() - 1);
            if self.cursor != next {
                self.cursor = next;
                self.revision = self.revision.wrapping_add(1);
            }
        }
    }

    pub fn step_session(&mut self, delta: isize) {
        if self.files.len() <= 1 {
            return;
        }
        let len = self.files.len() as isize;
        let next = (self.selected as isize + delta).rem_euclid(len) as usize;
        self.select(next);
    }

    pub fn toggle_chart_mode(&mut self) {
        self.chart_mode = match self.chart_mode {
            ChartMode::Thermal => ChartMode::Power,
            ChartMode::Power => ChartMode::Latency,
            ChartMode::Latency => ChartMode::Thermal,
        };
        self.revision = self.revision.wrapping_add(1);
    }

    fn reload(&mut self) {
        self.pinned = false;
        self.session = self
            .files
            .get(self.selected)
            .and_then(|p| load_session(p).ok());
        self.other = self.compare.and_then(|i| load_session(&self.files[i]).ok());
        self.cursor = self
            .session
            .as_ref()
            .and_then(|s| {
                s.events
                    .first()
                    .map(|e| e.bin_index)
                    .or_else(|| (!s.bins.is_empty()).then_some(0))
            })
            .unwrap_or(0);
        self.revision = self.revision.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_legacy_and_telemetry_csvs_with_events_and_diagnosis() {
        let dir = std::env::temp_dir().join(format!("FastestMon-analysis-{}", std::process::id()));
        let bench = dir.join("benchmarks");
        fs::create_dir_all(&bench).unwrap();

        let legacy = bench.join("frames-1000-10.csv");
        let mut s = String::from("pid,source,frame,frame_ms\n");
        for i in 1..=120 {
            let ms = if i == 60 { 42.0 } else { 10.0 };
            s.push_str(&format!("10,DXGI ETW,{i},{ms}\n"));
        }
        fs::write(&legacy, s).unwrap();
        let d_legacy = load_session(&legacy).unwrap();
        assert_eq!(d_legacy.count, 120);
        assert_eq!(d_legacy.stutters, 1);
        assert_eq!(d_legacy.max_ms, 42.0);
        assert!((d_legacy.low_1.unwrap() - (2000.0 / 52.0)).abs() < 0.01);
        assert_eq!(d_legacy.bins.len(), 120);
        assert!(d_legacy.bins[59].stutter);
        assert_eq!(
            diagnose_bin(&d_legacy.bins[0]).0,
            "Timing only (no telemetry)"
        );

        let rich = bench.join("frames-2000-20.csv");
        let mut r = String::from(
            "pid,source,frame,frame_ms,cpu_load,gpu_load,cpu_c,gpu_c,cpu_mhz,gpu_mhz,ram_mb,vram_mb,throttling\n",
        );
        for i in 1..=200 {
            let (src, ms, cpu, gpu, cc, gc, cm, gm, th) = match i {
                50 => ("DXGI ETW", 55.0, 92.0, 65.0, 91.0, 70.0, 4200, 2100, 1),
                120..=200 => (
                    "PresentMon",
                    if i == 120 { 32.0 } else { 8.0 },
                    25.0,
                    97.0,
                    60.0,
                    72.0,
                    4600,
                    2500,
                    0,
                ),
                _ => ("DXGI ETW", 8.0, 20.0, 70.0, 58.0, 66.0, 4500, 2400, 0),
            };
            r.push_str(&format!(
                "20,{src},{i},{ms},{cpu},{gpu},{cc},{gc},{cm},{gm},8192,3072,{th}\n"
            ));
        }
        fs::write(&rich, r).unwrap();

        let mut st = AnalyzerState::default();
        st.refresh(&dir);
        assert_eq!(st.files.len(), 2);
        let s_rich = st.session.as_ref().unwrap();
        assert_eq!(s_rich.count, 200);
        assert!(s_rich.stability_pct > 90.0 && s_rich.stability_pct <= 100.0);
        assert_eq!(s_rich.vram_peak_mb, Some(3072));
        assert_eq!(s_rich.ram_peak_mb, Some(8192));
        assert!(s_rich.cpu_c_peak.unwrap() >= 85.0);
        assert!(s_rich.gpu_c_peak.unwrap() >= 66.0);
        assert_eq!(s_rich.source_changes, 1);
        assert_eq!(s_rich.throttle_frames, 1);
        assert!(!s_rich.events.is_empty());
        assert!(s_rich.events.iter().any(|e| e.kind == EventKind::Throttle));
        assert!(
            s_rich
                .events
                .iter()
                .any(|e| e.kind == EventKind::SourceSwitch)
        );

        st.toggle_compare();
        assert!(st.other.is_some());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn diagnose_covers_every_cause() {
        let mut b = Bin {
            background_sdk: false,
            t_s: 1.0,
            avg_ms: 10.0,
            max_ms: 10.0,
            cpu_load: Some(20.0),
            gpu_load: Some(70.0),
            cpu_c: Some(55.0),
            gpu_c: Some(62.0),
            cpu_mhz: Some(4500),
            gpu_mhz: Some(2400.0),
            ram_mb: Some(8000),
            vram_mb: Some(3000),
            power_w: Some(45.0),
            bat_w: None,
            display_latency_ms: None,
            input_latency_ms: None,
            bat_pct: None,
            stutter: false,
            source_change: false,
            throttling: false,
            source: "DXGI ETW".into(),
        };
        assert!(diagnose_bin(&b).0.contains("Smooth"));
        b.stutter = true;
        assert!(diagnose_bin(&b).0.contains("spike"));
        b.cpu_load = Some(50.0);
        assert!(diagnose_bin(&b).0.contains("CPU bottleneck"));
        b.gpu_load = Some(98.0);
        assert!(diagnose_bin(&b).0.contains("GPU-bound"));
        b.cpu_c = Some(92.0);
        assert!(diagnose_bin(&b).0.contains("CPU temp"));
        b.gpu_c = Some(89.0);
        assert!(diagnose_bin(&b).0.contains("GPU temp"));
        b.source_change = true;
        assert!(diagnose_bin(&b).0.contains("source handoff"));
        b.throttling = true;
        assert!(diagnose_bin(&b).0.contains("throttling"));
    }

    #[test]
    fn optional_latency_columns_keep_missing_data_missing() {
        let dir = std::env::temp_dir().join(format!("FastestMon-latency-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("sample.csv");
        fs::write(&p,"pid,source,frame,frame_ms,display_latency_ms,input_latency_ms\n1,DXGI ETW,1,10,12.5,\n1,DXGI ETW,2,10,NaN,-1\n1,DXGI ETW,3,10,20,30\n").unwrap();
        let data = load_session(&p).unwrap();
        assert_eq!(data.bins[0].display_latency_ms, Some(12.5));
        assert_eq!(data.bins[0].input_latency_ms, None);
        assert_eq!(data.bins[1].display_latency_ms, None);
        assert_eq!(data.bins[1].input_latency_ms, None);
        assert_eq!(data.bins[2].input_latency_ms, Some(30.));
        assert!(data.bins.iter().all(|b| !b.background_sdk));
        fs::write(&p,"pid,source,frame,frame_ms,foreground_at_poll\n1,DXGI ETW,1,10,0\n1,PresentMon SDK,2,10,0\n1,PresentMon SDK,3,10,1\n1,PresentMon SDK,4,10,\n").unwrap();
        let data = load_session(&p).unwrap();
        assert_eq!(
            data.bins
                .iter()
                .map(|b| b.background_sdk)
                .collect::<Vec<_>>(),
            [false, true, false, false]
        );
        assert_eq!(diagnose_bin(&data.bins[1]).0, "Background SDK · check FPS");
        fs::remove_file(p).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn only_native_recordings_override_file_time() {
        assert_eq!(recording_name("run-2026-12"), None);
        assert_eq!(recording_name("frames-2026-export"), None);
        assert_eq!(recording_name("frames-123-42"), Some((123, None)));
        assert_eq!(
            recording_name("frames-123-42-тест-2"),
            Some((123, Some("тест-2")))
        );
    }

    #[test]
    fn utf8_filename_bad_rows_and_stutter_threshold_are_consistent() {
        let utf8 = Path::new("frames-тест123-42.csv");
        assert_eq!(
            session_label(utf8),
            ("frames-тест123-42".to_owned(), "CSV".to_owned())
        );

        let dir =
            std::env::temp_dir().join(format!("FastestMon-analysis-edge-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("frames-тест123-42.csv");
        let mut body = String::from("pid,source,frame,frame_ms\n");
        body.push_str("42,DXGI ETW,1,invalid\n");
        body.push_str("42,DXGI ETW,2,-5.0\n");
        for i in 3..=122 {
            // mean_ms will be ~20ms -> stutter_limit ~40ms, so 30ms is not counted
            // while 60ms is counted consistently across stutters and bins.
            let ms = if i == 50 {
                60.0
            } else if i == 60 {
                30.0
            } else {
                20.0
            };
            body.push_str(&format!("42,DXGI ETW,{i},{ms}\n"));
        }
        body.push_str("42,DXGI ETW,123\n");
        fs::write(&file, body).unwrap();

        let loaded = load_session(&file).unwrap();
        assert_eq!(loaded.count, 120);
        assert_eq!(loaded.skipped_rows, 3);
        assert_eq!(loaded.stutters, 1);
        assert_eq!(loaded.bins.iter().filter(|b| b.stutter).count(), 1);
        assert!(!loaded.power_is_battery);
        assert_eq!(loaded.power_w_avg, None);
        assert_eq!(loaded.est_battery_h, None);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn battery_and_power_columns_aggregate_efficiency_and_runtime() {
        let dir =
            std::env::temp_dir().join(format!("FastestMon-bat-analysis-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("frames-3000-77.csv");
        let mut body = String::from(
            "pid,source,frame,frame_ms,cpu_load,gpu_load,cpu_c,gpu_c,cpu_mhz,gpu_mhz,ram_mb,vram_mb,throttling,cpu_w,gpu_w,bat_pct,bat_w,bat_wh,bat_rem_s\n",
        );
        // 3600 frames * 10 ms = 36 s, 100 FPS average; bat drops 80 -> 78%, 25 W draw, 50 Wh left
        for i in 1..=3600 {
            let pct = if i <= 1800 { 80 } else { 78 };
            let bw = if i == 100 { 30.0 } else { 25.0 };
            body.push_str(&format!(
                "77,DXGI ETW,{i},10.0,30.0,85.0,62.0,68.0,3800,2100,10000,4000,0,10.0,11.0,{pct},{bw},50.0,7100\n"
            ));
        }
        fs::write(&file, body).unwrap();

        let s = load_session(&file).unwrap();
        assert!(s.power_is_battery);
        assert!((s.avg_fps - 100.0).abs() < 0.01);
        assert!((s.power_w_peak.unwrap() - 30.0).abs() < 0.01);
        assert!((s.power_w_avg.unwrap() - 25.0).abs() < 0.05);
        assert!((s.fps_per_watt.unwrap() - 4.0).abs() < 0.05);
        assert_eq!(s.bat_start_pct, Some(80));
        assert_eq!(s.bat_end_pct, Some(78));
        assert!((s.bat_drain_pct_hr.unwrap() - 200.0).abs() < 1.0);
        // Prefers remaining_wh / bat_w_avg (~50.0 / 25.0 = ~2.0h)
        assert!((s.est_battery_h.unwrap() - 2.0).abs() < 0.02);
        fs::remove_dir_all(&dir).unwrap();
    }
}
