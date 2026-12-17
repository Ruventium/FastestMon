//! Read-only driver telemetry keyed to exactly the DXGI/PDH adapter.
//! Units follow Microsoft d3dkmthk.h. In particular, Power is NOT watts.
use crate::intel::Sensors;
use std::time::Duration;
use windows_sys::{Wdk::Graphics::Direct3D::*, Win32::Foundation::LUID};

struct Adapter(u32);
impl Drop for Adapter {
    fn drop(&mut self) {
        unsafe {
            D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: self.0 });
        }
    }
}
fn parse(key: &str) -> Option<(LUID, u32)> {
    let (id, index) = key.strip_prefix("luid_0x")?.split_once("_phys_")?;
    let (high, low) = id.split_once("_0x")?;
    Some((
        LUID {
            HighPart: u32::from_str_radix(high, 16).ok()? as i32,
            LowPart: u32::from_str_radix(low, 16).ok()?,
        },
        index.parse().ok()?,
    ))
}
impl Adapter {
    fn open(luid: LUID) -> Option<Self> {
        let mut args = D3DKMT_OPENADAPTERFROMLUID {
            AdapterLuid: luid,
            hAdapter: 0,
        };
        if unsafe { D3DKMTOpenAdapterFromLuid(&mut args) } != 0 || args.hAdapter == 0 {
            return None;
        }
        Some(Self(args.hAdapter))
    }
    // Caller pairs each KMT type with its WDK structure. The call is synchronous.
    unsafe fn read<T>(&self, kind: KMTQUERYADAPTERINFOTYPE, data: &mut T) -> bool {
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.0,
            Type: kind,
            pPrivateDriverData: std::ptr::from_mut(data).cast(),
            PrivateDriverDataSize: size_of::<T>() as u32,
        };
        unsafe { D3DKMTQueryAdapterInfo(&mut query) == 0 }
    }
}
fn mhz(raw: u64) -> Option<f64> {
    (1_000_000..=50_000_000_000)
        .contains(&raw)
        .then_some(raw as f64 / 1e6)
}
fn convert(a: D3DKMT_ADAPTER_PERFDATA, node: D3DKMT_NODE_PERFDATA) -> Sensors {
    // WDDM has no per-field availability flags. Zero is ambiguous here.
    Sensors {
        core_c: (1..=1500)
            .contains(&a.Temperature)
            .then_some(a.Temperature as f64 / 10.),
        memory_mhz: mhz(a.MemoryFrequency),
        core_mhz: mhz(node.Frequency),
        voltage_mv: (1..=3000).contains(&node.Voltage).then_some(node.Voltage),
        power_percent: (1..=3000)
            .contains(&a.Power)
            .then_some(a.Power as f64 / 10.),
        fans: if (1..=30000).contains(&a.FanRPM) {
            vec![a.FanRPM]
        } else {
            vec![]
        },
        ..Default::default()
    }
}
pub fn sample(key: &str) -> Option<Sensors> {
    let (luid, index) = parse(key)?;
    let adapter = Adapter::open(luid)?;
    let mut data = D3DKMT_ADAPTER_PERFDATA {
        PhysicalAdapterIndex: index,
        ..Default::default()
    };
    // Node zero is a specific engine, not necessarily the graphics engine.
    let mut node = D3DKMT_NODE_PERFDATA {
        PhysicalAdapterIndex: index,
        ..Default::default()
    };
    let a = unsafe { adapter.read(KMTQAITYPE_ADAPTERPERFDATA, &mut data) };
    let n = unsafe { adapter.read(KMTQAITYPE_NODEPERFDATA, &mut node) };
    if !a && !n {
        return None;
    }
    if !a {
        data = Default::default();
    }
    if !n {
        node = Default::default();
    }
    Some(convert(data, node))
}
/// Process counters are a different scope from adapter usage. In particular
/// the local budget is assigned to this process, not free space on the card.
#[derive(Debug, Default, Clone, Copy, PartialEq, serde::Serialize)]
pub struct ProcessMemory {
    pub local_bytes: Option<u64>,
    pub budget_bytes: Option<u64>,
    pub nonlocal_bytes: Option<u64>,
    /// Cumulative counter for this process and adapter. Do not sum samples.
    pub evicted_bytes: Option<u64>,
}

pub fn process_memory(key: &str, pid: u32) -> Option<ProcessMemory> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    if pid == 0 {
        return None;
    }
    let (luid, index) = parse(key)?;
    let handle = [PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION]
        .into_iter()
        .find_map(|access| {
            let h = unsafe { OpenProcess(access, 0, pid) };
            (!h.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(h) })
        })?;
    let adapter = Adapter::open(luid)?;
    let query = |group| {
        let mut info = D3DKMT_QUERYVIDEOMEMORYINFO {
            hProcess: handle.as_raw_handle(),
            hAdapter: adapter.0,
            MemorySegmentGroup: group,
            PhysicalAdapterIndex: index,
            ..Default::default()
        };
        (unsafe { D3DKMTQueryVideoMemoryInfo(&raw mut info) } == 0).then_some(info)
    };
    let local = query(D3DKMT_MEMORY_SEGMENT_GROUP_LOCAL);
    let nonlocal = query(D3DKMT_MEMORY_SEGMENT_GROUP_NON_LOCAL);
    let mut stats = D3DKMT_QUERYSTATISTICS {
        Type: D3DKMT_QUERYSTATISTICS_PROCESS_ADAPTER,
        AdapterLuid: luid,
        hProcess: handle.as_raw_handle(),
        ..Default::default()
    };
    // The legacy process-adapter counter has no physical index parameter.
    let evicted_bytes = if index == 0 && unsafe { D3DKMTQueryStatistics(&raw mut stats) } == 0 {
        Some(unsafe {
            stats
                .QueryResult
                .ProcessAdapterInformation
                .CommitmentData
                .TotalBytesEvictedFromProcess
        })
    } else {
        None
    };
    if local.is_none() && nonlocal.is_none() && evicted_bytes.is_none() {
        return None;
    }
    Some(ProcessMemory {
        local_bytes: local.map(|v| v.CurrentUsage),
        budget_bytes: local.map(|v| v.Budget).filter(|v| *v > 0),
        nonlocal_bytes: nonlocal.map(|v| v.CurrentUsage),
        evicted_bytes,
    })
}
#[test]
fn invalid_targets_never_fall_back_to_the_monitor_process() {
    assert!(process_memory("luid_0x00000000_0x00000001_phys_0", 0).is_none());
    assert!(process_memory("bad", std::process::id()).is_none());
}

/// Cross-check PDH with resident bytes in non-aperture segments of this LUID.
/// This diagnostic is adapter-wide, never a per-process ownership estimate.
pub fn resident_segments(key: &str) -> Option<u64> {
    let (luid, index) = parse(key)?;
    if index != 0 {
        return None;
    }
    let mut q = D3DKMT_QUERYSTATISTICS {
        Type: D3DKMT_QUERYSTATISTICS_ADAPTER,
        AdapterLuid: luid,
        ..Default::default()
    };
    unsafe {
        if D3DKMTQueryStatistics(&raw mut q) != 0 {
            return None;
        }
        let count = q.QueryResult.AdapterInformation.NbSegments;
        if !(1..=128).contains(&count) {
            return None;
        }
        let mut total = None;
        for id in 0..count {
            let mut segment = D3DKMT_QUERYSTATISTICS {
                Type: D3DKMT_QUERYSTATISTICS_SEGMENT,
                AdapterLuid: luid,
                Anonymous: D3DKMT_QUERYSTATISTICS_0 {
                    QuerySegment: D3DKMT_QUERYSTATISTICS_QUERY_SEGMENT { SegmentId: id },
                },
                ..Default::default()
            };
            if D3DKMTQueryStatistics(&raw mut segment) != 0 {
                return None;
            }
            let info = segment.QueryResult.SegmentInformation;
            if info.Aperture == 0 {
                total = Some(info.BytesResident.checked_add(total.unwrap_or(0))?);
            }
        }
        total
    }
}
#[test]
fn units_and_missing_values() {
    let data = D3DKMT_ADAPTER_PERFDATA {
        Temperature: 637,
        Power: 391,
        MemoryFrequency: 2_100_000_000,
        FanRPM: 1400,
        ..Default::default()
    };
    let node = D3DKMT_NODE_PERFDATA {
        Voltage: 980,
        Frequency: 1_900_000_000,
        ..Default::default()
    };
    let s = convert(data, node);
    assert_eq!(s.core_c, Some(63.7));
    assert_eq!(s.power_percent, Some(39.1));
    assert_eq!(s.gpu_watts, None);
    assert_eq!(s.core_mhz, Some(1900.));
    assert_eq!(s.voltage_mv, Some(980));
    assert_eq!(s.memory_mhz, Some(2100.));
    assert_eq!(s.fans, vec![1400]);
    let empty = convert(Default::default(), Default::default());
    assert!(empty.core_c.is_none() && empty.fans.is_empty() && empty.core_mhz.is_none());
}
#[test]
fn luid_round_trip() {
    let (id, physical) = parse("luid_0xffffffff_0x00000123_phys_1").unwrap();
    assert_eq!((id.HighPart, id.LowPart, physical), (-1, 291, 1));
    assert!(parse("luid_0x0_0x23").is_none());
}

// Resolve the Windows adapter to its PCI location. Never assume NVML device 0.
pub fn pci_address(key: &str) -> Option<String> {
    let (id, index) = parse(key)?;
    if index != 0 {
        return None;
    }
    let adapter = Adapter::open(id)?;
    let mut a = D3DKMT_ADAPTERADDRESS::default();
    if !unsafe { adapter.read(KMTQAITYPE_ADAPTERADDRESS, &mut a) }
        || a.BusNumber > 255
        || a.DeviceNumber > 31
        || a.FunctionNumber > 7
    {
        return None;
    }
    Some(format!(
        "0000:{:02X}:{:02X}.{}",
        a.BusNumber, a.DeviceNumber, a.FunctionNumber
    ))
}

pub fn node_running_times(key: &str) -> Option<Vec<i64>> {
    let (luid, index) = parse(key)?;
    if index != 0 {
        return None;
    }
    let mut q = D3DKMT_QUERYSTATISTICS {
        Type: D3DKMT_QUERYSTATISTICS_ADAPTER,
        AdapterLuid: luid,
        ..Default::default()
    };
    unsafe {
        if D3DKMTQueryStatistics(&raw mut q) != 0 {
            return None;
        }
        let count = q.QueryResult.AdapterInformation.NodeCount.min(64);
        let mut times = Vec::with_capacity(count as usize);
        for node in 0..count {
            let mut nq = D3DKMT_QUERYSTATISTICS {
                Type: D3DKMT_QUERYSTATISTICS_NODE,
                AdapterLuid: luid,
                Anonymous: D3DKMT_QUERYSTATISTICS_0 {
                    QueryNode: D3DKMT_QUERYSTATISTICS_QUERY_NODE { NodeId: node },
                },
                ..Default::default()
            };
            if D3DKMTQueryStatistics(&raw mut nq) == 0 {
                times.push(nq.QueryResult.NodeInformation.GlobalInformation.RunningTime);
            } else {
                times.push(-1);
            }
        }
        times.iter().any(|&v| v >= 0).then_some(times)
    }
}

pub fn busy_percent(prev: &[i64], curr: &[i64], elapsed: Duration) -> Option<f64> {
    let secs = elapsed.as_secs_f64();
    if prev.is_empty() || prev.len() != curr.len() || secs < 0.05 {
        return None;
    }
    // GlobalInformation.RunningTime is reported in 100 ns ticks.
    let max_delta = prev
        .iter()
        .zip(curr)
        .filter_map(|(&a, &b)| (a >= 0 && b >= a).then_some(b - a))
        .max()?;
    Some((max_delta as f64 / (secs * 100_000.0)).clamp(0.0, 100.0))
}

#[test]
fn node_running_time_utilization_and_bounds() {
    let one_sec = Duration::from_secs(1);
    assert_eq!(
        busy_percent(&[10_000_000, 0], &[15_000_000, 2_000_000], one_sec),
        Some(50.0)
    );
    assert_eq!(busy_percent(&[0], &[20_000_000], one_sec), Some(100.0));
    assert_eq!(
        busy_percent(&[-1, 5_000_000], &[100, 7_500_000], one_sec),
        Some(25.0)
    );
    assert_eq!(busy_percent(&[10], &[10], Duration::from_millis(10)), None);
    assert_eq!(busy_percent(&[10], &[5], one_sec), None);
    assert_eq!(busy_percent(&[], &[], one_sec), None);
}
