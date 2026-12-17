//! Read-only NVML telemetry. The installed NVIDIA driver owns nvml.dll.
//! The system directory is the only search location. No bundled drivers.
use crate::{intel::Sensors, metrics::wide};
use std::{
    ffi::{CString, c_void},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE},
    System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
};

type Device = *mut c_void;
type Lifecycle = unsafe extern "C" fn() -> i32;
type Find = unsafe extern "C" fn(*const i8, *mut Device) -> i32;
type Read = unsafe extern "C" fn(Device, *mut u32) -> i32;
type Query = unsafe extern "C" fn(Device, u32, *mut u32) -> i32;
type FlagsQuery = unsafe extern "C" fn(Device, *mut u64) -> i32;
type FanRead = unsafe extern "C" fn(Device, *mut Fan) -> i32;
#[repr(C)]
struct Fan {
    version: u32,
    index: u32,
    rpm: u32,
}
struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}
pub struct Nvml {
    _library: Library,
    shutdown: Lifecycle,
    find: Find,
    power: Option<Read>,
    temperature: Option<Query>,
    clock: Option<Query>,
    fan_count: Option<Read>,
    fan_rpm: Option<FanRead>,
    fan_percent: Option<Read>,
    throttle_reasons: Option<FlagsQuery>,
}
impl Drop for Nvml {
    fn drop(&mut self) {
        unsafe {
            (self.shutdown)();
        }
    }
}
fn reading(status: i32, value: u32, max: u32) -> Option<u32> {
    (status == 0 && value <= max).then_some(value)
}
fn throttle_label(bits: u64) -> &'static str {
    if bits & 0x60 != 0 {
        "THM"
    } else if bits & 0x84 != 0 {
        "PWR"
    } else if bits & 0x08 != 0 {
        "HW"
    } else {
        ""
    }
}
impl Nvml {
    pub fn open() -> Option<Self> {
        unsafe {
            let module = LoadLibraryExW(
                wide("nvml.dll").as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if module.is_null() {
                return None;
            }
            let library = Library(module);
            // Signatures match the named exports of NVIDIA's public nvml.h.
            macro_rules! symbol {
                ($name:literal,$ty:ty) => {
                    GetProcAddress(module, concat!($name, "\0").as_ptr()).map(|f| {
                        std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(f)
                    })
                };
            }
            let init = symbol!("nvmlInit_v2", Lifecycle)?;
            let shutdown = symbol!("nvmlShutdown", Lifecycle)?;
            let find = symbol!("nvmlDeviceGetHandleByPciBusId_v2", Find)?;
            if init() != 0 {
                return None;
            }
            Some(Self {
                _library: library,
                shutdown,
                find,
                power: symbol!("nvmlDeviceGetPowerUsage", Read),
                temperature: symbol!("nvmlDeviceGetTemperature", Query),
                clock: symbol!("nvmlDeviceGetClockInfo", Query),
                fan_count: symbol!("nvmlDeviceGetNumFans", Read),
                fan_rpm: symbol!("nvmlDeviceGetFanSpeedRPM", FanRead),
                fan_percent: symbol!("nvmlDeviceGetFanSpeed", Read),
                throttle_reasons: symbol!("nvmlDeviceGetCurrentClocksThrottleReasons", FlagsQuery),
            })
        }
    }
    pub fn sample(&self, adapter: &str) -> Option<Sensors> {
        let bus = CString::new(crate::wddm::pci_address(adapter)?).ok()?;
        let mut device = null_mut();
        if unsafe { (self.find)(bus.as_ptr(), &mut device) } != 0 || device.is_null() {
            return None;
        }
        let read = |f: Option<Read>, max| {
            let mut n = 0;
            reading(unsafe { f?(device, &mut n) }, n, max)
        };
        let query = |f: Option<Query>, kind, max| {
            let mut n = 0;
            reading(unsafe { f?(device, kind, &mut n) }, n, max).map(f64::from)
        };
        let mut fans = vec![];
        if let Some(rpm) = self.fan_rpm
            && let Some(count) = read(self.fan_count, 16)
        {
            for index in 0..count {
                let mut fan = Fan {
                    version: (1 << 24) | size_of::<Fan>() as u32,
                    index,
                    rpm: 0,
                };
                if let Some(n) = reading(unsafe { rpm(device, &mut fan) }, fan.rpm, 30000) {
                    fans.push(n);
                }
            }
        }
        let fan_percent = if fans.is_empty() {
            read(self.fan_percent, 100)
        } else {
            None
        };
        let mut reasons = 0u64;
        let throttle = self
            .throttle_reasons
            .filter(|f| unsafe { f(device, &mut reasons) } == 0)
            .map_or("", |_| throttle_label(reasons));
        let d = Sensors {
            core_c: query(self.temperature, 0, 150),
            core_mhz: query(self.clock, 0, 10000),
            memory_mhz: query(self.clock, 2, 50000),
            gpu_watts: read(self.power, 2_000_000).map(|v| v as f64 / 1000.),
            fans,
            fan_percent,
            throttle,
            ..Default::default()
        };
        (d.core_c.is_some()
            || d.core_mhz.is_some()
            || d.memory_mhz.is_some()
            || d.gpu_watts.is_some()
            || !d.fans.is_empty()
            || d.fan_percent.is_some()
            || !d.throttle.is_empty())
        .then_some(d)
    }
}
#[test]
fn reject_failed_or_sentinel_values() {
    assert_eq!(reading(3, 0, 200), None);
    assert_eq!(reading(0, u32::MAX, 30000), None);
    assert_eq!(reading(0, 0, 30000), Some(0));
    assert_eq!(reading(0, 100, 100), Some(100));
    assert_eq!(reading(0, 101, 100), None);
    assert_eq!(size_of::<Fan>(), 12);
    assert_eq!(throttle_label(0x03), "");
    assert_eq!(throttle_label(0x08), "HW");
    assert_eq!(throttle_label(0x04), "PWR");
    assert_eq!(throttle_label(0x80), "PWR");
    assert_eq!(throttle_label(0x20), "THM");
    assert_eq!(throttle_label(0x44), "THM");
}
