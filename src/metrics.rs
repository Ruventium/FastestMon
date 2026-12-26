//! Counters are sampled together on a worker, never in the window procedure.
use std::{
    collections::{BTreeMap, HashMap},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
use windows_sys::Win32::{
    Foundation::*,
    System::{Diagnostics::ToolHelp::*, Performance::*, SystemInformation::*},
};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

#[derive(Debug, Default, Clone)]
pub struct Row {
    pub pid: u32,
    pub name: String,
    pub bytes: Option<u64>,
    pub extra: Option<u64>,
}
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct BatteryReading {
    pub pct: Option<u8>,
    pub discharge_w: Option<f64>,
    pub remaining_wh: Option<f64>,
    pub full_wh: Option<f64>,
    pub remaining_s: Option<u32>,
    pub on_ac: bool,
}

#[derive(Debug, Default, Clone)]
pub struct Snapshot {
    pub package: crate::pawn::Reading,
    pub gpu: String,
    pub intel_key: Option<String>,
    pub nvidia: bool,
    pub amd: bool,
    pub adapter_key: Option<String>,
    pub telemetry: &'static str,
    pub sensors: crate::intel::Sensors,
    #[allow(dead_code)] // The standalone diagnostic has no overlay.
    pub overlay_wddm: Option<crate::intel::Sensors>,
    pub gpu_busy: Option<f64>,
    /// Adapter-wide dedicated and shared usage from one PDH collection.
    /// Process rows can share allocations and must never be summed here.
    pub video: Option<u64>,
    pub gpu_shared: Option<u64>,
    pub game_memory: crate::wddm::ProcessMemory,
    /// Difference between two consecutive process samples, never a RAM balance.
    #[allow(dead_code)] // Standalone diagnostics collect a single snapshot.
    pub eviction_delta: Option<u64>,
    pub capacity: Option<u64>,
    pub used: u64,
    pub total: u64,
    pub commit_used: u64,
    pub commit_total: u64,
    pub cpu: Option<f64>,
    pub clocks: Vec<(String, u32)>,
    pub loads: Vec<f64>,
    pub core_mhz: Vec<(usize, u32)>,
    pub ram_rates: Vec<u32>,
    pub battery: Option<String>,
    pub battery_state: Option<BatteryReading>,
    pub gpu_rows: Vec<Row>,
    pub ram_rows: Vec<Row>,
    pub effective: Option<f64>,
}

// Retain implausible per-process values for inspection without letting
// them displace credible allocations in a short list.
fn rank_rows(rows: &mut [Row], used: Option<u64>) {
    rows.sort_by_key(|r| (r.exceeds(used), std::cmp::Reverse(r.bytes), r.pid));
}
#[test]
fn unverified_gpu_readings_rank_last() {
    let mut rows = [(1, 500), (2, 20), (3, 80)].map(|(pid, bytes)| Row {
        pid,
        bytes: Some(bytes),
        name: String::new(),
        extra: None,
    });
    rank_rows(&mut rows, Some(100));
    assert_eq!(rows.each_ref().map(|r| r.pid), [3, 2, 1]);
    assert_eq!(top(&rows, 1, 2)[1].pid, 1);
}
#[test]
fn shared_desktop_surfaces_do_not_displace_games() {
    let rows = ["DWM.EXE", "csrss.exe", "editor", "game"].map(|name| Row {
        pid: if name == "game" { 8 } else { 1 },
        name: name.into(),
        ..Default::default()
    });
    assert!(rows[0].compositor() && rows[1].compositor());
    assert!(top(&rows, 0, 1)[0].compositor());
    assert_eq!(ranked(&rows, 0, 1, true)[0].name, "editor");
    assert_eq!(ranked(&rows, 8, 1, true)[0].name, "game");
    assert!(ranked(&rows, 8, 0, true).is_empty());
}
pub fn top(rows: &[Row], pid: u32, n: usize) -> Vec<&Row> {
    ranked(rows, pid, n, false)
}
impl Row {
    pub fn exceeds(&self, used: Option<u64>) -> bool {
        self.bytes.zip(used).is_some_and(|(n, limit)| n > limit)
    }
    pub fn compositor(&self) -> bool {
        self.name.eq_ignore_ascii_case("dwm.exe")
            || self.name.eq_ignore_ascii_case("dwm")
            || self.name.eq_ignore_ascii_case("csrss.exe")
            || self.name.eq_ignore_ascii_case("csrss")
    }
}
// DWM references shared surfaces. Keep its counter outside the app ranking.
pub fn ranked(rows: &[Row], pid: u32, n: usize, vram: bool) -> Vec<&Row> {
    let apps = rows.iter().filter(|r| !vram || !r.compositor());
    let mut out: Vec<_> = apps.clone().take(n).collect();
    if n > 0
        && !out.iter().any(|r| r.pid == pid)
        && let Some(game) = apps.into_iter().find(|r| r.pid == pid)
    {
        out.pop();
        out.push(game);
    }
    out
}
fn names() -> HashMap<u32, String> {
    let mut result = HashMap::new();
    unsafe {
        let h = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if h == INVALID_HANDLE_VALUE {
            return result;
        }
        let mut p = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(h, &mut p);
        while ok != 0 {
            let n = p
                .szExeFile
                .iter()
                .position(|v| *v == 0)
                .unwrap_or(p.szExeFile.len());
            result.insert(p.th32ProcessID, String::from_utf16_lossy(&p.szExeFile[..n]));
            ok = Process32NextW(h, &mut p);
        }
        CloseHandle(h);
    }
    result
}
type Devices = HashMap<String, (String, u64, u32)>;
pub fn adapters() -> Devices {
    let mut map = HashMap::new();
    unsafe {
        if let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() {
            for n in 0..64 {
                let Ok(adapter) = factory.EnumAdapters1(n) else {
                    break;
                };
                let Ok(d) = adapter.GetDesc1() else { continue };
                if d.Flags & 2 != 0 {
                    continue;
                }
                let key = format!(
                    "luid_0x{:08x}_0x{:08x}",
                    d.AdapterLuid.HighPart, d.AdapterLuid.LowPart
                );
                map.insert(
                    key,
                    (
                        String::from_utf16_lossy(&d.Description)
                            .trim_end_matches('\0')
                            .to_owned(),
                        d.DedicatedVideoMemory as u64,
                        d.VendorId,
                    ),
                );
            }
        }
    }
    // Disambiguate identical models without exposing adapter identifiers in profiles.
    let mut counts = HashMap::new();
    let mut keys = map.keys().cloned().collect::<Vec<_>>();
    keys.sort();
    for key in keys {
        let (name, _, _) = map.get_mut(&key).unwrap();
        let n = counts.entry(name.clone()).or_insert(0);
        *n += 1;
        if *n > 1 {
            *name = format!("{name} #{n}");
        }
    }
    map
}
fn choose(devices: &Devices, dedicated: &Data, shared: &Data, preferred: &str) -> Option<String> {
    // A manual selection must never silently return a different GPU.
    let rank = |key: &String| {
        let bytes = |data: &Data| data.get(key).copied().unwrap_or(0.) as u64;
        (bytes(dedicated), bytes(shared), key.clone())
    };
    let matches = |key: &&String| {
        let luid = key.split("_phys_").next().unwrap_or_default();
        devices
            .get(luid)
            .is_some_and(|(name, _, _)| preferred.is_empty() || preferred == name)
    };
    let candidates = || dedicated.keys().chain(shared.keys());
    candidates()
        .filter(matches)
        .max_by_key(|k| rank(k))
        .cloned()
        .or_else(|| {
            if preferred.is_empty() {
                candidates().max_by_key(|k| rank(k)).cloned()
            } else {
                None
            }
        })
}
#[derive(Default)]
pub struct Drivers {
    pub package: crate::pawn::Monitor,
    intel: Option<Option<crate::intel::Intel>>,
    nvidia: Option<Option<crate::nvidia::Nvml>>,
    amd: Option<Option<crate::amd::Adl>>,
}
fn driver_state<T>(slot: &Option<Option<T>>) -> &'static str {
    match slot {
        None => "not_probed",
        Some(None) => "unavailable",
        Some(Some(_)) => "loaded",
    }
}
impl Drivers {
    pub fn backend_status(&self) -> (&'static str, &'static str) {
        (driver_state(&self.intel), driver_state(&self.nvidia))
    }
}
impl Snapshot {
    fn set_gpu_memory(&mut self, key: &str, dedicated: &Data, shared: &Data) {
        self.video = dedicated.get(key).map(|&bytes| bytes as u64);
        self.gpu_shared = shared.get(key).map(|&bytes| bytes as u64);
    }
    pub fn gpu_memory_total(&self) -> Option<u64> {
        self.video?.checked_add(self.gpu_shared?)
    }
    pub fn read_sensors(&mut self, drivers: &mut Drivers, driver: u8) {
        let Some(adapter) = self.adapter_key.as_deref() else {
            return;
        };
        if matches!(driver, 0 | 2)
            && let Some(key) = &self.intel_key
            && adapter.ends_with("_phys_0")
            && let Some(dev) = drivers.intel.get_or_insert_with(crate::intel::Intel::open)
        {
            let d = dev.sample(key);
            if d.core_c.is_some()
                || d.memory_c.is_some()
                || d.core_mhz.is_some()
                || d.memory_mhz.is_some()
                || d.gpu_watts.is_some()
                || !d.fans.is_empty()
            {
                self.telemetry = "IGCL";
                self.sensors = d;
                return;
            }
        }
        if matches!(driver, 0 | 3)
            && self.nvidia
            && let Some(dev) = drivers.nvidia.get_or_insert_with(crate::nvidia::Nvml::open)
            && let Some(sample) = dev.sample(adapter)
        {
            self.sensors = sample;
            self.telemetry = "NVML";
            return;
        }
        if matches!(driver, 0 | 4)
            && self.amd
            && let Some(dev) = drivers.amd.get_or_insert_with(crate::amd::Adl::open)
            && let Some(sample) = dev.sample(adapter)
        {
            self.sensors = sample;
            self.telemetry = "ADL";
            return;
        }
        if matches!(driver, 0 | 1)
            && let Some(data) = crate::wddm::sample(adapter)
        {
            self.telemetry = "WDDM";
            self.sensors = data;
            // Observed on Arc B580: WDDM memory frequency wraps the effective
            // data rate at 32 bits. Keep the raw field in diagnostics only.
            if self.intel_key.is_some() {
                self.sensors.memory_mhz = None;
            }
        }
    }
}
// A core index is unique within its Windows processor group. Combine SMT siblings.
type CpuClass = (u8, u16, u8);
fn classes() -> HashMap<String, CpuClass> {
    let mut map = HashMap::new();
    unsafe {
        let mut n = 0;
        GetSystemCpuSetInformation(null_mut(), 0, &mut n, null_mut(), 0);
        let mut buf = vec![0u64; (n as usize).div_ceil(8)];
        if n == 0
            || GetSystemCpuSetInformation(buf.as_mut_ptr().cast(), n, &mut n, null_mut(), 0) == 0
        {
            return map;
        }
        let mut pos = 0;
        while pos + size_of::<SYSTEM_CPU_SET_INFORMATION>() <= n as usize {
            let record = buf
                .as_ptr()
                .cast::<u8>()
                .add(pos)
                .cast::<SYSTEM_CPU_SET_INFORMATION>()
                .read_unaligned();
            if record.Size == 0 {
                break;
            }
            if record.Type == 0 {
                let cpu = record.Anonymous.CpuSet;
                map.insert(
                    format!("{},{}", cpu.Group, cpu.LogicalProcessorIndex),
                    (cpu.EfficiencyClass, cpu.Group, cpu.CoreIndex),
                );
            }
            pos += record.Size as usize;
        }
    }
    map
}
struct Query {
    handle: PDH_HQUERY,
    items: HashMap<&'static str, PDH_HCOUNTER>,
}
impl Drop for Query {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.handle);
        }
    }
}
type Data = HashMap<String, f64>;
impl Query {
    fn open() -> Result<Self, String> {
        let mut handle = null_mut();
        let code = unsafe { PdhOpenQueryW(null(), 0, &mut handle) };
        if code != 0 {
            return Err(format!("PDH {code}"));
        }
        Ok(Self {
            handle,
            items: HashMap::new(),
        })
    }
    fn collect(&self) -> bool {
        unsafe { PdhCollectQueryData(self.handle) == 0 }
    }
    fn add(&mut self, id: &'static str, path: &str) -> bool {
        let mut c = null_mut();
        if unsafe { PdhAddEnglishCounterW(self.handle, wide(path).as_ptr(), 0, &mut c) } == 0 {
            self.items.insert(id, c);
            true
        } else {
            false
        }
    }
    fn read(&self, key: &str) -> Data {
        let mut values = Data::new();
        let Some(&counter) = self.items.get(key) else {
            return values;
        };
        unsafe {
            let mut bytes = 0;
            let mut count = 0;
            let fmt = PDH_FMT_DOUBLE | 0x8000;
            if PdhGetFormattedCounterArrayW(counter, fmt, &mut bytes, &mut count, null_mut())
                != PDH_MORE_DATA
            {
                return values;
            }
            let mut data = vec![0u64; (bytes as usize).div_ceil(8)];
            let start = data.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(counter, fmt, &mut bytes, &mut count, start) != 0 {
                return values;
            }
            // The item array and UTF-16 strings share this aligned PDH buffer.
            let end = data.as_ptr_range().end as usize;
            if count as usize
                > size_of_val(data.as_slice()) / size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>()
            {
                return values;
            }
            for i in 0..count as usize {
                let entry = start.add(i).read_unaligned();
                if entry.FmtValue.CStatus > 1 {
                    continue;
                }
                let p = entry.szName as usize;
                if p < data.as_ptr() as usize || p >= end || !p.is_multiple_of(2) {
                    continue;
                }
                let raw = std::slice::from_raw_parts(entry.szName, (end - p) / 2);
                let len = raw.iter().position(|u| *u == 0).unwrap_or(raw.len());
                let value = entry.FmtValue.Anonymous.doubleValue;
                if value.is_finite() && value >= 0. {
                    values.insert(String::from_utf16_lossy(&raw[..len]).to_lowercase(), value);
                }
            }
        }
        values
    }
}
fn seed_gpu_nodes(devices: &Devices) -> HashMap<String, (Instant, Vec<i64>)> {
    let now = Instant::now();
    devices
        .keys()
        .filter_map(|luid| {
            let key = format!("{luid}_phys_0");
            crate::wddm::node_running_times(&key).map(|times| (key, (now, times)))
        })
        .collect()
}
fn open_ram_query() -> Option<Query> {
    let mut q = Query::open().ok()?;
    for category in ["Process V2", "Process"] {
        let path = |metric: &str| format!(r"\{category}(*)\{metric}");
        if q.add("id", &path("ID Process")) && q.add("private", &path("Working Set - Private")) {
            q.add("commit", &path("Private Bytes"));
            return Some(q);
        }
    }
    None
}
fn open_gpu_query() -> Option<Query> {
    let mut q = Query::open().ok()?;
    q.add("dedicated", r"\GPU Process Memory(*)\Dedicated Usage");
    q.add("shared", r"\GPU Process Memory(*)\Shared Usage");
    Some(q)
}
pub struct Sampler {
    q: Query,
    ram_q: Option<Query>,
    gpu_q: Option<Query>,
    gpu_nodes: HashMap<String, (Instant, Vec<i64>)>,
    devices: Devices,
    groups: HashMap<String, CpuClass>,
    ram_rates: Vec<u32>,
}
impl Sampler {
    pub fn new() -> Result<Self, String> {
        let mut q = Query::open()?;
        for (key, path) in [
            ("cpu", r"\Processor Information(*)\% Processor Time"),
            ("clock", r"\Processor Information(*)\Processor Frequency"),
            (
                "ratio",
                r"\Processor Information(*)\% Processor Performance",
            ),
            ("system_gpu", r"\GPU Adapter Memory(*)\Shared Usage"),
            ("gpu", r"\GPU Adapter Memory(*)\Dedicated Usage"),
        ] {
            q.add(key, path);
        }
        q.collect();
        let devices = adapters();
        Ok(Self {
            q,
            ram_q: None,
            gpu_q: None,
            gpu_nodes: seed_gpu_nodes(&devices),
            devices,
            groups: classes(),
            ram_rates: crate::memory::rates(),
        })
    }
    #[allow(dead_code)]
    pub fn reset_baselines(&mut self) {
        self.q.collect();
        self.gpu_nodes = seed_gpu_nodes(&self.devices);
    }
    pub fn sample(&mut self, preferred: &str) -> Result<Snapshot, String> {
        self.sample_with(preferred, true, true)
    }
    pub fn sample_with(
        &mut self,
        preferred: &str,
        want_gpu_rows: bool,
        want_ram_rows: bool,
    ) -> Result<Snapshot, String> {
        let mut s = Snapshot {
            ram_rates: self.ram_rates.clone(),
            ..Default::default()
        };
        unsafe {
            let mut mem = MEMORYSTATUSEX {
                dwLength: size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            if GlobalMemoryStatusEx(&mut mem) != 0 {
                s.total = mem.ullTotalPhys;
                s.used = s.total.saturating_sub(mem.ullAvailPhys);
            }
            // MEMORYSTATUSEX can be limited by the caller's job. Query the
            // system-wide commit charge and limit from the same measurement.
            use windows_sys::Win32::System::ProcessStatus::{
                K32GetPerformanceInfo, PERFORMANCE_INFORMATION,
            };
            let mut info = PERFORMANCE_INFORMATION::default();
            if K32GetPerformanceInfo(&mut info, size_of_val(&info) as u32) != 0 {
                s.commit_total = info.CommitLimit.saturating_mul(info.PageSize) as u64;
                s.commit_used = info.CommitTotal.saturating_mul(info.PageSize) as u64;
            }
            if PdhCollectQueryData(self.q.handle) != 0 {
                return Err("PDH sample failed".into());
            }
        }
        let q = &self.q;
        let loads = q.read("cpu");
        s.cpu = loads.get("_total").copied();
        let mhz = q.read("clock");
        let ratio = q.read("ratio");
        let mut bands: BTreeMap<u8, Vec<f64>> = BTreeMap::new();
        let mut effective = Vec::new();
        let mut keys: Vec<_> = self.groups.keys().collect();
        keys.sort_by_key(|x| {
            x.split_once(',')
                .map(|(a, b)| (a.parse::<u16>().ok(), b.parse::<u8>().ok()))
        });
        let mut cores = BTreeMap::new();
        for k in keys {
            if let Some(&v) = loads.get(k) {
                s.loads.push(v);
            }
            if let Some(&f) = mhz.get(k) {
                let estimate = ratio.get(k).map_or(f, |r| f * r / 100.);
                let (class, group, core) = self.groups[k];
                bands.entry(class).or_default().push(estimate);
                let counters = cores.entry((group, core)).or_insert((0., 0u32));
                counters.0 += estimate;
                counters.1 += 1;
                if let (Some(&r), Some(&load)) = (ratio.get(k), loads.get(k)) {
                    effective.push(f * r * load / 10000.);
                }
            }
        }
        let mut ids: Vec<_> = self
            .groups
            .values()
            .map(|&(_, group, core)| (group, core))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        s.core_mhz = ids
            .iter()
            .enumerate()
            .filter_map(|(id, key)| {
                cores
                    .get(key)
                    .map(|(sum, n)| (id, (sum / *n as f64).round() as u32))
            })
            .collect();
        let mut power = Default::default();
        let sys_ok =
            unsafe { windows_sys::Win32::System::Power::GetSystemPowerStatus(&mut power) } != 0;
        let mut nt = windows_sys::Win32::System::Power::SYSTEM_BATTERY_STATE::default();
        let nt_ok = unsafe {
            windows_sys::Win32::System::Power::CallNtPowerInformation(
                windows_sys::Win32::System::Power::SystemBatteryState,
                null(),
                0,
                (&raw mut nt).cast(),
                std::mem::size_of::<windows_sys::Win32::System::Power::SYSTEM_BATTERY_STATE>()
                    as u32,
            ) == 0
        };
        s.battery_state = parse_battery(
            sys_ok.then_some((
                power.BatteryFlag,
                power.BatteryLifePercent,
                power.ACLineStatus,
                power.BatteryLifeTime,
            )),
            nt_ok.then_some(nt),
        );
        if sys_ok {
            s.battery = format_battery(
                power.BatteryFlag,
                power.BatteryLifePercent,
                power.ACLineStatus,
                power.BatteryLifeTime,
                s.battery_state.and_then(|b| b.discharge_w),
            );
        } else if let Some(bs) = s.battery_state {
            s.battery = format_battery(
                if bs.on_ac { 8 } else { 0 },
                bs.pct.unwrap_or(255),
                u8::from(bs.on_ac),
                bs.remaining_s.unwrap_or(u32::MAX),
                bs.discharge_w,
            );
        }
        if !effective.is_empty() {
            s.effective = Some(effective.iter().sum::<f64>() / effective.len() as f64);
        }
        let count = bands.len();
        for (rank, (class, values)) in bands.iter().rev().enumerate() {
            let label = match (count, rank) {
                (1, _) => "CPU".into(),
                (2..=3, 0) => "P".into(),
                (2..=3, 1) => "E".into(),
                (3, 2) => "LPE".into(),
                _ => format!("C{class}"),
            };
            s.clocks.push((
                label,
                (values.iter().sum::<f64>() / values.len() as f64).round() as u32,
            ));
        }
        let procs = (want_gpu_rows || want_ram_rows).then(names);
        let row = |pid: u32, v: Option<f64>, extra: Option<f64>| Row {
            pid,
            name: procs
                .as_ref()
                .and_then(|map| map.get(&pid).cloned())
                .unwrap_or_else(|| format!("PID {pid}")),
            bytes: v.map(|x| x as u64),
            extra: extra.map(|x| x as u64),
        };
        if want_ram_rows {
            if self.ram_q.is_none() {
                self.ram_q = open_ram_query();
            }
            if let Some(ram_q) = &self.ram_q
                && ram_q.collect()
            {
                let ids = ram_q.read("id");
                let commit = ram_q.read("commit");
                for (k, v) in ram_q.read("private") {
                    if let Some(&id) = ids.get(&k)
                        && id > 0.
                        && v > 0.
                        && k != "_total"
                    {
                        s.ram_rows
                            .push(row(id as u32, Some(v), commit.get(&k).copied()));
                    }
                }
            }
        }
        let dedicated = q.read("gpu");
        let shared = q.read("system_gpu");
        if let Some(key) = choose(&self.devices, &dedicated, &shared, preferred) {
            s.set_gpu_memory(&key, &dedicated, &shared);
            s.adapter_key = Some(key.clone());
            let luid = key.split("_phys_").next().unwrap_or("");
            if let Some((name, cap, vendor)) = self.devices.get(luid) {
                s.nvidia = *vendor == 0x10de;
                s.amd = *vendor == 0x1002;
                if *vendor == 0x8086 {
                    s.intel_key = Some(luid.to_owned());
                }
                s.gpu = name.clone();
                s.capacity = Some(*cap);
            }
            let now = Instant::now();
            if let Some(curr) = crate::wddm::node_running_times(&key) {
                if let Some((prev_t, prev)) = self.gpu_nodes.get(&key) {
                    let elapsed = now.saturating_duration_since(*prev_t);
                    if elapsed <= Duration::from_secs(5) {
                        s.gpu_busy = crate::wddm::busy_percent(prev, &curr, elapsed);
                    }
                }
                self.gpu_nodes.insert(key.clone(), (now, curr));
            }
            if want_gpu_rows {
                if self.gpu_q.is_none() {
                    self.gpu_q = open_gpu_query();
                }
                if let Some(gpu_q) = &self.gpu_q
                    && gpu_q.collect()
                {
                    let shared = gpu_q.read("shared");
                    let dedicated = gpu_q.read("dedicated");
                    let mut instances: Vec<_> = dedicated.keys().chain(shared.keys()).collect();
                    instances.sort();
                    instances.dedup();
                    for k in instances {
                        if let Some((id, adapter)) =
                            k.strip_prefix("pid_").and_then(|k| k.split_once('_'))
                            && adapter == key
                            && let Ok(pid) = id.parse::<u32>()
                            && pid > 0
                        {
                            let v = dedicated.get(k).copied();
                            let other = shared.get(k).copied();
                            if v.is_some_and(|n| n > 0.) || other.is_some_and(|n| n > 0.) {
                                s.gpu_rows.push(row(pid, v, other));
                            }
                        }
                    }
                }
            }
        }
        rank_rows(&mut s.ram_rows, None);
        rank_rows(&mut s.gpu_rows, s.video);
        Ok(s)
    }
}
#[test]
fn active_process_is_pinned_once() {
    let rows: Vec<Row> = (1..=5)
        .map(|pid| Row {
            pid,
            name: String::new(),
            bytes: Some(10 - pid as u64),
            extra: None,
        })
        .collect();
    let ids = |pid, n| {
        top(&rows, pid, n)
            .into_iter()
            .map(|row| row.pid)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(5, 3), vec![1, 2, 5]);
    assert_eq!(ids(1, 3), vec![1, 2, 3]);
    assert_eq!(ids(9, 2), vec![1, 2]);
    assert!(ids(5, 0).is_empty());
}

pub fn parse_battery(
    status: Option<(u8, u8, u8, u32)>,
    nt: Option<windows_sys::Win32::System::Power::SYSTEM_BATTERY_STATE>,
) -> Option<BatteryReading> {
    use windows_sys::Win32::System::Power::{
        BATTERY_UNKNOWN_CAPACITY, BATTERY_UNKNOWN_RATE, BATTERY_UNKNOWN_TIME,
    };

    let sys_present = status.is_some_and(|(flags, level, _, _)| flags & 128 == 0 && level <= 100);
    let nt_present = nt.is_some_and(|b| b.BatteryPresent);
    if !sys_present && !nt_present {
        return None;
    }

    let pct = status
        .and_then(|(flags, level, _, _)| (flags & 128 == 0 && level <= 100).then_some(level))
        .or_else(|| {
            nt.and_then(|b| {
                (b.MaxCapacity > 0
                    && b.MaxCapacity != BATTERY_UNKNOWN_CAPACITY
                    && b.RemainingCapacity != BATTERY_UNKNOWN_CAPACITY)
                    .then(|| {
                        ((b.RemainingCapacity as u64 * 100) / b.MaxCapacity as u64).min(100) as u8
                    })
            })
        });

    let on_ac = nt.is_some_and(|b| b.AcOnLine) || status.is_some_and(|(_, _, ac, _)| ac == 1);

    let discharge_w = nt.and_then(|b| {
        if !b.Discharging || b.Rate == BATTERY_UNKNOWN_RATE {
            return None;
        }
        let mw = b.Rate as i32;
        if mw >= 0 {
            return None;
        }
        let w = (-(mw as i64)) as f64 / 1000.0;
        (0.1..=500.0).contains(&w).then_some(w)
    });

    let full_wh = nt.and_then(|b| {
        (b.MaxCapacity > 0 && b.MaxCapacity != BATTERY_UNKNOWN_CAPACITY && b.MaxCapacity <= 500_000)
            .then_some(b.MaxCapacity as f64 / 1000.0)
    });
    let remaining_wh = nt.and_then(|b| {
        (full_wh.is_some()
            && b.RemainingCapacity != BATTERY_UNKNOWN_CAPACITY
            && b.RemainingCapacity <= b.MaxCapacity.saturating_mul(2))
        .then_some(b.RemainingCapacity as f64 / 1000.0)
    });

    let remaining_s = nt
        .and_then(|b| {
            (b.Discharging && b.EstimatedTime > 0 && b.EstimatedTime != BATTERY_UNKNOWN_TIME)
                .then_some(b.EstimatedTime)
        })
        .or_else(|| {
            status
                .and_then(|(_, _, ac, rem)| (ac == 0 && rem > 0 && rem != u32::MAX).then_some(rem))
        });

    Some(BatteryReading {
        pct,
        discharge_w,
        remaining_wh,
        full_wh,
        remaining_s,
        on_ac,
    })
}

fn format_battery(
    flags: u8,
    level: u8,
    ac: u8,
    remaining: u32,
    discharge_w: Option<f64>,
) -> Option<String> {
    if flags & 128 != 0 || level > 100 {
        return None;
    }
    let watts = if ac == 0 {
        discharge_w
            .filter(|w| w.is_finite() && *w > 0.0)
            .map(|w| crate::local_format!("{w:.1} W    ", "{w:.1} Вт    "))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let status = match ac {
        1 if flags & 8 != 0 => crate::locale::tr("charging", "зарядка").into(),
        1 => crate::locale::tr("plugged in", "от сети").into(),
        0 if remaining != u32::MAX => {
            crate::local_format!(
                "≈ {} h {:02} min",
                "≈ {} ч {:02} мин",
                remaining / 3600,
                remaining / 60 % 60
            )
        }
        0 => crate::locale::tr("discharging", "разряд").into(),
        _ => "—".into(),
    };
    Some(crate::local_format!(
        "Battery   {level}%    {watts}{status}",
        "Батарея   {level}%    {watts}{status}"
    ))
}

#[cfg(test)]
fn battery_text(flags: u8, level: u8, ac: u8, remaining: u32) -> Option<String> {
    format_battery(flags, level, ac, remaining, None)
}
#[test]
fn battery_unknown_values_do_not_become_measurements() {
    use windows_sys::Win32::System::Power::{
        BATTERY_UNKNOWN_CAPACITY, BATTERY_UNKNOWN_RATE, BATTERY_UNKNOWN_TIME, SYSTEM_BATTERY_STATE,
    };

    assert_eq!(battery_text(128, 100, 1, 0), None);
    assert_eq!(battery_text(0, 255, 0, 0), None);
    assert_eq!(
        battery_text(0, 55, 0, 3720).unwrap(),
        crate::locale::tr(
            "Battery   55%    ≈ 1 h 02 min",
            "Батарея   55%    ≈ 1 ч 02 мин"
        )
    );
    assert!(
        battery_text(0, 23, 0, u32::MAX)
            .unwrap()
            .ends_with(crate::locale::tr("discharging", "разряд"))
    );

    let desktop = SYSTEM_BATTERY_STATE::default();
    assert_eq!(
        parse_battery(Some((128, 255, 1, u32::MAX)), Some(desktop)),
        None
    );

    let discharging = SYSTEM_BATTERY_STATE {
        AcOnLine: false,
        BatteryPresent: true,
        Discharging: true,
        MaxCapacity: 60_000,
        RemainingCapacity: 43_800,
        Rate: (-18_450i32) as u32,
        EstimatedTime: 8_540,
        ..Default::default()
    };
    let reading = parse_battery(Some((0, 73, 0, 8_500)), Some(discharging)).unwrap();
    assert_eq!(reading.pct, Some(73));
    assert!((reading.discharge_w.unwrap() - 18.45).abs() < 0.001);
    assert!((reading.remaining_wh.unwrap() - 43.8).abs() < 0.001);
    assert!((reading.full_wh.unwrap() - 60.0).abs() < 0.001);
    assert_eq!(reading.remaining_s, Some(8_540));
    assert!(!reading.on_ac);
    let formatted = format_battery(0, 73, 0, 8_540, reading.discharge_w).unwrap();
    assert!(formatted.contains("18.4 W") || formatted.contains("18.4 Вт"));

    let charging = SYSTEM_BATTERY_STATE {
        AcOnLine: true,
        BatteryPresent: true,
        Charging: true,
        MaxCapacity: 60_000,
        RemainingCapacity: 45_000,
        Rate: 25_000,
        ..Default::default()
    };
    let ac_reading = parse_battery(Some((8, 75, 1, u32::MAX)), Some(charging)).unwrap();
    assert!(ac_reading.on_ac);
    assert_eq!(ac_reading.discharge_w, None);

    let sentinels = SYSTEM_BATTERY_STATE {
        BatteryPresent: true,
        Discharging: true,
        MaxCapacity: BATTERY_UNKNOWN_CAPACITY,
        RemainingCapacity: BATTERY_UNKNOWN_CAPACITY,
        Rate: BATTERY_UNKNOWN_RATE,
        EstimatedTime: BATTERY_UNKNOWN_TIME,
        ..Default::default()
    };
    let s_reading = parse_battery(Some((0, 50, 0, u32::MAX)), Some(sentinels)).unwrap();
    assert_eq!(s_reading.discharge_w, None);
    assert_eq!(s_reading.remaining_wh, None);
    assert_eq!(s_reading.full_wh, None);
    assert_eq!(s_reading.remaining_s, None);
}

#[test]
fn adapter_choice_respects_preference_and_shared_usage() {
    let devices = Devices::from([
        ("a".into(), ("Integrated".into(), 1, 0x8086)),
        ("b".into(), ("Discrete".into(), 2, 0x10de)),
    ]);
    let mut d = Data::from([("a_phys_0".into(), 0.), ("b_phys_0".into(), 0.)]);
    let s = Data::from([("a_phys_0".into(), 600.), ("b_phys_0".into(), 40.)]);
    assert_eq!(choose(&devices, &d, &s, "").as_deref(), Some("a_phys_0"));
    d.insert("b_phys_0".into(), 123.);
    assert_eq!(choose(&devices, &d, &s, "").as_deref(), Some("b_phys_0"));
    assert_eq!(
        choose(&devices, &d, &s, "Integrated").as_deref(),
        Some("a_phys_0")
    );
    assert_eq!(choose(&devices, &d, &s, "Missing"), None);
}

#[test]
fn missing_dedicated_reading_does_not_mean_zero() {
    let mut rows = [None, Some(0), Some(25), Some(200)].map(|bytes| Row {
        bytes,
        extra: Some(8),
        ..Default::default()
    });
    rank_rows(&mut rows, Some(100));
    assert_eq!(
        rows.each_ref().map(|r| r.bytes),
        [Some(25), Some(0), None, Some(200)]
    );
    assert!(!rows[2].exceeds(Some(0)));
}

#[test]
fn memory_is_one_physical_adapter_and_never_a_process_sum() {
    let mut snap = Snapshot::default();
    let local = Data::from([
        ("a_phys_0".into(), 11.5 * 1073741824.),
        ("a_phys_1".into(), 10.),
    ]);
    let shared = Data::from([
        ("a_phys_0".into(), 1717986918.),
        ("other_phys_0".into(), 42.),
    ]);
    snap.set_gpu_memory("a_phys_0", &local, &shared);
    assert_eq!(snap.gpu_memory_total(), Some(12348030976 + 1717986918));
    snap.set_gpu_memory("a_phys_1", &local, &shared);
    assert_eq!((snap.video, snap.gpu_memory_total()), (Some(10), None));
    snap.set_gpu_memory("other_phys_0", &local, &shared);
    assert_eq!((snap.gpu_shared, snap.gpu_memory_total()), (Some(42), None));
    snap.set_gpu_memory("a_phys_0", &local, &Data::from([("a_phys_0".into(), 0.)]));
    assert_eq!(snap.video, snap.gpu_memory_total());
    snap.gpu_shared = Some(u64::MAX);
    assert!(snap.gpu_memory_total().is_none());
}
