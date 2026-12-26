use crate::{
    frames::Capture,
    metrics::Drivers,
    metrics::{Sampler, wide},
};
use serde_json::{Value, json};

pub fn compositor_above_usage(hw: &Value) -> bool {
    hw["desktop_compositors"]
        .as_array()
        .is_some_and(|rows| rows.iter().any(|row| row["above_adapter_total"] == true))
}
use std::{
    process::{Command, Stdio},
    ptr::null_mut,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::{FILETIME, LPARAM, RECT},
        Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO},
        System::{ProcessStatus::*, Registry::*, Threading::*},
        UI::{
            HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, GetDpiForSystem,
                MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext,
            },
            WindowsAndMessaging::*,
        },
    },
    core::BOOL,
};

fn registry(path: &str, key: &str) -> Option<String> {
    let mut data = [0u16; 256];
    let mut bytes = 512;
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(path).as_ptr(),
            wide(key).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            data.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    (rc == 0).then(|| {
        String::from_utf16_lossy(&data[..data.iter().position(|x| *x == 0).unwrap_or(data.len())])
            .trim()
            .to_owned()
    })
}
fn fits_work_area(work_w: i32, work_h: i32, dpi: u32) -> bool {
    if work_w <= 0 || work_h <= 0 || dpi == 0 {
        return false;
    }
    let margin = 10.min(work_w.min(work_h).max(0) / 4);
    [(240, 140), (300, 400), (312, 460), (976, 646)]
        .into_iter()
        .all(|(w, h)| {
            let scale = (dpi as f64 / 96.0)
                .min((work_w - 2 * margin) as f64 / w as f64)
                .min((work_h - 2 * margin) as f64 / h as f64);
            let sw = ((w as f64 * scale) as i32).max(1);
            let sh = ((h as f64 * scale) as i32).max(1);
            scale > 0.0 && sw <= work_w && sh <= work_h
        })
}
fn displays() -> Vec<Value> {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(monitor, &mut info) } != 0 {
            let (mut dx, mut dy) = (0, 0);
            if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) } != 0
                || dx == 0
            {
                dx = unsafe { GetDpiForSystem() };
            }
            let mw = info.rcMonitor.right - info.rcMonitor.left;
            let mh = info.rcMonitor.bottom - info.rcMonitor.top;
            let ww = info.rcWork.right - info.rcWork.left;
            let wh = info.rcWork.bottom - info.rcWork.top;
            let primary = info.dwFlags & MONITORINFOF_PRIMARY != 0;
            let entries = unsafe { &mut *(data as *mut Vec<(i32, i32, Value)>) };
            entries.push((
                info.rcWork.left,
                info.rcWork.top,
                json!({
                    "width": mw,
                    "height": mh,
                    "work_width": ww,
                    "work_height": wh,
                    "dpi": dx,
                    "primary": primary,
                    "overlay_fit": fits_work_area(ww, wh, dx),
                }),
            ));
        }
        1
    }
    let mut entries = Vec::<(i32, i32, Value)>::new();
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            std::ptr::null(),
            Some(collect),
            std::ptr::from_mut(&mut entries) as LPARAM,
        );
    }
    entries.sort_by_key(|(left, top, _)| (*left, *top));
    entries.into_iter().map(|(_, _, v)| v).collect()
}
fn system() -> Value {
    let nt = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let mut drivers = vec![];
    for i in 0..32 {
        let path = format!(
            r"SYSTEM\CurrentControlSet\Control\Class\{{4d36e968-e325-11ce-bfc1-08002be10318}}\{i:04}"
        );
        if let Some(version) = registry(&path, "DriverVersion") {
            drivers.push(json!({"model":registry(&path,"DriverDesc"),"driver":version}));
        }
    }
    let portable = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("portable.flag").exists()))
        .unwrap_or(false);
    json!({"windows_build":registry(nt,"CurrentBuildNumber"),"release":registry(nt,"DisplayVersion"),
 "cpu":registry(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0","ProcessorNameString"),
 "logical_processors":unsafe{GetActiveProcessorCount(0xffff)},"display_driver_entries":drivers,
 "monitors":unsafe{GetSystemMetrics(SM_CMONITORS)},"primary_px":unsafe{[GetSystemMetrics(SM_CXSCREEN),GetSystemMetrics(SM_CYSCREEN)]},
 "remote_session":unsafe{GetSystemMetrics(SM_REMOTESESSION)!=0},"portable":portable,
 "displays":displays()})
}
fn usage(seconds: f64) -> Value {
    unsafe {
        let p = GetCurrentProcess();
        let mut a = FILETIME::default();
        let mut b = a;
        let mut k = a;
        let mut u = a;
        let ticks = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) + t.dwLowDateTime as u64;
        let cpu = (GetProcessTimes(p, &mut a, &mut b, &mut k, &mut u) != 0).then(|| {
            (ticks(k) + ticks(u)) as f64
                / 1e5
                / seconds
                / GetActiveProcessorCount(0xffff).max(1) as f64
        });
        let mut m = PROCESS_MEMORY_COUNTERS::default();
        let ok = K32GetProcessMemoryInfo(p, &mut m, size_of_val(&m) as u32) != 0;
        json!({"cpu_percent_machine":cpu,"working_set_bytes":ok.then_some(m.WorkingSetSize),"peak_bytes":ok.then_some(m.PeakWorkingSetSize)})
    }
}
// Pin both the sampler and the D3D load to the first selected adapter. A
// second GPU growing its allocations must not change the device mid-test.
#[derive(Default)]
struct Target {
    probe_pid: u32,
    name: String,
    key: Option<String>,
}
fn hardware(sampler: Option<&mut Sampler>, drivers: &mut Drivers, target: &mut Target) -> Value {
    let Some(mut s) = sampler.and_then(|q| q.sample(&target.name).ok()) else {
        return Value::Null;
    };
    if target.key.is_none() && !s.gpu.is_empty() {
        target.key.clone_from(&s.adapter_key);
        target.name.clone_from(&s.gpu);
    } else if target.key.is_some() && s.adapter_key != target.key {
        return Value::Null;
    }
    if target.probe_pid != 0
        && let Some(key) = target.key.as_deref()
    {
        s.game_memory = crate::wddm::process_memory(key, target.probe_pid).unwrap_or_default();
    }
    s.read_sensors(drivers, 0);
    s.package = drivers.package.sample();
    let d = &s.sensors;
    // Preserve counters separately for each compositor. Do not add surfaces
    // together or include process names, paths or IDs in the support archive.
    let desktop: Vec<_> = s
        .gpu_rows
        .iter()
        .filter(|r| r.compositor())
        .map(|r| json!({"dedicated_bytes":r.bytes,"shared_system_bytes":r.extra,"above_adapter_total":r.bytes.zip(s.video).map(|(v,n)|v>n)}))
        .collect();
    let (igcl, nvml) = drivers.backend_status();
    let mut report = json!({"wddm_resident_non_aperture_bytes":s.adapter_key.as_deref().and_then(crate::wddm::resident_segments),"desktop_compositors":desktop,"gpu":s.gpu,"vram_bytes":s.capacity,"vram_used_bytes":s.video,"gpu_load":s.gpu_busy,
 "source":s.telemetry,"backends":{"igcl":igcl,"nvml":nvml},"power_percent":d.power_percent,"node0_mv":d.voltage_mv,"gpu_c":d.core_c,"vram_c":d.memory_c,"gpu_mhz":d.core_mhz,"vram_mhz":d.memory_mhz,"gpu_w":d.gpu_watts,"fans_rpm":d.fans,"fan_percent":d.fan_percent,
 "ram_configured_mt_s":s.ram_rates,"ram_bytes":s.total,"ram_used_bytes":s.used,"commit_limit_bytes":(s.commit_total>0).then_some(s.commit_total),"commit_used_bytes":(s.commit_total>0).then_some(s.commit_used),"cpu_load":s.cpu,"cpu_c":s.package.celsius,"cpu_w":s.package.watts,"cpu_throttling":s.package.throttling,"pawnio":s.package.status,"pawnio_error":s.package.error,"amd_tctl":s.package.amd,"cpu_mhz":s.clocks,"effective_mhz":s.effective,
 "core_mhz":s.core_mhz,"battery":s.battery,"thread_count_sampled":s.loads.len(),"ram_top_named":crate::metrics::top(&s.ram_rows,0,10).iter().filter(|r|!r.name.is_empty()).count(),"commit_rows":s.ram_rows.iter().filter(|r|r.extra.is_some()).count(),"shared_rows":s.gpu_rows.iter().filter(|r|r.extra.is_some()).count(),"ram_rows":s.ram_rows.len(),"vram_rows":s.gpu_rows.len()});
    report["gpu_hotspot_c"] = json!(d.hotspot_c);
    report["gpu_shared_bytes"] = json!(s.gpu_shared);
    report["gpu_total_used_bytes"] = json!(s.gpu_memory_total());
    // Same PID and adapter as the local budget above, sampled sequentially.
    // Do not expose the process list or interpret their difference as private VRAM.
    let probe = s
        .gpu_rows
        .iter()
        .find(|r| r.pid == target.probe_pid && r.pid != 0);
    report["probe_gpu_dedicated_bytes"] = json!(probe.and_then(|r| r.bytes));
    report["probe_gpu_shared_bytes"] = json!(probe.and_then(|r| r.extra));
    report["probe_gpu_memory"] = json!(s.game_memory);
    report
}
fn display_evidence(text: &str) -> Value {
    let token = |key: &str| {
        text.split_ascii_whitespace()
            .find_map(|part| part.strip_prefix(key))
    };
    let count = if token("stats_valid=") == Some("true") {
        token("displayed_count=").and_then(|x| x.parse::<u32>().ok())
    } else {
        None
    };
    let state = token("display=")
        .filter(|v| matches!(*v, "on" | "off" | "dimmed"))
        .unwrap_or("unknown");
    json!({"state":state,"off_seen":token("display_off_seen=")==Some("true"),"dxgi_present_count":count})
}
#[test]
fn unavailable_frame_stats_are_distinct_from_zero() {
    assert_eq!(
        display_evidence("display=dimmed stats_valid=true displayed_count=0")["dxgi_present_count"],
        0
    );
    assert!(
        display_evidence("stats_valid=false displayed_count=0")["dxgi_present_count"].is_null()
    );
}
fn field(text: &str, key: &str) -> Option<f64> {
    text.split_ascii_whitespace()
        .find_map(|s| s.strip_prefix(key)?.parse::<f64>().ok())
        .filter(|x| x.is_finite() && *x > 0.)
}
fn verdict(reference: Option<f64>, fps: Option<f64>, span: f64, gap: u128) -> &'static str {
    match (reference, fps) {
        (None, _) => "probe_failed",
        (_, None) => "no_frames",
        _ if span < 3. => "short_sample",
        (Some(r), Some(f)) if (f / r - 1.).abs() > 0.15 => "fps_mismatch",
        _ if gap >= 500 => "delivery_gap",
        _ => "ok",
    }
}
const PAUSE: std::ops::Range<u128> = 4000..8500;
// Do not manufacture a multi-second gap on a machine without a backup.
// Keep delivery gaps independent of intentional fault injection.
#[derive(Default)]
struct SwitchTest {
    available: bool,
    primary: bool,
    attempted: bool,
    fallback: bool,
    resumed: bool,
    normal_gap: u128,
    transition_gap: u128,
    to_backup: Option<u128>,
    within_backup: Option<u128>,
    to_primary: Option<u128>,
    last: Option<(u128, bool)>,
    phase_batches: [usize; 3],
    phase_counts: [usize; 3],
}
impl SwitchTest {
    fn pause(&mut self, ms: u128) -> bool {
        let pause = self.primary && self.available && PAUSE.contains(&ms);
        self.attempted |= pause;
        pause
    }
    fn receive(&mut self, now: u128, source: &str, n: usize) {
        if n == 0 {
            return;
        }
        let primary = source.ends_with("ETW");
        let backup = source.starts_with("PresentMon");
        let phase = if !self.attempted {
            0
        } else if PAUSE.contains(&now) {
            1
        } else {
            2
        };
        // A delayed first backup packet after the simulated outage cannot
        // prove that frames arrived while the primary was unavailable.
        if !self.attempted || (phase == 1 && backup) || (phase == 2 && primary) {
            self.phase_counts[phase] += n;
            self.phase_batches[phase] += 1;
        }
        self.primary |= primary && now < PAUSE.start;
        self.fallback |= backup && phase == 1;
        self.resumed |= primary && phase == 2;
        if let Some((previous, was_backup)) = self.last.replace((now, backup)) {
            let gap = now.saturating_sub(previous);
            // Keep direction-specific evidence separate from the verdict.
            // An ETW-to-ETW gap across a silent backup has no measured switch.
            if self.attempted {
                let slot = match (was_backup, backup) {
                    (false, true) => Some(&mut self.to_backup),
                    (true, true) if previous >= PAUSE.start || now < PAUSE.end => {
                        Some(&mut self.within_backup)
                    }
                    (true, false) => Some(&mut self.to_primary),
                    _ => None,
                };
                if let Some(slot) = slot {
                    *slot = Some(slot.unwrap_or_default().max(gap));
                }
            }
            // A stall *inside* the backup stream is an ordinary delivery
            // gap, not time spent switching to it.
            if self.attempted
                && (was_backup != backup || (previous < PAUSE.start && now >= PAUSE.end))
            {
                self.transition_gap = self.transition_gap.max(gap);
            } else {
                self.normal_gap = self.normal_gap.max(gap);
            }
        }
    }
    fn status(&self) -> &'static str {
        if !self.primary {
            "no_primary"
        } else if !self.available {
            "no_provider"
        } else if !self.attempted {
            "not_attempted"
        } else if !self.fallback {
            "no_backup_frames"
        } else if !self.resumed {
            "no_return"
        } else if self.phase_batches.iter().any(|&n| n < 3)
            || self.phase_counts.iter().any(|&n| n < 10)
        {
            "insufficient_batches"
        } else {
            "confirmed"
        }
    }
}
#[test]
fn absent_backup_does_not_interrupt_etw() {
    let mut t = SwitchTest::default();
    t.receive(3980, "DXGI ETW", 10);
    assert!(!t.pause(4000));
    t.receive(4010, "DXGI ETW", 5);
    assert_eq!(t.status(), "no_provider");
    assert_eq!(t.normal_gap, 30);
}
#[test]
fn classify_missing_fallback_separately_from_unforced_gaps() {
    let mut t = SwitchTest {
        available: true,
        ..Default::default()
    };
    t.receive(3980, "DXGI ETW", 10);
    assert!(t.pause(4000));
    t.receive(8544, "DXGI ETW", 10);
    assert!(t.resumed);
    assert_eq!(t.status(), "no_backup_frames");
    assert_eq!((t.normal_gap, t.transition_gap), (0, 4564));
    assert_eq!(
        (t.to_backup, t.within_backup, t.to_primary),
        (None, None, None)
    );
    t.receive(9144, "DXGI ETW", 7);
    assert_eq!(t.normal_gap, 600);
}
#[test]
fn switch_requires_both_sources_and_return() {
    let mut t = SwitchTest {
        available: true,
        ..Default::default()
    };
    for t0 in [3700, 3800, 3900] {
        t.receive(t0, "DXGI ETW", 6);
    }
    assert!(t.pause(4020));
    for t0 in [4100, 4800, 8420] {
        t.receive(t0, "PresentMon SDK", 6);
    }
    assert_eq!(t.status(), "no_return");
    t.receive(8580, "DXGI ETW", 6);
    assert_eq!(t.status(), "insufficient_batches");
    t.receive(8650, "DXGI ETW", 6);
    t.receive(8750, "DXGI ETW", 6);
    assert_eq!(t.status(), "confirmed");
    assert_eq!(t.phase_counts, [18, 18, 18]);
    assert_eq!(t.normal_gap, 3620);
    assert_eq!(t.transition_gap, 200);
    assert_eq!(t.to_backup, Some(200));
    assert_eq!(t.within_backup, Some(3620));
    assert_eq!(t.to_primary, Some(160));
}
#[test]
fn backup_gap_needs_two_packets_and_retains_the_peak() {
    let mut t = SwitchTest {
        available: true,
        ..Default::default()
    };
    t.receive(3900, "DXGI ETW", 4);
    assert!(t.pause(4000));
    t.receive(4500, "PresentMon SDK", 4);
    assert_eq!(t.to_backup, Some(600));
    assert_eq!(t.within_backup, None);
    t.receive(5300, "PresentMon SDK", 4);
    t.receive(5420, "PresentMon SDK", 4);
    assert_eq!(t.within_backup, Some(800));
    assert_eq!(t.to_primary, None);
    assert_eq!(t.status(), "no_return");
}
#[test]
fn late_backup_cannot_validate_an_empty_outage() {
    let mut t = SwitchTest {
        available: true,
        ..Default::default()
    };
    t.receive(3990, "DXGI ETW", 16);
    assert!(t.pause(4000));
    t.receive(8550, "PresentMon", 340);
    t.receive(8710, "DXGI ETW", 16);
    assert_eq!(t.status(), "no_backup_frames");
    assert_eq!(t.phase_counts, [16, 0, 16]);
}
pub fn evaluate(report: &Value) -> Value {
    let item = |status: &str, code: &str| json!({"status": status, "code": code});
    let in_range = |v: &Value, lo: f64, hi: f64| v.as_f64().is_none_or(|x| (lo..=hi).contains(&x));
    let f = &report["frames"];
    let hw = &report["hardware"];
    let fps = if report["fps_status"] == "ok" {
        item("pass", "ok")
    } else {
        item(
            "fail",
            report["fps_status"]
                .as_str()
                .or_else(|| report["status"].as_str())
                .unwrap_or("unknown"),
        )
    };
    let sw = f["switch_status"].as_str().unwrap_or("unknown");
    let switch = match sw {
        "confirmed" if f["transition_gap_ms"].as_u64().is_some_and(|ms| ms < 500) => {
            item("pass", "confirmed")
        }
        "confirmed" => item("warn", "transition_gap"),
        "no_provider" => item("skip", "no_provider"),
        "no_primary" if f["etw_error"].as_u64() == Some(5) => item("skip", "needs_admin"),
        _ => item("fail", sw),
    };
    let load = hw["gpu_load_peak"]
        .as_f64()
        .or_else(|| hw["gpu_load"].as_f64());
    let gpu_sensors = if !in_range(&hw["gpu_c"], 0.0, 125.0)
        || !in_range(&hw["vram_c"], 0.0, 125.0)
        || !in_range(&hw["gpu_hotspot_c"], 0.0, 130.0)
        || !in_range(&hw["gpu_w"], 0.0, 1000.0)
        || !in_range(&hw["gpu_mhz"], 1.0, 5000.0)
        || !load.is_none_or(|x| (0.0..=100.0).contains(&x))
    {
        item("fail", "sensor_out_of_range")
    } else if hw["gpu"].as_str().is_none_or(|s| s.trim().is_empty()) {
        item("fail", "no_gpu")
    } else if load.is_none() {
        item("warn", "no_gpu_load")
    } else if hw["source"].as_str().is_none_or(|s| s.is_empty())
        || ![
            "gpu_c",
            "gpu_w",
            "gpu_mhz",
            "vram_c",
            "vram_mhz",
            "fan_percent",
            "power_percent",
            "node0_mv",
        ]
        .iter()
        .any(|&k| hw[k].is_number())
            && hw["fans_rpm"].as_array().is_none_or(Vec::is_empty)
    {
        item("warn", "no_gpu_telemetry")
    } else {
        item("pass", "ok")
    };
    let ram_ok = hw["ram_bytes"].as_u64().is_some_and(|total| {
        total > 0
            && hw["ram_used_bytes"]
                .as_u64()
                .is_some_and(|used| used <= total)
    });
    let vram_memory = if !ram_ok {
        item("fail", "ram_invalid")
    } else if let (Some(pdh), Some(wddm)) = (
        hw["vram_used_bytes"].as_u64(),
        hw["wddm_resident_non_aperture_bytes"].as_u64(),
    ) && pdh.max(wddm) > 0
        && (pdh.abs_diff(wddm) as f64) / (pdh.max(wddm) as f64) > 0.20
    {
        item("warn", "vram_pdh_wddm_diff")
    } else if hw["vram_used_bytes"].is_null() {
        item("warn", "no_vram_usage")
    } else if compositor_above_usage(hw)
        && hw["wddm_resident_non_aperture_bytes"]
            .as_u64()
            .unwrap_or_default()
            == 0
    {
        item("warn", "compositor_above_total")
    } else {
        item("pass", "ok")
    };
    let cpu_sensors = match hw["pawnio"].as_str() {
        Some("ok") if !hw["cpu_c"].is_number() || !hw["cpu_w"].is_number() => {
            item("warn", "partial")
        }
        Some("ok") => {
            if in_range(&hw["cpu_c"], 0.0, 125.0) && in_range(&hw["cpu_w"], 0.0, 1000.0) {
                item("pass", "ok")
            } else {
                item("fail", "sensor_out_of_range")
            }
        }
        Some("access_denied") => item("skip", "needs_admin"),
        Some("missing") => item("skip", "pawnio_missing"),
        Some("unsupported") => item("skip", "cpu_unsupported"),
        Some(other) => item("warn", other),
        None => item("warn", "unknown"),
    };
    let displays = match report["system"]["displays"].as_array() {
        Some(list) if !list.is_empty() => {
            if list.iter().all(|d| d["overlay_fit"] == true) {
                item("pass", "ok")
            } else {
                item("fail", "overlay_clip")
            }
        }
        _ => item("fail", "no_displays"),
    };
    let overhead = if !report["worker"]["working_set_bytes"].is_number()
        || !report["worker"]["cpu_percent_machine"].is_number()
    {
        item("warn", "missing_overhead")
    } else if report["worker"]["cpu_percent_machine"]
        .as_f64()
        .is_some_and(|c| c > 5.0)
    {
        item("warn", "high_cpu")
    } else if report["worker"]["working_set_bytes"]
        .as_u64()
        .is_some_and(|b| b > 128 * 1024 * 1024)
    {
        item("warn", "high_ram")
    } else if hw["sample_ms_max"].as_u64().is_some_and(|ms| ms > 1500) {
        item("warn", "slow_sampler")
    } else {
        item("pass", "ok")
    };
    let lt = &report["load_test"];
    let load_test = if matches!(lt["status"].as_str(), Some("failed" | "timeout")) {
        item("fail", "load_test_failed")
    } else if lt["samples"].as_u64().unwrap_or(0) == 0 {
        item("warn", "load_test_skipped")
    } else if !in_range(&lt["gpu_c_peak"], 0.0, 125.0)
        || !in_range(&lt["gpu_w_peak"], 0.0, 1000.0)
        || !in_range(&lt["gpu_load_peak"], 0.0, 100.0)
        || !in_range(&lt["cpu_c_peak"], 0.0, 125.0)
        || !in_range(&lt["cpu_w_peak"], 0.0, 1000.0)
        || !in_range(&lt["cpu_load_peak"], 0.0, 100.0)
    {
        item("fail", "sensor_out_of_range")
    } else if lt["status"] != "ok"
        || lt["gpu"] != hw["gpu"]
        || lt["samples"].as_u64().unwrap_or(0) < 2
        || !lt["gpu_load_peak"].is_number()
        || !lt["cpu_load_peak"].is_number()
    {
        item("warn", "partial_load")
    } else if lt["gpu_load_peak"].as_f64().is_some_and(|v| v >= 10.0)
        && lt["cpu_load_peak"].as_f64().is_some_and(|v| v >= 1.0)
    {
        item("pass", "ok")
    } else {
        item("warn", "low_load_response")
    };
    let all = [
        &fps,
        &switch,
        &gpu_sensors,
        &vram_memory,
        &cpu_sensors,
        &displays,
        &overhead,
        &load_test,
    ];
    let overall = if all.iter().any(|c| c["status"] == "fail") {
        "fail"
    } else if all.iter().any(|c| c["status"] == "warn") {
        "warn"
    } else if all.iter().any(|c| c["status"] == "skip") {
        "partial"
    } else {
        "pass"
    };
    json!({
        "overall": overall,
        "fps": fps,
        "switch": switch,
        "gpu_sensors": gpu_sensors,
        "vram_memory": vram_memory,
        "cpu_sensors": cpu_sensors,
        "displays": displays,
        "overhead": overhead,
        "load_test": load_test,
    })
}
fn max_opt(acc: &mut Option<f64>, val: Option<f64>) {
    if let Some(v) = val.filter(|x| x.is_finite()) {
        *acc = Some(acc.map_or(v, |p| p.max(v)));
    }
}
fn run_load_test(
    mut sampler: Option<&mut Sampler>,
    drivers: &mut Drivers,
    target: &mut Target,
) -> Value {
    let Some(key) = target.key.as_deref() else {
        return json!({"samples":0, "status":"no_adapter"});
    };
    let Ok(exe) = std::env::current_exe() else {
        return json!({"samples": 0});
    };
    let Ok(mut child) = Command::new(exe)
        .args(["--load", "4", key])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return json!({"samples": 0});
    };
    let started = Instant::now();
    let mut samples = 0u32;
    let (mut gpu_load_peak, mut gpu_c_peak, mut gpu_mhz_peak, mut vram_mhz_peak) =
        (None, None, None, None);
    let (mut gpu_w_peak, mut power_percent_peak) = (None, None);
    let (mut cpu_load_peak, mut cpu_c_peak, mut cpu_w_peak) = (None, None, None);
    let mut fans_rpm_peak: Vec<u64> = Vec::new();
    while started.elapsed() < Duration::from_secs(7) {
        std::thread::sleep(Duration::from_millis(900));
        if !matches!(child.try_wait(), Ok(None)) {
            break;
        }
        let snap = hardware(sampler.as_deref_mut(), drivers, target);
        if !snap.is_null() {
            samples += 1;
            max_opt(&mut gpu_load_peak, snap["gpu_load"].as_f64());
            max_opt(&mut gpu_c_peak, snap["gpu_c"].as_f64());
            max_opt(&mut gpu_mhz_peak, snap["gpu_mhz"].as_f64());
            max_opt(&mut vram_mhz_peak, snap["vram_mhz"].as_f64());
            max_opt(&mut gpu_w_peak, snap["gpu_w"].as_f64());
            max_opt(&mut power_percent_peak, snap["power_percent"].as_f64());
            max_opt(&mut cpu_load_peak, snap["cpu_load"].as_f64());
            max_opt(&mut cpu_c_peak, snap["cpu_c"].as_f64());
            max_opt(&mut cpu_w_peak, snap["cpu_w"].as_f64());
            if let Some(fans) = snap["fans_rpm"].as_array() {
                for (i, rpm) in fans.iter().filter_map(|v| v.as_u64()).enumerate() {
                    if i >= fans_rpm_peak.len() {
                        fans_rpm_peak.push(rpm);
                    } else {
                        fans_rpm_peak[i] = fans_rpm_peak[i].max(rpm);
                    }
                }
            }
        }
    }
    let status = match child.try_wait() {
        Ok(Some(exit)) if exit.success() => "ok",
        Ok(Some(_)) => "failed",
        _ => {
            let _ = child.kill();
            let _ = child.wait();
            "timeout"
        }
    };
    json!({
        "status": status,
        "gpu": target.name,
        "duration_s": (started.elapsed().as_secs_f64() * 100.0).round() / 100.0,
        "samples": samples,
        "gpu_load_peak": gpu_load_peak,
        "gpu_c_peak": gpu_c_peak,
        "gpu_mhz_peak": gpu_mhz_peak,
        "vram_mhz_peak": vram_mhz_peak,
        "gpu_w_peak": gpu_w_peak,
        "power_percent_peak": power_percent_peak,
        "fans_rpm_peak": fans_rpm_peak,
        "cpu_load_peak": cpu_load_peak,
        "cpu_c_peak": cpu_c_peak,
        "cpu_w_peak": cpu_w_peak,
    })
}
// DXGI lists logical adapters. A virtual display driver can expose another
// entry for one PCI device. Keep each LUID separate and mark a possible alias
// without publishing bus addresses or merging same-model graphics cards.
fn adapter_inventory() -> Value {
    let mut devices = crate::metrics::adapters().into_iter().collect::<Vec<_>>();
    devices.sort_by(|a, b| a.0.cmp(&b.0));
    let mut known = std::collections::HashMap::new();
    Value::Array(
        devices
            .into_iter()
            .map(|(key, (name, capacity, vendor))| {
                let key = format!("{key}_phys_0");
                let same_pci_as = crate::wddm::pci_address(&key)
                    .filter(|addr| addr != "0000:00:00.0")
                    .and_then(|addr| {
                        let first = known.entry((addr, vendor)).or_insert_with(|| name.clone());
                        (*first != name).then(|| first.clone())
                    });
                let reading = crate::wddm::sample(&key);
                let available = reading.is_some();
                let d = reading.unwrap_or_default();
                json!({
                    "gpu":name,"vram_bytes":capacity,"same_pci_as":same_pci_as,
                    "query_succeeded":available,"temperature_c":d.core_c,
                    "memory_mhz":d.memory_mhz,"node0_mhz":d.core_mhz,"node0_mv":d.voltage_mv,
                    "power_percent":d.power_percent,"fans_rpm":d.fans
                })
            })
            .collect(),
    )
}
fn overflow_filter(uptime_ms: u64) -> String {
    let window = uptime_ms.min(3_600_000);
    format!(
        "*[System[EventID=1 and TimeCreated[timediff(@SystemTime) >= 0 and timediff(@SystemTime) <= {window}]] and EventData[Data[@Name='SessionName']='DCA_PMON']]"
    )
}

#[test]
fn overflow_window_excludes_previous_boot_and_caps_at_one_hour() {
    assert!(overflow_filter(45000).contains("<= 45000]"));
    assert!(overflow_filter(u64::MAX).contains("<= 3600000]"));
}

// Only report presence of the specific recent overflow. Never export raw
// system logs, account information or other clients' session names.
fn recent_dca_overflow() -> Option<bool> {
    use windows_sys::Win32::{
        Foundation::{ERROR_NO_MORE_ITEMS, GetLastError},
        System::EventLog::*,
    };
    unsafe {
        // An overflow before a restart says nothing about the new trace.
        let uptime = windows_sys::Win32::System::SystemInformation::GetTickCount64();
        let xpath = wide(&overflow_filter(uptime));
        let query = EvtQuery(
            0,
            windows_sys::w!("Microsoft-Windows-Kernel-EventTracing/Admin"),
            xpath.as_ptr(),
            EvtQueryChannelPath | EvtQueryReverseDirection,
        );
        if query == 0 {
            return None;
        }
        let mut event = 0;
        let mut count = 0;
        let result = if EvtNext(query, 1, &mut event, 200, 0, &mut count) != 0 {
            EvtClose(event);
            Some(true)
        } else if GetLastError() == ERROR_NO_MORE_ITEMS {
            Some(false)
        } else {
            None
        };
        EvtClose(query);
        result
    }
}
pub fn run() -> Value {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let started = Instant::now();
    let mut report = json!({"system":system(),"status":"probe_start_failed"});
    report["wddm"] = adapter_inventory();
    // Match the main monitor: a slow PDH or driver read must not delay frame polling.
    let (phase_tx, phase_rx) = std::sync::mpsc::channel::<bool>();
    let probe_pid = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let sample_pid = probe_pid.clone();
    let sensors = std::thread::spawn(move || {
        let mut sampler = Sampler::new().ok();
        let mut target = Target::default();
        let mut drivers = Drivers::default();
        let mut latest = Value::Null;
        let mut peak_gpu_load: Option<f64> = None;
        let mut sample_count = 0u32;
        let mut sample_ms_max = 0u64;
        let run_load = loop {
            let t0 = Instant::now();
            target.probe_pid = sample_pid.load(std::sync::atomic::Ordering::Relaxed);
            let snapshot = hardware(sampler.as_mut(), &mut drivers, &mut target);
            let elapsed_ms = t0.elapsed().as_millis() as u64;
            if !snapshot.is_null() {
                sample_count += 1;
                sample_ms_max = sample_ms_max.max(elapsed_ms);
                if let Some(load) = snapshot["gpu_load"].as_f64() {
                    peak_gpu_load = Some(peak_gpu_load.map_or(load, |p| p.max(load)));
                }
                latest = snapshot;
            }
            match phase_rx.recv_timeout(Duration::from_secs(2)) {
                Ok(do_load) => break do_load,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break false,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            }
        };
        if let Some(obj) = latest.as_object_mut() {
            obj.insert("gpu_load_peak".into(), json!(peak_gpu_load));
            obj.insert("sample_count".into(), json!(sample_count));
            obj.insert("sample_ms_max".into(), json!(sample_ms_max));
        }
        target.probe_pid = 0;
        let load = if run_load {
            run_load_test(sampler.as_mut(), &mut drivers, &mut target)
        } else {
            json!({"samples": 0})
        };
        (latest, load)
    });
    let mut capture = Capture::new();
    const PROBE_SECONDS: u128 = 12;
    let Ok(mut child) = Command::new(std::env::current_exe().unwrap())
        .args(["--probe", &PROBE_SECONDS.to_string(), "--drain"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        let _ = phase_tx.send(false);
        let (hw, _) = sensors.join().unwrap_or_default();
        report["hardware"] = hw;
        return report;
    };
    probe_pid.store(child.id(), std::sync::atomic::Ordering::Relaxed);
    let start = Instant::now();
    let mut count = 0;
    let mut sum = 0.;
    let mut ages = vec![];
    let mut first = None;
    let mut last = 0;
    let mut gap = 0;
    let mut sources = vec![];
    let console = crate::frames::presentmon_path().is_some();
    let loader = crate::service::loader_path().is_some();
    let mut test = SwitchTest {
        available: crate::console::BUNDLED || console || loader,
        ..Default::default()
    };
    let mut connected = false;
    let mut launched = false;
    while start.elapsed().as_secs() < 18 {
        let elapsed = start.elapsed().as_millis();
        // One complete probe duration after the first batch, rendering
        // has ended. Continue draining the current stream without creating
        // a new fallback just because the child stays alive briefly.
        capture.draining =
            first.is_some_and(|at| elapsed.saturating_sub(at) >= PROBE_SECONDS * 1000);
        capture.pause_primary = test.pause(elapsed);
        let (source, _) = capture.poll(child.id());
        connected |= capture.sdk_connected();
        launched |= capture.console_start.is_some();
        if !capture.fresh.is_empty() {
            let now = start.elapsed().as_millis();
            if first.is_none() {
                first = Some(now);
            } else {
                gap = gap.max(now - last);
            }
            last = now;
            test.receive(now, &source, capture.fresh.len());
            if sources.last() != Some(&source) {
                sources.push(source);
            }
            count += capture.fresh.len();
            sum += capture.fresh.iter().sum::<f64>();
            if let Some(age) = capture.latest_age_ms() {
                ages.push(age);
            }
        }
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }
        std::thread::sleep(Duration::from_millis(capture.wait_ms().clamp(10, 50) as u64));
    }
    if !matches!(child.try_wait(), Ok(Some(_))) {
        let _ = child.kill();
    }
    let output = child.wait_with_output().ok();
    let _ = phase_tx.send(true);
    let (hw, load) = sensors.join().unwrap_or_default();
    report["hardware"] = hw;
    report["load_test"] = load;
    let text = output
        .as_ref()
        .map(|v| String::from_utf8_lossy(&v.stdout))
        .unwrap_or_default();
    let reference = field(&text, "fps=");
    let fps = if sum > 0. {
        Some(1000. * count as f64 / sum)
    } else {
        None
    };
    let span = (last - first.unwrap_or(last)) as f64 / 1000.;
    ages.sort_by(f64::total_cmp);
    let pct = |p: usize| ages.get(ages.len() * p / 100).copied();
    report["frames"] = json!({"display":display_evidence(&text),"probe_fps":reference,"presentations":field(&text,"presentations="),"fps":fps,"intervals":count,
 "mean_frame_ms":fps.map(|v|1000./v),"sources":sources,"etw_pause_test":test.attempted,"fallback_observed":test.fallback,"return_observed":test.resumed&&test.fallback,
 "switch_status":test.status(),"etw_resumed":test.resumed,"phase_intervals":test.phase_counts,"phase_batches":test.phase_batches,
 "normal_gap_ms":test.normal_gap,"transition_gap_ms":test.transition_gap,
 "to_backup_ms":test.to_backup,"within_backup_ms":test.within_backup,"to_primary_ms":test.to_primary,
 "presentmon":{"bundled":crate::console::BUNDLED,"console_found":console,"loader_found":loader,"console_started":launched,"console_launches":capture.console_launches,"console_last_exit":capture.console_exit,"sdk_connected":connected},
 "interval_span_s":sum / 1000., "first_batch_ms":first,"span_s":span,"max_batch_gap_ms":gap,"latest_event_age_p50_ms":pct(50),"latest_event_age_p95_ms":pct(95),"etw_error":capture.etw_error(),"capture":capture.diagnostics()});
    report["frames"]["presentmon"]["sdk_start_retries"] = json!(capture.sdk_start_retries);
    report["frames"]["dca_overflow_last_hour"] = json!(recent_dca_overflow());
    report["frames"]["etw_lost_events"] = json!(capture.etw_lost_events());
    let result = verdict(reference, fps, span, test.normal_gap);
    report["fps_status"] = json!(if result == "ok" && span < 9. {
        "partial_capture"
    } else {
        result
    });
    report["status"] = json!(match result {
        "ok" if test.attempted && test.status() != "confirmed" => "switch_incomplete",
        "ok" if test.transition_gap >= 500 => "transition_gap",
        "ok" if span < 9. => "partial_capture",
        _ => result,
    });
    report["worker"] = usage(started.elapsed().as_secs_f64());
    report["checks"] = evaluate(&report);
    report
}
#[test]
fn no_false_pass() {
    assert_eq!(verdict(None, None, 0., 0), "probe_failed");
    assert_eq!(verdict(Some(60.), None, 0., 0), "no_frames");
    assert_eq!(verdict(Some(60.), Some(30.), 9., 0), "fps_mismatch");
    assert_eq!(verdict(Some(60.), Some(60.), 9., 501), "delivery_gap");
    assert_eq!(verdict(Some(60.), Some(60.), 9., 20), "ok");
}
#[test]
fn work_area_fit_checks() {
    assert!(fits_work_area(1920, 1040, 96));
    assert!(fits_work_area(1280, 680, 192));
    assert!(!fits_work_area(0, 1040, 96));
    assert!(!fits_work_area(1920, 0, 96));
    assert!(!fits_work_area(1920, 1040, 0));
}
#[test]
fn delayed_switch_can_be_observed_without_passing() {
    let report =
        json!({"fps_status":"ok","frames":{"switch_status":"confirmed","transition_gap_ms":4262}});
    assert!(evaluate(&report).to_string().contains("transition_gap"));
}
#[test]
fn evaluate_verdicts_cover_pass_skip_warn_fail() {
    let base = || {
        json!({
            "fps_status": "ok",
            "status": "ok",
            "system": {"displays": [{"width": 1920, "height": 1080, "work_width": 1920, "work_height": 1040, "dpi": 96, "primary": true, "overlay_fit": true}]},
            "frames": {"switch_status": "confirmed", "transition_gap_ms": 220, "etw_error": 0},
            "hardware": {
                "gpu": "Test GPU",
                "source": "WDDM",
                "gpu_load": 12.0,
                "gpu_load_peak": 38.0,
                "gpu_c": 52.0,
                "gpu_mhz": 1800.0,
                "vram_used_bytes": 2_000_000_000u64,
                "wddm_resident_non_aperture_bytes": 2_000_000_000u64,
                "desktop_compositors": [{"above_adapter_total": false}],
                "ram_bytes": 16_000_000_000u64,
                "ram_used_bytes": 8_000_000_000u64,
                "pawnio": "ok",
                "cpu_c": 61.0,
                "cpu_w": 55.0
            },
            "load_test": {
                "status": "ok",
                "gpu": "Test GPU",
                "samples": 4,
                "gpu_load_peak": 82.0,
                "gpu_c_peak": 62.0,
                "cpu_load_peak": 35.0,
                "cpu_c_peak": 68.0,
                "cpu_w_peak": 75.0
            },
            "worker": {"cpu_percent_machine": 0.4, "working_set_bytes": 20_000_000u64}
        })
    };
    let pass_report = base();
    let res = evaluate(&pass_report);
    assert_eq!(res["overall"], "pass");

    let mut admin_skip = base();
    admin_skip["frames"]["switch_status"] = json!("no_primary");
    admin_skip["frames"]["etw_error"] = json!(5);
    admin_skip["hardware"]["pawnio"] = json!("access_denied");
    let res = evaluate(&admin_skip);
    assert_eq!(res["overall"], "partial");
    assert_eq!(
        res["switch"],
        json!({"status": "skip", "code": "needs_admin"})
    );
    assert_eq!(
        res["cpu_sensors"],
        json!({"status": "skip", "code": "needs_admin"})
    );

    let mut bad_temp = base();
    bad_temp["hardware"]["gpu_c"] = json!(250.0);
    let res = evaluate(&bad_temp);
    assert_eq!(res["overall"], "fail");
    assert_eq!(
        res["gpu_sensors"],
        json!({"status": "fail", "code": "sensor_out_of_range"})
    );

    let mut compositor = base();
    compositor["hardware"]["desktop_compositors"][0]["above_adapter_total"] = json!(true);
    assert_eq!(evaluate(&compositor)["vram_memory"]["status"], "pass");
    let mut vram_diff = compositor.clone();
    compositor["hardware"]["wddm_resident_non_aperture_bytes"] = json!(null);
    assert_eq!(
        evaluate(&compositor)["vram_memory"]["code"],
        "compositor_above_total"
    );
    compositor["hardware"]["vram_used_bytes"] = json!(null);
    assert_eq!(
        evaluate(&compositor)["vram_memory"]["code"],
        "no_vram_usage"
    );
    vram_diff["hardware"]["wddm_resident_non_aperture_bytes"] = json!(4_000_000_000u64);
    let res = evaluate(&vram_diff);
    assert_eq!(res["overall"], "warn");
    assert_eq!(
        res["vram_memory"],
        json!({"status": "warn", "code": "vram_pdh_wddm_diff"})
    );

    let mut clip = base();
    clip["system"]["displays"][0]["overlay_fit"] = json!(false);
    let res = evaluate(&clip);
    assert_eq!(res["overall"], "fail");
    assert_eq!(
        res["displays"],
        json!({"status": "fail", "code": "overlay_clip"})
    );

    let mut slow = base();
    slow["hardware"]["sample_ms_max"] = json!(1800);
    let res = evaluate(&slow);
    assert_eq!(res["overall"], "warn");
    assert_eq!(
        res["overhead"],
        json!({"status": "warn", "code": "slow_sampler"})
    );

    let mut low_load = base();
    low_load["load_test"]["gpu_load_peak"] = json!(2.0);
    low_load["load_test"]["cpu_load_peak"] = json!(4.0);
    let res = evaluate(&low_load);
    assert_eq!(res["overall"], "warn");
    assert_eq!(
        res["load_test"],
        json!({"status": "warn", "code": "low_load_response"})
    );

    let mut skipped_load = base();
    skipped_load["load_test"] = json!({"samples": 0});
    let res = evaluate(&skipped_load);
    assert_eq!(res["overall"], "warn");
    assert_eq!(
        res["load_test"],
        json!({"status": "warn", "code": "load_test_skipped"})
    );
}

#[test]
fn missing_or_failed_samples_never_certify_a_load_run() {
    let mut report = json!({
        "load_test":{"samples":4, "cpu_load_peak":95., "gpu_load_peak":89., "status":"failed","gpu":"one"},
        "hardware":{"gpu":"two","source":"","gpu_load":22., "pawnio":"ok"}
    });
    let checks = evaluate(&report);
    assert_eq!(checks["load_test"]["status"], "fail");
    assert_eq!(checks["cpu_sensors"]["status"], "warn");
    assert_eq!(checks["gpu_sensors"]["status"], "warn");
    assert_eq!(checks["overhead"]["status"], "warn");
    report["load_test"]["status"] = json!("ok");
    assert_eq!(evaluate(&report)["load_test"]["status"], "warn");
    report["load_test"]["gpu"] = json!("two");
    report["load_test"]["gpu_load_peak"] = Value::Null;
    assert_eq!(evaluate(&report)["load_test"]["status"], "warn");
}
