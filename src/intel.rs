//! Read-only IGCL 1.1 telemetry. Resolve the optional driver only from System32.
//! The driver reports Windows adapter LUIDs, so PDH and IGCL can be joined without
//! relying on display names or on the enumeration order of integrated/discrete GPUs.
use std::{collections::HashMap, ffi::c_void, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE},
    System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
};

#[derive(Debug, Default, Clone)]
pub struct Sensors {
    pub core_c: Option<f64>,
    pub hotspot_c: Option<f64>,
    pub memory_c: Option<f64>,
    pub core_mhz: Option<f64>,
    pub memory_mhz: Option<f64>,
    pub gpu_watts: Option<f64>,
    pub fans: Vec<u32>,
    pub fan_percent: Option<u32>,
    pub power_percent: Option<f64>,
    pub voltage_mv: Option<u32>,
    pub throttle: &'static str,
}

type Handle = *mut c_void;
type Init = unsafe extern "system" fn(*mut InitArgs, *mut Handle) -> u32;
type Close = unsafe extern "system" fn(Handle) -> u32;
type Enumerate = unsafe extern "system" fn(Handle, *mut u32, *mut Handle) -> u32;
type Properties = unsafe extern "system" fn(Handle, *mut Adapter) -> u32;
type Read = unsafe extern "system" fn(Handle, *mut Telemetry) -> u32;

#[repr(C)]
struct InitArgs {
    size: u32,
    version: u8,
    app_version: u32,
    flags: u32,
    supported: u32,
    uid: [u8; 16],
}
#[repr(C)]
struct Adapter {
    size: u32,
    version: u8,
    id: *mut u64,
    id_size: u32,
    unused: [u8; 300],
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Item {
    supported: u8,
    unit: u32,
    kind: u32,
    bits: u64,
}
impl Item {
    fn number(self, unit: u32) -> Option<f64> {
        if self.supported != 1 || self.unit != unit {
            return None;
        }
        let v = match self.kind {
            4 => self.bits as i32 as f64,
            5 => self.bits as u32 as f64,
            6 => self.bits as i64 as f64,
            7 => self.bits as f64,
            8 => f32::from_bits(self.bits as u32) as f64,
            9 => f64::from_bits(self.bits),
            _ => return None,
        };
        (v.is_finite() && v >= 0.).then_some(v)
    }
}
// Unused IGCL fields are kept as opaque storage. Validate offsets at compile time
// against the x64 ABI of ctl_power_telemetry_t before allowing a driver call.
#[repr(C)]
struct Telemetry {
    size: u32,
    version: u8,
    time: Item,
    energy: Item,
    voltage: Item,
    core_clock: Item,
    core_temp: Item,
    activity: [u8; 128],
    memory_clock: Item,
    memory_activity: [u8; 72],
    memory_temp: Item,
    board: [u8; 312],
    fans: [Item; 5],
    tail: [u8; 216],
}
const _: () = {
    assert!(size_of::<InitArgs>() == 36 && size_of::<Adapter>() == 320);
    assert!(size_of::<Item>() == 24 && size_of::<Telemetry>() == 1024);
    assert!(std::mem::offset_of!(Telemetry, memory_clock) == 256);
    assert!(std::mem::offset_of!(Telemetry, memory_temp) == 352);
    assert!(std::mem::offset_of!(Telemetry, fans) == 688);
};
#[derive(Default)]
struct Energy(Option<(f64, f64)>);
impl Energy {
    fn update(&mut self, time: Option<f64>, energy: Option<f64>) -> Option<f64> {
        let previous = self.0;
        self.0 = time.zip(energy);
        let (t0, e0) = previous?;
        let (t, e) = self.0?;
        let dt = t - t0;
        if !(0.05..=5.).contains(&dt) || e <= e0 {
            return None;
        }
        let watts = (e - e0) / dt;
        (watts <= 2000.).then_some(watts)
    }
}
struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}
pub struct Intel {
    _library: Library,
    api: Handle,
    close: Close,
    read: Read,
    devices: HashMap<String, Handle>,
    previous: Energy,
    last: Handle,
}
impl Drop for Intel {
    fn drop(&mut self) {
        unsafe {
            (self.close)(self.api);
        }
    }
}
impl Intel {
    pub fn open() -> Option<Self> {
        // Safety: the loader stays alive through ctlClose. Each export is paired
        // with its corresponding IGCL ABI type. Handles stay on the sampler thread.
        unsafe {
            let dll = LoadLibraryExW(
                crate::metrics::wide("ControlLib.dll").as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if dll.is_null() {
                return None;
            }
            let library = Library(dll);
            macro_rules! function {
                ($name:expr,$ty:ty) => {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(
                        GetProcAddress(dll, $name.as_ptr().cast())?,
                    )
                };
            }
            let init = function!(c"ctlInit", Init);
            let enumerate = function!(c"ctlEnumerateDevices", Enumerate);
            let properties = function!(c"ctlGetDeviceProperties", Properties);
            let read = function!(c"ctlPowerTelemetryGet", Read);
            let close = function!(c"ctlClose", Close);
            let mut api = null_mut();
            let mut args = InitArgs {
                size: 36,
                version: 0,
                app_version: 0x10001,
                // IGCL native telemetry works on B580 without also loading Level Zero.
                flags: 0,
                supported: 0,
                uid: [0; 16],
            };
            if init(&mut args, &mut api) != 0 || api.is_null() {
                return None;
            }
            let mut result = Self {
                _library: library,
                api,
                close,
                read,
                devices: HashMap::new(),
                previous: Energy::default(),
                last: null_mut(),
            };
            let mut count = 0;
            if enumerate(api, &mut count, null_mut()) != 0 || !(1..=64).contains(&count) {
                return None;
            }
            let mut list = vec![null_mut(); count as usize];
            if enumerate(api, &mut count, list.as_mut_ptr()) != 0 {
                return None;
            }
            for dev in list
                .into_iter()
                .take(count as usize)
                .filter(|p| !p.is_null())
            {
                let mut luid = 0u64;
                let mut desc = Adapter {
                    size: 320,
                    version: 0,
                    id: &mut luid,
                    id_size: 8,
                    unused: [0; 300],
                };
                if properties(dev, &mut desc) == 0 && desc.id_size == 8 && luid != 0 {
                    result.devices.insert(
                        format!("luid_0x{:08x}_0x{:08x}", luid >> 32, luid as u32),
                        dev,
                    );
                }
            }
            Some(result)
        }
    }
    pub fn sample(&mut self, key: &str) -> Sensors {
        let dev = self.devices.get(key).copied().unwrap_or(null_mut());
        if dev != self.last {
            self.previous = Energy::default();
            self.last = dev;
        }
        if dev.is_null() {
            return Sensors::default();
        }
        // All fields are plain numeric values. The driver fills supported items.
        let mut t: Telemetry = unsafe { std::mem::zeroed() };
        t.size = size_of::<Telemetry>() as u32;
        if unsafe { (self.read)(dev, &mut t) } != 0 {
            self.previous = Energy::default();
            return Sensors::default();
        }
        Sensors {
            hotspot_c: None,
            core_c: t.core_temp.number(5).filter(|v| *v < 180.),
            memory_c: t.memory_temp.number(5).filter(|v| *v < 180.),
            core_mhz: t.core_clock.number(0),
            memory_mhz: t.memory_clock.number(0),
            gpu_watts: self.previous.update(t.time.number(7), t.energy.number(6)),
            power_percent: None,
            voltage_mv: None,
            fans: t
                .fans
                .iter()
                .filter_map(|i| i.number(9))
                .filter(|v| *v <= 30000.)
                .map(|v| v.round() as u32)
                .collect(),
            fan_percent: None,
            throttle: "",
        }
    }
}
#[test]
fn energy_requires_two_valid_samples() {
    let mut e = Energy::default();
    assert_eq!(e.update(Some(1.), Some(200.)), None);
    assert_eq!(e.update(Some(1.5), Some(217.)), Some(34.));
    assert_eq!(e.update(Some(2.), Some(0.)), None);
    assert_eq!(e.update(Some(3.), Some(0.)), None);
    assert_eq!(e.update(None, None), None);
    assert_eq!(e.update(Some(4.), Some(40.)), None);
}
#[test]
fn unavailable_is_distinct_from_stopped_fan() {
    let i = Item {
        kind: 9,
        unit: 9,
        supported: 1,
        bits: 0,
    };
    assert_eq!(i.number(9), Some(0.));
    assert_eq!(i.number(5), None);
    assert_eq!(Item { supported: 0, ..i }.number(9), None);
    assert_eq!(
        Item {
            bits: f64::NAN.to_bits(),
            ..i
        }
        .number(9),
        None
    );
}
