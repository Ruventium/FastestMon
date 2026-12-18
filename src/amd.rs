//! Read-only AMD Display Library (ADL2) GPU telemetry.
//! Loads atiadlxx.dll strictly from System32; no bundled driver binaries.
use crate::{intel::Sensors, metrics::wide};
use std::{ffi::c_void, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE},
    System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
};

const ADL_OK: i32 = 0;
const ADL_MAX_PATH: usize = 256;
const ADL_PMLOG_MAX_SENSORS: usize = 256;
const AMD_VENDOR_ID: i32 = 0x1002;

const ADL_PMLOG_CLK_GFXCLK: usize = 1;
const ADL_PMLOG_CLK_MEMCLK: usize = 2;
const ADL_PMLOG_TEMPERATURE_EDGE: usize = 8;
const ADL_PMLOG_TEMPERATURE_MEM: usize = 9;
const ADL_PMLOG_FAN_RPM: usize = 14;
const ADL_PMLOG_FAN_PERCENTAGE: usize = 15;
const ADL_PMLOG_GFX_VOLTAGE: usize = 21;
const ADL_PMLOG_ASIC_POWER: usize = 23;
const ADL_PMLOG_TEMPERATURE_HOTSPOT: usize = 27;
const ADL_PMLOG_TEMPERATURE_GFX: usize = 28;
const ADL_PMLOG_GFX_POWER: usize = 30;
const ADL_PMLOG_THROTTLER_STATUS: usize = 35;
const ADL_PMLOG_BOARD_POWER: usize = 73;

type AdlContext = *mut c_void;
type AdlMalloc = unsafe extern "system" fn(i32) -> *mut c_void;
type FnMainCreate = unsafe extern "system" fn(AdlMalloc, i32, *mut AdlContext) -> i32;
type FnMainDestroy = unsafe extern "system" fn(AdlContext) -> i32;
type FnNumAdapters = unsafe extern "system" fn(AdlContext, *mut i32) -> i32;
type FnAdapterInfoGet = unsafe extern "system" fn(AdlContext, *mut AdapterInfo, i32) -> i32;
type FnQueryPmLog = unsafe extern "system" fn(AdlContext, i32, *mut AdlPmLogDataOutput) -> i32;

#[repr(C)]
#[derive(Clone, Copy)]
struct AdapterInfo {
    size: i32,
    adapter_index: i32,
    udid: [u8; ADL_MAX_PATH],
    bus_number: i32,
    device_number: i32,
    function_number: i32,
    vendor_id: i32,
    adapter_name: [u8; ADL_MAX_PATH],
    display_name: [u8; ADL_MAX_PATH],
    present: i32,
    exist: i32,
    driver_path: [u8; ADL_MAX_PATH],
    driver_path_ext: [u8; ADL_MAX_PATH],
    pnp_string: [u8; ADL_MAX_PATH],
    os_display_index: i32,
}

impl Default for AdapterInfo {
    fn default() -> Self {
        Self {
            size: size_of::<Self>() as i32,
            adapter_index: 0,
            udid: [0; ADL_MAX_PATH],
            bus_number: 0,
            device_number: 0,
            function_number: 0,
            vendor_id: 0,
            adapter_name: [0; ADL_MAX_PATH],
            display_name: [0; ADL_MAX_PATH],
            present: 0,
            exist: 0,
            driver_path: [0; ADL_MAX_PATH],
            driver_path_ext: [0; ADL_MAX_PATH],
            pnp_string: [0; ADL_MAX_PATH],
            os_display_index: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct AdlSingleSensorData {
    pub supported: i32,
    pub value: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AdlPmLogDataOutput {
    pub size: i32,
    pub sensors: [AdlSingleSensorData; ADL_PMLOG_MAX_SENSORS],
}

impl Default for AdlPmLogDataOutput {
    fn default() -> Self {
        Self {
            size: size_of::<Self>() as i32,
            sensors: [AdlSingleSensorData::default(); ADL_PMLOG_MAX_SENSORS],
        }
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

pub struct Adl {
    _ucrt: Library,
    _library: Library,
    destroy: FnMainDestroy,
    context: AdlContext,
    num_adapters: FnNumAdapters,
    adapter_info: FnAdapterInfoGet,
    query_pmlog: FnQueryPmLog,
}

impl Drop for Adl {
    fn drop(&mut self) {
        unsafe {
            (self.destroy)(self.context);
        }
    }
}

fn parse_pci_bdf(addr: &str) -> Option<(i32, i32, i32)> {
    let mut parts = addr.split(':');
    let _domain = parts.next()?;
    let bus = i32::from_str_radix(parts.next()?, 16).ok()?;
    let mut dev_fn = parts.next()?.split('.');
    let dev = i32::from_str_radix(dev_fn.next()?, 16).ok()?;
    let func = i32::from_str_radix(dev_fn.next()?, 16).ok()?;
    Some((bus, dev, func))
}

fn sensor_in_range(out: &AdlPmLogDataOutput, idx: usize, min: i32, max: i32) -> Option<f64> {
    let entry = out.sensors.get(idx)?;
    (entry.supported != 0 && entry.value >= min && entry.value <= max).then_some(entry.value as f64)
}

pub fn adl_throttle_label(bits: u32) -> &'static str {
    if bits & (1 << 1) != 0 {
        "THM"
    } else if bits & (1 << 0) != 0 {
        "PWR"
    } else if bits & (1 << 2) != 0 {
        "HW"
    } else {
        ""
    }
}

pub fn decode_pmlog(out: &AdlPmLogDataOutput) -> Option<Sensors> {
    let core_c = sensor_in_range(out, ADL_PMLOG_TEMPERATURE_EDGE, 1, 130)
        .or_else(|| sensor_in_range(out, ADL_PMLOG_TEMPERATURE_GFX, 1, 130));
    // Junction and edge temperature are distinct sensors.
    let hotspot_c = sensor_in_range(out, ADL_PMLOG_TEMPERATURE_HOTSPOT, 1, 130);
    let memory_c = sensor_in_range(out, ADL_PMLOG_TEMPERATURE_MEM, 1, 130);
    let core_mhz = sensor_in_range(out, ADL_PMLOG_CLK_GFXCLK, 50, 6000);
    let memory_mhz = sensor_in_range(out, ADL_PMLOG_CLK_MEMCLK, 50, 8000);
    let gpu_watts = sensor_in_range(out, ADL_PMLOG_BOARD_POWER, 1, 1000)
        .or_else(|| sensor_in_range(out, ADL_PMLOG_ASIC_POWER, 1, 1000))
        .or_else(|| sensor_in_range(out, ADL_PMLOG_GFX_POWER, 1, 1000));
    let fans = sensor_in_range(out, ADL_PMLOG_FAN_RPM, 0, 15000)
        .map(|rpm| vec![rpm as u32])
        .unwrap_or_default();
    let fan_percent = sensor_in_range(out, ADL_PMLOG_FAN_PERCENTAGE, 0, 100).map(|p| p as u32);
    let voltage_mv = sensor_in_range(out, ADL_PMLOG_GFX_VOLTAGE, 100, 2500).map(|v| v as u32);
    let throt_bits = out
        .sensors
        .get(ADL_PMLOG_THROTTLER_STATUS)
        .filter(|s| s.supported != 0)
        .map(|s| s.value as u32)
        .unwrap_or(0);
    let throttle = adl_throttle_label(throt_bits);

    let d = Sensors {
        core_c,
        hotspot_c,
        memory_c,
        core_mhz,
        memory_mhz,
        gpu_watts,
        fans,
        fan_percent,
        power_percent: None,
        voltage_mv,
        throttle,
    };
    (d.core_c.is_some()
        || d.hotspot_c.is_some()
        || d.memory_c.is_some()
        || d.core_mhz.is_some()
        || d.memory_mhz.is_some()
        || d.gpu_watts.is_some()
        || !d.fans.is_empty()
        || d.fan_percent.is_some()
        || d.voltage_mv.is_some()
        || !d.throttle.is_empty())
    .then_some(d)
}

impl Adl {
    pub fn open() -> Option<Self> {
        unsafe {
            let ucrt_mod = LoadLibraryExW(
                wide("ucrtbase.dll").as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if ucrt_mod.is_null() {
                return None;
            }
            let ucrt = Library(ucrt_mod);
            let malloc_fn: AdlMalloc =
                GetProcAddress(ucrt_mod, c"malloc".as_ptr().cast()).map(|f| {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, AdlMalloc>(f)
                })?;

            let module = LoadLibraryExW(
                wide("atiadlxx.dll").as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if module.is_null() {
                return None;
            }
            let library = Library(module);
            macro_rules! symbol {
                ($name:literal, $ty:ty) => {
                    GetProcAddress(module, concat!($name, "\0").as_ptr()).map(|f| {
                        std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(f)
                    })?
                };
            }
            let create = symbol!("ADL2_Main_Control_Create", FnMainCreate);
            let destroy = symbol!("ADL2_Main_Control_Destroy", FnMainDestroy);
            let num_adapters = symbol!("ADL2_Adapter_NumberOfAdapters_Get", FnNumAdapters);
            let adapter_info = symbol!("ADL2_Adapter_AdapterInfo_Get", FnAdapterInfoGet);
            let query_pmlog = symbol!("ADL2_New_QueryPMLogData_Get", FnQueryPmLog);

            let mut context: AdlContext = null_mut();
            if create(malloc_fn, 1, &raw mut context) != ADL_OK || context.is_null() {
                return None;
            }
            Some(Self {
                _ucrt: ucrt,
                _library: library,
                destroy,
                context,
                num_adapters,
                adapter_info,
                query_pmlog,
            })
        }
    }

    fn find_adapter(&self, adapter: &str) -> Option<i32> {
        let mut count: i32 = 0;
        if unsafe { (self.num_adapters)(self.context, &raw mut count) } != ADL_OK || count <= 0 {
            return None;
        }
        let n = (count as usize).min(64);
        let mut infos = vec![AdapterInfo::default(); n];
        let bytes = (n * size_of::<AdapterInfo>()) as i32;
        if unsafe { (self.adapter_info)(self.context, infos.as_mut_ptr(), bytes) } != ADL_OK {
            return None;
        }
        if let Some((bus, dev, func)) = crate::wddm::pci_address(adapter)
            .as_deref()
            .and_then(parse_pci_bdf)
            && let Some(found) = infos.iter().find(|info| {
                info.vendor_id == AMD_VENDOR_ID
                    && info.bus_number == bus
                    && info.device_number == dev
                    && info.function_number == func
            })
        {
            return Some(found.adapter_index);
        }
        infos
            .iter()
            .find(|info| info.vendor_id == AMD_VENDOR_ID && info.present != 0)
            .map(|info| info.adapter_index)
    }

    pub fn sample(&self, adapter: &str) -> Option<Sensors> {
        let idx = self.find_adapter(adapter)?;
        let mut out = AdlPmLogDataOutput::default();
        if unsafe { (self.query_pmlog)(self.context, idx, &raw mut out) } != ADL_OK {
            return None;
        }
        decode_pmlog(&out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotspot_does_not_masquerade_as_edge_temperature() {
        let mut data = AdlPmLogDataOutput::default();
        data.sensors[ADL_PMLOG_TEMPERATURE_HOTSPOT].supported = 1;
        data.sensors[ADL_PMLOG_TEMPERATURE_HOTSPOT].value = 80;
        let decoded = decode_pmlog(&data).unwrap();
        assert_eq!(decoded.core_c, None);
        assert_eq!(decoded.hotspot_c, Some(80.));
    }

    #[test]
    fn adl_abi_sizes_and_decoding_reject_sentinel_and_unsupported_values() {
        assert_eq!(size_of::<AdapterInfo>(), 1572);
        assert_eq!(size_of::<AdlSingleSensorData>(), 8);
        assert_eq!(size_of::<AdlPmLogDataOutput>(), 2052);
        assert_eq!(parse_pci_bdf("0000:0B:00.0"), Some((11, 0, 0)));

        let empty = AdlPmLogDataOutput::default();
        assert!(decode_pmlog(&empty).is_none());

        let mut out = AdlPmLogDataOutput::default();
        out.sensors[ADL_PMLOG_TEMPERATURE_EDGE] = AdlSingleSensorData {
            supported: 1,
            value: 67,
        };
        out.sensors[ADL_PMLOG_TEMPERATURE_MEM] = AdlSingleSensorData {
            supported: 1,
            value: 76,
        };
        out.sensors[ADL_PMLOG_CLK_GFXCLK] = AdlSingleSensorData {
            supported: 1,
            value: 2480,
        };
        out.sensors[ADL_PMLOG_CLK_MEMCLK] = AdlSingleSensorData {
            supported: 1,
            value: 2000,
        };
        out.sensors[ADL_PMLOG_BOARD_POWER] = AdlSingleSensorData {
            supported: 1,
            value: 195,
        };
        out.sensors[ADL_PMLOG_FAN_RPM] = AdlSingleSensorData {
            supported: 1,
            value: 1450,
        };
        out.sensors[ADL_PMLOG_FAN_PERCENTAGE] = AdlSingleSensorData {
            supported: 1,
            value: 48,
        };
        out.sensors[ADL_PMLOG_GFX_VOLTAGE] = AdlSingleSensorData {
            supported: 1,
            value: 1120,
        };
        out.sensors[ADL_PMLOG_THROTTLER_STATUS] = AdlSingleSensorData {
            supported: 1,
            value: 1,
        };

        let s = decode_pmlog(&out).unwrap();
        assert_eq!(s.core_c, Some(67.0));
        assert_eq!(s.memory_c, Some(76.0));
        assert_eq!(s.core_mhz, Some(2480.0));
        assert_eq!(s.memory_mhz, Some(2000.0));
        assert_eq!(s.gpu_watts, Some(195.0));
        assert_eq!(s.fans, vec![1450]);
        assert_eq!(s.fan_percent, Some(48));
        assert_eq!(s.voltage_mv, Some(1120));
        assert_eq!(s.throttle, "PWR");

        let mut invalid = AdlPmLogDataOutput::default();
        invalid.sensors[ADL_PMLOG_TEMPERATURE_EDGE] = AdlSingleSensorData {
            supported: 1,
            value: -10,
        };
        invalid.sensors[ADL_PMLOG_BOARD_POWER] = AdlSingleSensorData {
            supported: 1,
            value: 9999,
        };
        invalid.sensors[ADL_PMLOG_CLK_GFXCLK] = AdlSingleSensorData {
            supported: 0,
            value: 2500,
        };
        assert!(decode_pmlog(&invalid).is_none());

        assert_eq!(adl_throttle_label(0), "");
        assert_eq!(adl_throttle_label(2), "THM");
        assert_eq!(adl_throttle_label(1), "PWR");
        assert_eq!(adl_throttle_label(4), "HW");
    }
}
