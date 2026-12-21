//! Statistics use only newly accepted samples. Repainting a frame must never count it twice.
use std::{
    collections::VecDeque,
    fs::{self, File},
    io,
    io::Write,
    path::{Path, PathBuf},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::{
    Foundation::WAIT_OBJECT_0,
    System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
};
const WINDOW: usize = 3000;

#[derive(Default)]
pub struct Statistics {
    times: VecDeque<f64>,
    scratch: Vec<f64>,
    pid: u32,
    pub label: String,
    threshold: u16,
    slow: usize,
}
impl Statistics {
    pub fn configure(&mut self, threshold: u16) {
        if self.threshold != threshold {
            self.threshold = threshold;
            self.slow = self
                .times
                .iter()
                .filter(|&&ms| threshold > 0 && ms >= threshold as f64)
                .count();
        }
    }
    pub fn slow_label(&self) -> String {
        crate::local_format!(
            "≥ {} ms    {} / {}",
            "≥ {} мс    {} / {}",
            self.threshold,
            self.slow,
            self.times.len()
        )
    }
    pub fn selected(&self, e: &crate::config::Extra) -> String {
        let label = if self.label.is_empty() {
            crate::locale::tr("AVG —    1% —    0.1% —", "AVG —    1% —    0,1% —")
        } else {
            &self.label
        };
        label
            .split("    ")
            .zip([e.hide_avg, e.hide_one, e.hide_tenth])
            .filter_map(|(s, hidden)| (!hidden).then_some(s))
            .collect::<Vec<_>>()
            .join("    ")
    }
    /// A source handoff within the same game keeps the rolling sample
    /// window. Only a new target or an expired stream invalidates it.
    pub fn observe(&mut self, pid: u32, active: bool, fresh: &[f64]) {
        let reset = self.pid != pid || !active;
        self.pid = pid;
        self.update(fresh, reset);
    }
    pub fn update(&mut self, fresh: &[f64], reset: bool) {
        if reset {
            self.times.clear();
            self.label.clear();
            self.slow = 0;
        }
        if fresh.is_empty() {
            return;
        }
        for &v in fresh {
            if self.times.len() == WINDOW
                && self
                    .times
                    .pop_front()
                    .is_some_and(|old| self.threshold > 0 && old >= self.threshold as f64)
            {
                self.slow -= 1;
            }
            self.times.push_back(v);
            if self.threshold > 0 && v >= self.threshold as f64 {
                self.slow += 1;
            }
        }
        // Reuse storage. Only the slowest 1% need ordering for both lows.
        let sorted = &mut self.scratch;
        sorted.clear();
        sorted.extend(self.times.iter().copied());
        if sorted.len() >= 100 {
            let count = sorted.len().div_ceil(100);
            sorted.select_nth_unstable_by(count, |a, b| b.total_cmp(a));
            sorted[..count].sort_unstable_by(|a, b| b.total_cmp(a));
        }
        let fps = |v: &[f64]| 1000. * v.len() as f64 / v.iter().sum::<f64>();
        let low = |div: usize| {
            if sorted.len() < div {
                "—".to_owned()
            } else {
                format!("{:.0}", fps(&sorted[..sorted.len().div_ceil(div)]))
            }
        };
        self.label = crate::local_format!(
            "AVG {:.0}    1% {}    0.1% {}",
            "AVG {:.0}    1% {}    0,1% {}",
            fps(sorted),
            low(100),
            low(1000)
        );
    }
}

pub const LATE_MS: u128 = 500;
/// Delivery gaps describe the capture pipeline. They are independent of
/// the individually timestamped intervals stored in the CSV.
#[derive(Default)]
pub struct Delivery {
    last: Option<u128>,
    pub longest: u128,
    pub delayed: u64,
    pub batches: u64,
}
impl Delivery {
    pub fn receive(&mut self, at: u128) {
        if let Some(prev) = self.last {
            let gap = at.saturating_sub(prev);
            self.longest = self.longest.max(gap);
            if gap >= LATE_MS {
                self.delayed += 1;
            }
        }
        self.last = Some(at);
        self.batches += 1;
    }
}
#[test]
fn gaps_are_between_packets_only() {
    let mut d = Delivery::default();
    for t in [2000, 2100, 2600, 3599, 3600] {
        d.receive(t);
    }
    assert_eq!((d.batches, d.delayed, d.longest), (5, 2, 999));
}
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct TelemetryRow {
    pub target_foreground: Option<bool>,
    pub fg_label: &'static str,
    pub latency: crate::service::generation::Latency,
    pub rates: Option<(f64, f64)>,
    pub cpu_load: Option<f64>,
    pub gpu_load: Option<f64>,
    pub cpu_c: Option<f64>,
    pub gpu_c: Option<f64>,
    pub cpu_mhz: Option<u32>,
    pub gpu_mhz: Option<f64>,
    pub ram_mb: Option<u64>,
    pub vram_mb: Option<u64>,
    pub gpu_shared_mib: Option<u64>,
    pub gpu_total_mib: Option<u64>,
    pub game_memory: crate::wddm::ProcessMemory,
    pub throttling: Option<bool>,
    pub cpu_w: Option<f64>,
    pub gpu_w: Option<f64>,
    pub bat_pct: Option<u8>,
    pub bat_w: Option<f64>,
    pub bat_wh: Option<f64>,
    pub bat_rem_s: Option<u32>,
}
pub struct Recording {
    start: Instant,
    delivery: Delivery,
    pub pid: u32,
    pub count: u64,
    process: Option<OwnedHandle>,
    writer: csv::Writer<File>,
    path: PathBuf,
}
impl Recording {
    #[cfg(test)]
    pub fn start(folder: &Path, pid: u32) -> io::Result<Self> {
        Self::start_named(folder, pid, "")
    }
    pub fn start_named(folder: &Path, pid: u32, game: &str) -> io::Result<Self> {
        if pid == 0 {
            return Err(io::Error::other(crate::locale::tr(
                "Select a game window to record",
                "Выберите окно игры для записи",
            )));
        }
        // A wait-only handle keeps the original process identity across PID reuse.
        // Some games disallow even this access, so manual stop remains available.
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
        let process = (!handle.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(handle) });
        let dir = folder.join("benchmarks");
        fs::create_dir_all(&dir)?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let game: String = game
            .chars()
            .filter(|c| !c.is_control() && !r#"<>:"/\|?*"#.contains(*c))
            .take(100)
            .collect();
        let suffix = if game.is_empty() {
            String::new()
        } else {
            format!("-{}", game.trim_end_matches([' ', '.']))
        };
        let path = dir.join(format!("frames-{stamp}-{pid}{suffix}.csv"));
        let file = File::create_new(&path)?;
        let mut writer = csv::Writer::from_writer(file);
        writer.write_record([
            "pid",
            "source",
            "frame",
            "frame_ms",
            "cpu_load",
            "gpu_load",
            "cpu_c",
            "gpu_c",
            "cpu_mhz",
            "gpu_mhz",
            "ram_mb",
            "vram_mb",
            "throttling",
            "cpu_w",
            "gpu_w",
            "bat_pct",
            "bat_w",
            "bat_wh",
            "bat_rem_s",
            "gpu_shared_mib",
            "gpu_total_mib",
            "game_local_bytes",
            "game_budget_bytes",
            "game_nonlocal_bytes",
            "game_evicted_bytes",
            "displayed_fps",
            "application_fps",
            "fg_mode",
            "display_latency_ms",
            "input_latency_ms",
            "foreground_at_poll",
        ])?;
        writer.flush()?;
        Ok(Self {
            pid,
            count: 0,
            start: Instant::now(),
            delivery: Delivery::default(),
            process,
            path,
            writer,
        })
    }
    pub fn ended(&self) -> bool {
        self.process.as_ref().is_some_and(|handle| unsafe {
            WaitForSingleObject(handle.as_raw_handle(), 0) == WAIT_OBJECT_0
        })
    }
    pub fn append(&mut self, source: &str, fresh: &[f64], t: TelemetryRow) -> io::Result<()> {
        if fresh.is_empty() {
            return Ok(());
        }
        self.delivery.receive(self.start.elapsed().as_millis());
        let f1 = |v: Option<f64>| {
            v.filter(|x| x.is_finite())
                .map(|x| format!("{x:.1}"))
                .unwrap_or_default()
        };
        let f0 = |v: Option<f64>| {
            v.filter(|x| x.is_finite())
                .map(|x| format!("{x:.0}"))
                .unwrap_or_default()
        };
        let cpu_load = f1(t.cpu_load);
        let gpu_load = f1(t.gpu_load);
        let cpu_c = f1(t.cpu_c);
        let gpu_c = f1(t.gpu_c);
        let cpu_mhz = t.cpu_mhz.map(|v| v.to_string()).unwrap_or_default();
        let gpu_mhz = f0(t.gpu_mhz);
        let ram_mb = t
            .ram_mb
            .filter(|&v| v > 0)
            .map(|v| v.to_string())
            .unwrap_or_default();
        let vram_mb = t.vram_mb.map(|v| v.to_string()).unwrap_or_default();
        let f2 = |v: Option<f64>| {
            v.filter(|x| x.is_finite())
                .map(|x| format!("{x:.2}"))
                .unwrap_or_default()
        };
        let throttling = t
            .throttling
            .map(|v| if v { "1" } else { "0" })
            .unwrap_or_default();
        let cpu_w = f1(t.cpu_w);
        let gpu_w = f1(t.gpu_w);
        let bat_pct = t.bat_pct.map(|v| v.to_string()).unwrap_or_default();
        let bat_w = f1(t.bat_w);
        let bat_wh = f2(t.bat_wh);
        let bat_rem_s = t.bat_rem_s.map(|v| v.to_string()).unwrap_or_default();
        let shared = t.gpu_shared_mib.map(|v| v.to_string()).unwrap_or_default();
        let total = t.gpu_total_mib.map(|v| v.to_string()).unwrap_or_default();
        let display = f2(t.rates.map(|v| v.0));
        let application = f2(t.rates.map(|v| v.1));
        let display_latency = f2(t.latency.display_ms);
        let input_latency = f2(t.latency.input_ms);
        let g = t.game_memory;
        let [local, budget, nonlocal, evicted] = [
            g.local_bytes,
            g.budget_bytes,
            g.nonlocal_bytes,
            g.evicted_bytes,
        ]
        .map(|n| n.map(|v| v.to_string()).unwrap_or_default());
        let pid = self.pid.to_string();
        for &ms in fresh {
            let idx = (self.count + 1).to_string();
            let ms_str = ms.to_string();
            self.writer.write_record([
                pid.as_str(),
                source,
                idx.as_str(),
                ms_str.as_str(),
                cpu_load.as_str(),
                gpu_load.as_str(),
                cpu_c.as_str(),
                gpu_c.as_str(),
                cpu_mhz.as_str(),
                gpu_mhz.as_str(),
                ram_mb.as_str(),
                vram_mb.as_str(),
                throttling,
                cpu_w.as_str(),
                gpu_w.as_str(),
                bat_pct.as_str(),
                bat_w.as_str(),
                bat_wh.as_str(),
                bat_rem_s.as_str(),
                shared.as_str(),
                total.as_str(),
                local.as_str(),
                budget.as_str(),
                nonlocal.as_str(),
                evicted.as_str(),
                display.as_str(),
                application.as_str(),
                t.fg_label,
                display_latency.as_str(),
                input_latency.as_str(),
                match t.target_foreground {
                    Some(true) => "1",
                    Some(false) => "0",
                    None => "",
                },
            ])?;
            self.count += 1;
        }
        self.writer.flush()
    }
    pub fn finish(mut self) -> io::Result<()> {
        self.writer.flush()?;
        self.writer.get_ref().sync_all()?;
        drop(self.writer);
        write_summary(&self.path, self.pid, self.count, &self.delivery)
    }
}

// The final report covers the entire file, independently of the rolling
// overlay. Retain only the slowest 1% while reading it back once.
#[derive(Default)]
struct MemorySummary {
    min_headroom: Option<i128>,
    max_nonlocal: Option<u64>,
    last_evicted: Option<u64>,
    evicted_delta: Option<u64>,
    reset: bool,
}
impl MemorySummary {
    fn observe(&mut self, [local, budget, nonlocal, evicted]: [Option<u64>; 4]) {
        if let (Some(used), Some(limit)) = (local, budget)
            && limit > 0
        {
            let left = i128::from(limit) - i128::from(used);
            self.min_headroom = Some(self.min_headroom.unwrap_or(left).min(left));
        }
        self.max_nonlocal = self.max_nonlocal.max(nonlocal);
        // One hardware sample may be repeated for hundreds of frame rows.
        if let Some(now) = evicted
            && let Some(old) = self.last_evicted.replace(now)
        {
            if now < old {
                self.reset = true;
                self.evicted_delta = None;
            } else if !self.reset && now != old {
                self.evicted_delta = Some(self.evicted_delta.unwrap_or(0) + (now - old));
            }
        }
    }
}
#[test]
fn memory_counters_are_not_summed_across_frames() {
    let mut m = MemorySummary::default();
    for e in [20, 20, 25, 25, 30] {
        m.observe([Some(101), Some(100), Some(7), Some(e)]);
    }
    assert_eq!(
        (m.min_headroom, m.max_nonlocal, m.evicted_delta),
        (Some(-1), Some(7), Some(10))
    );
    m.observe([None, None, None, Some(2)]);
    m.observe([None, None, None, Some(10)]);
    assert_eq!(m.evicted_delta, None);
}

fn write_summary(path: &Path, pid: u32, count: u64, delivery: &Delivery) -> io::Result<()> {
    use std::{cmp::Reverse, collections::BinaryHeap};
    let mut csv = csv::Reader::from_path(path)?;
    let headers = csv.headers()?;
    let memory_columns = [
        "game_local_bytes",
        "game_budget_bytes",
        "game_nonlocal_bytes",
        "game_evicted_bytes",
    ]
    .map(|name| headers.iter().position(|h| h == name));
    let mut memory = MemorySummary::default();
    let mut slow = BinaryHeap::new();
    let keep = count.div_ceil(100);
    let mut total = 0.;
    let mut previous = String::new();
    let mut changes = 0;
    let mut seen = 0;
    let mut row = csv::StringRecord::new();
    while csv.read_record(&mut row)? {
        let Some(ms) = row
            .get(3)
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.)
        else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        memory.observe(
            memory_columns.map(|i| i.and_then(|n| row.get(n)).and_then(|v| v.parse().ok())),
        );
        let source = &row[1];
        if source != previous {
            if seen != 0 {
                changes += 1;
            }
            previous.clear();
            previous.push_str(source);
        }
        total += ms;
        seen += 1;
        // Positive, finite IEEE-754 values retain their order as unsigned bits.
        slow.push(Reverse(ms.to_bits()));
        if slow.len() as u64 > keep {
            slow.pop();
        }
    }
    if seen != count {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let worst: Vec<f64> = slow
        .into_sorted_vec()
        .into_iter()
        .map(|Reverse(v)| f64::from_bits(v))
        .collect();
    let low = |div: u64| {
        if count < div {
            return "—".to_owned();
        }
        let n = count.div_ceil(div) as usize;
        format!("{:.2}", 1000. * n as f64 / worst[..n].iter().sum::<f64>())
    };
    let mut report = File::create_new(path.with_extension("txt"))?;
    writeln!(
        report,
        "FastestMon {}   ·   PID {pid}",
        env!("CARGO_PKG_VERSION")
    )?;
    crate::local_line!(
        report,
        "Frame intervals — {count}",
        "Интервалов кадров — {count}"
    )?;
    if count == 0 {
        crate::local_line!(
            report,
            "No frame data. Check the source and the selected process.",
            "Нет данных о кадрах. Проверьте источник и выбранный процесс."
        )?;
    } else {
        crate::local_line!(
            report,
            "Average FPS — {:.2}",
            "Средний FPS — {:.2}",
            1000. * count as f64 / total
        )?;
        writeln!(report, "1% Low — {} FPS", low(100))?;
        crate::local_line!(report, "0.1% Low — {} FPS", "0,1% Low — {} FPS", low(1000))?;
        crate::local_line!(
            report,
            "Mean frame time — {:.3} ms",
            "Среднее время кадра — {:.3} мс",
            total / count as f64
        )?;
        crate::local_line!(
            report,
            "Longest frame — {:.3} ms",
            "Самый долгий кадр — {:.3} мс",
            worst[0]
        )?;
        crate::local_line!(
            report,
            "Source changes — {changes}",
            "Смен источника — {changes}"
        )?;
        crate::local_line!(
            report,
            "Batches — {}",
            "Пакетов данных — {}",
            delivery.batches
        )?;
        if let Some(left) = memory.min_headroom {
            crate::local_line!(
                report,
                "Minimum app budget headroom — {:.2} MiB",
                "Минимальный запас бюджета игры — {:.2} МиБ",
                left as f64 / 1048576.
            )?;
        }
        if let Some(peak) = memory.max_nonlocal {
            crate::local_line!(
                report,
                "Peak app non-local memory — {:.2} MiB",
                "Пик нелокальной памяти игры — {:.2} МиБ",
                peak as f64 / 1048576.
            )?;
        }
        if let Some(delta) = memory.evicted_delta {
            crate::local_line!(
                report,
                "Observed increase in app evictions — {:.2} MiB",
                "Прирост вытеснений игры — {:.2} МиБ",
                delta as f64 / 1048576.
            )?;
        }
        if delivery.batches > 1 {
            crate::local_line!(
                report,
                "Longest delivery gap — {} ms",
                "Максимальная пауза между пакетами — {} мс",
                delivery.longest
            )?;
            crate::local_line!(
                report,
                "Gaps of {LATE_MS} ms or more — {}",
                "Пауз от {LATE_MS} мс — {}",
                delivery.delayed
            )?;
        }
        crate::local_line!(
            report,
            "Only received intervals are included. Missing intervals at source changes are excluded.",
            "Учтены только полученные интервалы. Пропуски при смене источника исключены."
        )?;
    }
    report.sync_all()
}

#[derive(Debug, Clone, PartialEq)]
#[allow(dead_code)]
pub struct CsvSummary {
    pub count: usize,
    pub avg_fps: f64,
    pub avg_ms: f64,
    pub low_1_fps: Option<f64>,
    pub low_01_fps: Option<f64>,
    pub max_ms: f64,
    pub stutters_25ms: usize,
    pub switches: usize,
}

#[allow(dead_code)]
pub fn summarize_csv(path: &Path) -> io::Result<CsvSummary> {
    let mut rdr = csv::Reader::from_path(path)?;
    let headers = rdr.headers()?.clone();
    let ms_col = headers
        .iter()
        .position(|h| {
            matches!(
                h.trim().to_ascii_lowercase().as_str(),
                "frame_ms" | "msbetweenpresents" | "frametime"
            )
        })
        .ok_or(io::ErrorKind::InvalidData)?;
    let src_col = headers
        .iter()
        .position(|h| h.trim().eq_ignore_ascii_case("source"));
    let mut times = Vec::new();
    let mut previous = String::new();
    let mut switches = 0usize;
    let mut stutters_25ms = 0usize;
    let mut total = 0.0;
    let mut row = csv::StringRecord::new();
    while rdr.read_record(&mut row)? {
        let Some(ms) = row
            .get(ms_col)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.)
        else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        if let Some(col) = src_col
            && let Some(src) = row.get(col)
        {
            if !times.is_empty() && src != previous {
                switches += 1;
            }
            previous.clear();
            previous.push_str(src);
        }
        if ms >= 25.0 {
            stutters_25ms += 1;
        }
        total += ms;
        times.push(ms);
    }
    if times.is_empty() || !total.is_finite() || total <= 0. {
        return Err(io::ErrorKind::InvalidData.into());
    }
    times.sort_unstable_by(|a, b| b.total_cmp(a));
    let count = times.len();
    let fps = |slice: &[f64]| 1000. * slice.len() as f64 / slice.iter().sum::<f64>();
    let low = |div: usize| (count >= div).then(|| fps(&times[..count.div_ceil(div)]));
    Ok(CsvSummary {
        count,
        avg_fps: 1000. * count as f64 / total,
        avg_ms: total / count as f64,
        low_1_fps: low(100),
        low_01_fps: low(1000),
        max_ms: times[0],
        stutters_25ms,
        switches,
    })
}

#[allow(dead_code)]
pub fn compare_csv(a: &Path, b: &Path) -> io::Result<String> {
    use std::fmt::Write;
    let sa = summarize_csv(a)?;
    let sb = summarize_csv(b)?;
    let name = |p: &Path| {
        p.file_name().map_or_else(
            || p.display().to_string(),
            |s| s.to_string_lossy().into_owned(),
        )
    };
    let opt = |v: Option<f64>| v.map_or("—".into(), |x| format!("{x:.2}"));
    let delta_opt = |x: Option<f64>, y: Option<f64>| match (x, y) {
        (Some(va), Some(vb)) if va > 0. => {
            format!("{:+.2}, {:+.1}%", vb - va, (vb - va) / va * 100.)
        }
        _ => "—".into(),
    };
    let mut out = String::new();
    let _ = crate::local_line!(
        out,
        "FastestMon recording comparison",
        "Сравнение замеров FastestMon"
    );
    let _ = writeln!(out, "A: {}", name(a));
    let _ = writeln!(out, "B: {}", name(b));
    let _ = crate::local_line!(
        out,
        "Frames — {} -> {} ({:+})",
        "Кадров: {} -> {} ({:+})",
        sa.count,
        sb.count,
        sb.count as isize - sa.count as isize
    );
    let _ = writeln!(
        out,
        "AVG FPS: {:.2} -> {:.2} ({:+.2}, {:+.1}%)",
        sa.avg_fps,
        sb.avg_fps,
        sb.avg_fps - sa.avg_fps,
        (sb.avg_fps - sa.avg_fps) / sa.avg_fps * 100.
    );
    let _ = writeln!(
        out,
        "1% Low FPS: {} -> {} ({})",
        opt(sa.low_1_fps),
        opt(sb.low_1_fps),
        delta_opt(sa.low_1_fps, sb.low_1_fps)
    );
    let _ = crate::local_line!(
        out,
        "0.1% Low FPS: {} -> {} ({})",
        "0,1% Low FPS: {} -> {} ({})",
        opt(sa.low_01_fps),
        opt(sb.low_01_fps),
        delta_opt(sa.low_01_fps, sb.low_01_fps)
    );
    let _ = crate::local_line!(
        out,
        "Mean frame time — {:.3} -> {:.3} ms ({:+.3} ms)",
        "Среднее время кадра: {:.3} -> {:.3} мс ({:+.3} мс)",
        sa.avg_ms,
        sb.avg_ms,
        sb.avg_ms - sa.avg_ms
    );
    let _ = crate::local_line!(
        out,
        "Max frame time — {:.3} -> {:.3} ms ({:+.3} ms)",
        "Макс. время кадра: {:.3} -> {:.3} мс ({:+.3} мс)",
        sa.max_ms,
        sb.max_ms,
        sb.max_ms - sa.max_ms
    );
    let _ = crate::local_line!(
        out,
        "Stutters >= 25 ms — {} -> {} ({:+})",
        "Статтеры >= 25 мс: {} -> {} ({:+})",
        sa.stutters_25ms,
        sb.stutters_25ms,
        sb.stutters_25ms as isize - sa.stutters_25ms as isize
    );
    let _ = crate::local_line!(
        out,
        "Source changes — {} -> {}",
        "Смен источника: {} -> {}",
        sa.switches,
        sb.switches
    );
    Ok(out)
}
#[cfg(test)]
mod report_tests {
    use super::*;
    #[test]
    fn recording_tracks_exit_and_reports_empty_capture() {
        use std::os::windows::process::CommandExt;
        let dir = std::env::temp_dir().join(format!("FastestMon-empty-{}", std::process::id()));
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "benchmark::report_tests::wait_for_parent"])
            .env("FASTESTMON_WAIT_STDIN", "1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .creation_flags(0x08000000)
            .spawn()
            .unwrap();
        let r = Recording::start(&dir, child.id()).unwrap();
        let path = r.path.clone();
        assert!(r.process.is_some() && !r.ended());
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
        assert!(r.ended());
        r.finish().unwrap();
        assert!(
            fs::read_to_string(path.with_extension("txt"))
                .unwrap()
                .contains(crate::locale::tr("No frame data", "Нет данных"))
        );
        fs::remove_file(path.with_extension("txt")).unwrap();
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir.join("benchmarks")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn wait_for_parent() {
        if std::env::var_os("FASTESTMON_WAIT_STDIN").is_some() {
            use std::io::Read;
            let _ = std::io::stdin().read(&mut [0u8; 1]);
        }
    }
    #[test]
    fn summary_covers_whole_recording() {
        let dir = std::env::temp_dir().join(format!("FastestMon-report-{}", std::process::id()));
        let mut r = Recording::start(&dir, 47).unwrap();
        let path = r.path.clone();
        r.append("DXGI ETW", &[10.; 990], TelemetryRow::default())
            .unwrap();
        r.append("PresentMon", &[20.; 9], TelemetryRow::default())
            .unwrap();
        r.append("PresentMon", &[40.], TelemetryRow::default())
            .unwrap();
        r.finish().unwrap();
        let report = fs::read_to_string(path.with_extension("txt")).unwrap();
        assert!(report.contains("1% Low — 45.45 FPS"));
        assert!(report.contains(crate::locale::tr(
            "0.1% Low — 25.00 FPS",
            "0,1% Low — 25.00 FPS"
        )));
        assert!(report.contains(crate::locale::tr(
            "Source changes — 1",
            "Смен источника — 1"
        )));
        assert!(report.contains(crate::locale::tr("Batches — 3", "Пакетов данных — 3")));
        fs::remove_file(path.with_extension("txt")).unwrap();
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir.join("benchmarks")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slow_frames_follow_window_and_threshold() {
        let mut stats = Statistics::default();
        stats.configure(33);
        stats.update(&[33., 12., 50.], false);
        assert_eq!(stats.slow, 2);
        stats.configure(50);
        assert_eq!(stats.slow, 1);
        stats.update(&[10.; WINDOW], false);
        assert_eq!(stats.slow, 0);
        let extra = crate::config::Extra {
            hide_avg: true,
            hide_tenth: true,
            ..Default::default()
        };
        assert_eq!(stats.selected(&extra), "1% 100");
        stats.update(&[55.], true);
        assert_eq!(stats.slow, 1);
    }
    #[test]
    fn lows_are_reciprocal_means_of_slowest_intervals() {
        let mut stats = Statistics::default();
        stats.update(&[10.; 990], false);
        assert_eq!(
            stats.label,
            crate::locale::tr("AVG 100    1% 100    0.1% —", "AVG 100    1% 100    0,1% —")
        );
        stats.update(&[20.; 9], false);
        stats.update(&[40.], false);
        assert_eq!(
            stats.label,
            crate::locale::tr("AVG 99    1% 45    0.1% 25", "AVG 99    1% 45    0,1% 25")
        );
        stats.update(&[], false);
        assert_eq!(stats.times.len(), 1000);
        stats.update(&[5.; WINDOW + 1], false);
        assert_eq!(stats.times.len(), WINDOW);
        assert_eq!(
            stats.label,
            crate::locale::tr(
                "AVG 200    1% 200    0.1% 200",
                "AVG 200    1% 200    0,1% 200"
            )
        );
        stats.update(&[], true);
        assert!(stats.label.is_empty());
    }
    #[test]
    fn csv_keeps_identical_intervals_and_marks_source_changes() {
        let root = std::env::temp_dir().join(format!("FastestMon-csv-{}", std::process::id()));
        let mut r = Recording::start(&root, 42).unwrap();
        r.append("DXGI ETW", &[5., 5.], TelemetryRow::default())
            .unwrap();
        r.append("DXGI ETW", &[], TelemetryRow::default()).unwrap();
        let telemetry = TelemetryRow {
            target_foreground: Some(false),
            rates: Some((88., 44.)),
            fg_label: "XeFG",
            latency: crate::service::generation::Latency {
                display_ms: Some(20.5),
                input_ms: None,
            },
            cpu_load: Some(32.5),
            gpu_load: Some(88.0),
            cpu_c: Some(61.2),
            gpu_c: Some(67.4),
            cpu_mhz: Some(4650),
            gpu_mhz: Some(2550.0),
            ram_mb: Some(12400),
            vram_mb: Some(4200),
            gpu_shared_mib: Some(700),
            gpu_total_mib: Some(4900),
            game_memory: crate::wddm::ProcessMemory {
                local_bytes: Some(123456),
                budget_bytes: Some(345678),
                nonlocal_bytes: Some(800),
                evicted_bytes: Some(0),
            },
            throttling: Some(false),
            cpu_w: Some(28.4),
            gpu_w: Some(64.2),
            bat_pct: Some(74),
            bat_w: Some(98.6),
            bat_wh: Some(44.4),
            bat_rem_s: Some(1620),
        };
        r.append("PresentMon", &[8.25], telemetry).unwrap();
        r.finish().unwrap();
        let path = fs::read_dir(root.join("benchmarks"))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().unwrap() == "csv")
            .unwrap();
        fs::remove_file(path.with_extension("txt")).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(
            text.lines().collect::<Vec<_>>(),
            [
                "pid,source,frame,frame_ms,cpu_load,gpu_load,cpu_c,gpu_c,cpu_mhz,gpu_mhz,ram_mb,vram_mb,throttling,cpu_w,gpu_w,bat_pct,bat_w,bat_wh,bat_rem_s,gpu_shared_mib,gpu_total_mib,game_local_bytes,game_budget_bytes,game_nonlocal_bytes,game_evicted_bytes,displayed_fps,application_fps,fg_mode,display_latency_ms,input_latency_ms,foreground_at_poll",
                "42,DXGI ETW,1,5,,,,,,,,,,,,,,,,,,,,,,,,,,,",
                "42,DXGI ETW,2,5,,,,,,,,,,,,,,,,,,,,,,,,,,,",
                "42,PresentMon,3,8.25,32.5,88.0,61.2,67.4,4650,2550,12400,4200,0,28.4,64.2,74,98.6,44.40,1620,700,4900,123456,345678,800,0,88.00,44.00,XeFG,20.50,,0"
            ]
        );
        let sum = summarize_csv(&path).unwrap();
        assert_eq!((sum.count, sum.switches), (3, 1));
        fs::remove_file(path).unwrap();
        fs::remove_dir(root.join("benchmarks")).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn compare_csv_computes_accurate_deltas_and_rejects_empty() {
        let dir = std::env::temp_dir().join(format!("FastestMon-cmp-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.csv");
        let b = dir.join("b.csv");
        let empty = dir.join("empty.csv");
        let mut s_a = String::from("pid,source,frame,frame_ms\n");
        let mut s_b = String::from("pid,source,frame,frame_ms\n");
        for i in 1..=100 {
            let ms_a = if i == 100 { 25.0 } else { 10.0 };
            s_a.push_str(&format!("1,DXGI ETW,{i},{ms_a}\n"));
            let ms_b = if i == 100 { 20.0 } else { 8.0 };
            let src_b = if i > 50 { "PresentMon" } else { "DXGI ETW" };
            s_b.push_str(&format!("1,{src_b},{i},{ms_b}\n"));
        }
        fs::write(&a, s_a).unwrap();
        fs::write(&b, s_b).unwrap();
        fs::write(&empty, "pid,source,frame,frame_ms\n").unwrap();
        assert!(summarize_csv(&empty).is_err());
        fs::write(&empty, "id,time,value,watts\n1,2,3,80\n").unwrap();
        assert!(summarize_csv(&empty).is_err());
        fs::write(&empty, "frame_ms,index\n10,1\n10,2\n").unwrap();
        assert_eq!(summarize_csv(&empty).unwrap().switches, 0);
        let report = compare_csv(&a, &b).unwrap();
        assert!(report.contains("1% Low FPS: 40.00 -> 50.00 (+10.00, +25.0%)"));
        assert!(report.contains(crate::locale::tr(
            "Stutters >= 25 ms — 1 -> 0 (-1)",
            "Статтеры >= 25 мс: 1 -> 0 (-1)"
        )));
        assert!(report.contains(crate::locale::tr(
            "Source changes — 0 -> 1",
            "Смен источника: 0 -> 1"
        )));
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn rolling_lows_survive_a_handoff_but_not_a_new_target() {
    let mut s = Statistics::default();
    s.observe(17, true, &[8.; 998]);
    s.observe(17, true, &[]);
    s.observe(17, true, &[16., 40.]);
    assert!(s.label.ends_with("% 25"));
    assert_eq!(s.times.len(), 1000);
    s.observe(24, true, &[10.]);
    assert_eq!(s.times.len(), 1);
    s.observe(24, false, &[]);
    assert_eq!(s.times.len(), 0);
}
#[test]
fn partial_selection_matches_a_full_sort_on_a_rolling_window() {
    let mut s = Statistics::default();
    for i in 0..80 {
        let batch = (0..57)
            .map(|j| (((i * 57 + j) * 251 % 1951) + 50) as f64 / 50.)
            .collect::<Vec<_>>();
        s.update(&batch, false);
        let mut expected = Vec::from(s.times.clone());
        expected.sort_unstable_by(|a, b| b.total_cmp(a));
        if expected.len() >= 100 {
            let n = expected.len().div_ceil(100);
            assert_eq!(expected[..n], s.scratch[..n]);
        }
    }
}
