use crate::{
    frames::Capture,
    intel::Intel,
    metrics::{Sampler, wide},
};
use serde_json::{Value, json};
use std::{
    process::{Command, Stdio},
    ptr::null_mut,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::FILETIME,
    System::{Performance::QueryPerformanceCounter, ProcessStatus::*, Registry::*, Threading::*},
    UI::WindowsAndMessaging::*,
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
    json!({"windows_build":registry(nt,"CurrentBuildNumber"),"release":registry(nt,"DisplayVersion"),
 "cpu":registry(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0","ProcessorNameString"),
 "logical_processors":unsafe{GetActiveProcessorCount(0xffff)},"display_driver_entries":drivers,
 "monitors":unsafe{GetSystemMetrics(SM_CMONITORS)},"primary_px":unsafe{[GetSystemMetrics(SM_CXSCREEN),GetSystemMetrics(SM_CYSCREEN)]}})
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
fn hardware(sampler: Option<&Sampler>, intel: &mut Option<Option<Intel>>) -> Value {
    let Some(mut s) = sampler.and_then(|q| q.sample("").ok()) else {
        return Value::Null;
    };
    s.read_sensors(intel, 0);
    let d = &s.sensors;
    // Only counts leave the sampler. Never serialize the process tables.
    json!({"gpu":s.gpu,"vram_bytes":s.capacity,"vram_used_bytes":s.video,"gpu_load":s.gpu_busy,
 "source":s.telemetry,"power_percent":d.power_percent,"node0_mv":d.voltage_mv,"gpu_c":d.core_c,"vram_c":d.memory_c,"gpu_mhz":d.core_mhz,"vram_mhz":d.memory_mhz,"gpu_w":d.gpu_watts,"fans_rpm":d.fans,
 "ram_configured_mt_s":s.ram_rates,"ram_bytes":s.total,"ram_used_bytes":s.used,"cpu_load":s.cpu,"cpu_mhz":s.clocks,"effective_mhz":s.effective,
 "core_mhz":s.core_mhz,"battery":s.battery,"thread_count_sampled":s.loads.len(),"ram_top_named":crate::metrics::top(&s.ram_rows,0,10).iter().filter(|r|!r.name.is_empty()).count(),"commit_rows":s.ram_rows.iter().filter(|r|r.extra.is_some()).count(),"shared_rows":s.gpu_rows.iter().filter(|r|r.extra.is_some()).count(),"ram_rows":s.ram_rows.len(),"vram_rows":s.gpu_rows.len()})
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
        _ if gap > 500 => "delivery_gap",
        _ => "ok",
    }
}
pub fn run() -> Value {
    let started = Instant::now();
    let mut report = json!({"system":system(),"status":"probe_start_failed"});
    // Sample each physical adapter once for tester reports, including the idle GPU.
    report["wddm"]=Value::Array(crate::metrics::adapters().into_iter().map(|(key,(name,capacity,_))|{
        let reading=crate::wddm::sample(&format!("{key}_phys_0"));
        let available=reading.is_some();
        let d=reading.unwrap_or_default();
        json!({"gpu":name,"vram_bytes":capacity,"query_succeeded":available,"temperature_c":d.core_c,"memory_mhz":d.memory_mhz,"node0_mhz":d.core_mhz,"node0_mv":d.voltage_mv,"power_percent":d.power_percent,"fans_rpm":d.fans})
    }).collect());
    // Match the main monitor: a slow PDH or driver read must not delay frame polling.
    let (stop, done) = std::sync::mpsc::channel::<()>();
    let sensors = std::thread::spawn(move || {
        let sampler = Sampler::new().ok();
        let mut intel = None;
        let mut latest = Value::Null;
        loop {
            let snapshot = hardware(sampler.as_ref(), &mut intel);
            if !snapshot.is_null() {
                latest = snapshot;
            }
            if !matches!(
                done.recv_timeout(Duration::from_secs(2)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ) {
                return latest;
            }
        }
    });
    let mut capture = Capture::new();
    let Ok(mut child) = Command::new(std::env::current_exe().unwrap())
        .args(["--probe", "12"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        drop(stop);
        report["hardware"] = sensors.join().unwrap_or_default();
        return report;
    };
    let start = Instant::now();
    let mut count = 0;
    let mut sum = 0.;
    let mut ages = vec![];
    let mut first = None;
    let mut last = 0;
    let mut gap = 0;
    let mut sources = vec![];
    let mut primary = false;
    let mut fallback = false;
    let mut returned = false;
    while start.elapsed().as_secs() < 18 {
        let elapsed = start.elapsed().as_millis();
        capture.pause_primary = primary && (4000..8500).contains(&elapsed);
        let (source, _) = capture.poll(child.id());
        if !capture.fresh.is_empty() {
            let now = start.elapsed().as_millis();
            if first.is_none() {
                first = Some(now);
            } else {
                gap = gap.max(now - last);
            }
            last = now;
            if source.ends_with("ETW") {
                primary |= now < 4000;
                returned |= fallback && now >= 8500;
            }
            fallback |= capture.pause_primary && source.starts_with("PresentMon");
            if sources.last() != Some(&source) {
                sources.push(source);
            }
            count += capture.fresh.len();
            sum += capture.fresh.iter().sum::<f64>();
            if let Some((stamp, freq)) = capture.latest_qpc {
                let mut qpc = 0;
                if unsafe { QueryPerformanceCounter(&mut qpc) } != 0
                    && qpc as u64 >= stamp
                    && freq > 0.
                {
                    ages.push((qpc as u64 - stamp) as f64 * 1000. / freq);
                }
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
    drop(stop);
    report["hardware"] = sensors.join().unwrap_or_default();
    let text = output
        .as_ref()
        .map(|v| String::from_utf8_lossy(&v.stdout))
        .unwrap_or_default();
    let reference = field(&text, "fps=");
    let fps = (sum > 0.).then(|| 1000. * count as f64 / sum);
    let span = (last - first.unwrap_or(last)) as f64 / 1000.;
    ages.sort_by(f64::total_cmp);
    let pct = |p: usize| ages.get(ages.len() * p / 100).copied();
    report["frames"] = json!({"probe_fps":reference,"presentations":field(&text,"presentations="),"fps":fps,"intervals":count,
 "mean_frame_ms":fps.map(|v|1000./v),"sources":sources,"etw_pause_test":primary,"fallback_observed":fallback,"return_observed":returned,
 "first_batch_ms":first,"span_s":span,"max_batch_gap_ms":gap,"latest_event_age_p50_ms":pct(50),"latest_event_age_p95_ms":pct(95),"capture":capture.diagnostics()});
    let result = verdict(reference, fps, span, gap);
    report["status"] = json!(match result {
        "ok" if primary && !returned => "switch_incomplete",
        "ok" if span < 9. => "partial_capture",
        _ => result,
    });
    report["worker"] = usage(started.elapsed().as_secs_f64());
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
