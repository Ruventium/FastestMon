//! Optional read-only CPU telemetry. Only the two signed upstream modules
//! compiled into this build are loaded. The user interface cannot supply
//! module bytes, register addresses or arbitrary driver commands.
use std::{ffi::CStr, ptr::null_mut, time::Instant};
use windows_sys::Win32::{
    Foundation::{CloseHandle, FreeLibrary, HANDLE, HMODULE, WAIT_ABANDONED, WAIT_OBJECT_0},
    System::{
        LibraryLoader::{
            GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
            LoadLibraryExW,
        },
        Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
    },
    UI::Shell::{CSIDL_PROGRAM_FILES, SHGetFolderPathW},
};
type Open = unsafe extern "system" fn(*mut HANDLE) -> i32;
type Load = unsafe extern "system" fn(HANDLE, *const u8, usize) -> i32;
type Execute = unsafe extern "system" fn(
    HANDLE,
    *const i8,
    *const u64,
    usize,
    *mut u64,
    usize,
    *mut usize,
) -> i32;
type Close = unsafe extern "system" fn(HANDLE) -> i32;
struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Cpu {
    Intel,
    Amd,
}
fn cpu() -> Option<Cpu> {
    let info = std::arch::x86_64::__cpuid(0);
    let vendor = [
        info.ebx.to_le_bytes(),
        info.edx.to_le_bytes(),
        info.ecx.to_le_bytes(),
    ]
    .concat();
    let id = std::arch::x86_64::__cpuid(1).eax;
    let base = (id >> 8) & 15;
    let family = if base == 15 {
        base + ((id >> 20) & 255)
    } else {
        base
    };
    match vendor.as_slice() {
        b"GenuineIntel" if family == 6 => Some(Cpu::Intel),
        b"AuthenticAMD" if (0x17..=0x1a).contains(&family) => Some(Cpu::Amd),
        _ => None,
    }
}
#[derive(Default, Debug, Clone, Copy)]
pub struct Reading {
    pub status: &'static str,
    pub celsius: Option<f64>,
    pub watts: Option<f64>,
    pub amd: bool,
    pub throttling: Option<bool>,
    pub error: Option<u32>,
}
#[derive(Default)]
pub struct Monitor(Option<Result<Session, Reading>>);
impl Monitor {
    pub fn sample(&mut self) -> Reading {
        match self.0.get_or_insert_with(Session::open) {
            Ok(session) => session.sample(),
            Err(status) => *status,
        }
    }
    #[allow(dead_code)]
    pub fn reset(&mut self) {
        if let Some(Ok(session)) = &mut self.0 {
            session.previous = None;
        }
    }
}
struct Session {
    _lib: Library,
    handle: HANDLE,
    execute: Execute,
    close: Close,
    cpu: Cpu,
    target: Option<u32>,
    unit: Option<f64>,
    previous: Option<(Instant, u32)>,
}
impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            (self.close)(self.handle);
        }
    }
}

fn failure(status: &'static str, code: i32) -> Reading {
    Reading {
        status: if code as u32 == 0x80070005 {
            "access_denied"
        } else {
            status
        },
        error: (code != 0).then_some(code as u32),
        ..Default::default()
    }
}
impl Session {
    fn open() -> Result<Self, Reading> {
        let cpu = cpu().ok_or_else(|| failure("unsupported", 0))?;
        let module: &[u8] = match cpu {
            Cpu::Intel => include_bytes!("../third_party/pawnio/IntelMSR.bin"),
            Cpu::Amd => include_bytes!("../third_party/pawnio/AMDFamily17.bin"),
        };
        // Resolve the system's Program Files folder, never a DLL next to a portable EXE.
        unsafe {
            let mut dir = [0u16; 260];
            if SHGetFolderPathW(
                null_mut(),
                CSIDL_PROGRAM_FILES as i32,
                null_mut(),
                0,
                dir.as_mut_ptr(),
            ) < 0
            {
                return Err(failure("missing", 0));
            }
            let mut path = dir.into_iter().take_while(|c| *c != 0).collect::<Vec<_>>();
            path.extend("\\PawnIO\\PawnIOLib.dll\0".encode_utf16());
            let dll = LoadLibraryExW(
                path.as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
            );
            if dll.is_null() {
                return Err(failure("missing", 0));
            }
            let lib = Library(dll);
            // PawnIOLib.h specifies HRESULT and argument counts in 64-bit cells.
            macro_rules! api {
                ($sym:literal,$ty:ty) => {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(
                        GetProcAddress(dll, concat!($sym, "\0").as_ptr())
                            .ok_or_else(|| failure("incompatible", 0))?,
                    )
                };
            }
            let open = api!("pawnio_open", Open);
            let load = api!("pawnio_load", Load);
            let execute = api!("pawnio_execute", Execute);
            let close = api!("pawnio_close", Close);
            let mut handle = null_mut();
            let code = open(&mut handle);
            if code < 0 || handle.is_null() {
                return Err(failure("driver_error", code));
            }
            let mut s = Session {
                _lib: lib,
                handle,
                execute,
                close,
                cpu,
                target: None,
                unit: None,
                previous: None,
            };
            let code = load(handle, module.as_ptr(), module.len());
            if code < 0 {
                return Err(failure("module_error", code));
            }
            if cpu == Cpu::Intel {
                s.target = s
                    .msr(0x1a2)
                    .map(|v| (v >> 16) & 255)
                    .filter(|v| (60..=125).contains(v));
            }
            let units = match cpu {
                Cpu::Intel => 0x606,
                Cpu::Amd => 0xc0010299,
            };
            s.unit = s
                .msr(units)
                .map(|v| ((v >> 8) & 31) as i32)
                .filter(|n| *n > 0)
                .map(|n| 2f64.powi(-n));
            Ok(s)
        }
    }
    fn read(&self, command: &CStr, register: u64) -> Option<u32> {
        let mut out = 0;
        let mut count = 0;
        let code = unsafe {
            (self.execute)(
                self.handle,
                command.as_ptr(),
                &register,
                1,
                &mut out,
                1,
                &mut count,
            )
        };
        (code >= 0 && count == 1).then_some(out as u32)
    }
    fn msr(&self, register: u64) -> Option<u32> {
        self.read(c"ioctl_read_msr", register)
    }
    fn amd_temp(&self) -> Option<f64> {
        // The upstream module requires the shared PCI lock for SMN access.
        // Skip a busy sample instead of delaying the monitoring loop.
        unsafe {
            let lock = CreateMutexW(null_mut(), 0, windows_sys::core::w!("Global\\Access_PCI"));
            if lock.is_null() {
                return None;
            }
            let result = if matches!(
                WaitForSingleObject(lock, 25),
                WAIT_OBJECT_0 | WAIT_ABANDONED
            ) {
                let raw = self.read(c"ioctl_read_smn", 0x59800);
                ReleaseMutex(lock);
                raw.and_then(amd_tctl)
            } else {
                None
            };
            CloseHandle(lock);
            result
        }
    }
    fn sample(&mut self) -> Reading {
        let (celsius, throttling) = match self.cpu {
            Cpu::Intel => {
                let status = self.msr(0x1b1);
                (
                    self.target
                        .zip(status)
                        .and_then(|(tj, s)| intel_package(tj, s)),
                    intel_throttling(status),
                )
            }
            Cpu::Amd => (self.amd_temp(), None),
        };
        let energy = self.msr(match self.cpu {
            Cpu::Intel => 0x611,
            Cpu::Amd => 0xc001029b,
        });
        let now = Instant::now();
        let watts = self
            .previous
            .zip(energy)
            .zip(self.unit)
            .and_then(|(((t, e0), e1), unit)| {
                power(e0, e1, unit, now.duration_since(t).as_secs_f64())
            });
        self.previous = energy.map(|n| (now, n));
        Reading {
            status: match (celsius, watts) {
                (Some(_), Some(_)) => "ok",
                (None, None) => "no_data",
                _ => "partial",
            },
            celsius,
            watts,
            amd: self.cpu == Cpu::Amd,
            throttling,
            error: None,
        }
    }
}
fn intel_throttling(status: Option<u32>) -> Option<bool> {
    status
        .filter(|&st| st != 0 && st != u32::MAX)
        .map(|st| st & 1 != 0)
}
fn intel_package(tj: u32, status: u32) -> Option<f64> {
    if status == u32::MAX || status == 0 {
        return None;
    }
    let temp = tj as i32 - ((status >> 16) & 127) as i32;
    (-10..=125).contains(&temp).then_some(temp as f64)
}
fn amd_tctl(value: u32) -> Option<f64> {
    if value == 0 || value == u32::MAX {
        return None;
    }
    let adjust = if value & (1 << 19) != 0 || (value >> 16) & 3 == 3 {
        49.
    } else {
        0.
    };
    let c = (value >> 21) as f64 * 0.125 - adjust;
    (-10.0..=125.).contains(&c).then_some(c)
}
fn power(before: u32, after: u32, joules: f64, dt: f64) -> Option<f64> {
    // The 32-bit package energy counter wraps. Discard stale and reset samples.
    let w = after.wrapping_sub(before) as f64 * joules / dt;
    ((0.05..=5.0).contains(&dt) && w > 0. && w <= 1500.).then_some(w)
}
#[test]
fn intel_throttling_bit_and_invalid_guards() {
    for invalid in [None, Some(0), Some(u32::MAX)] {
        assert_eq!(intel_throttling(invalid), None);
    }
    assert_eq!(intel_throttling(Some(64 << 16)), Some(false));
    assert_eq!(intel_throttling(Some((64 << 16) | 1)), Some(true));
}
#[test]
fn temperature_decoding() {
    assert_eq!(intel_package(100, 64 << 16), Some(36.));
    assert_eq!(intel_package(100, 0), None);
    assert_eq!(amd_tctl(360 << 21), Some(45.));
    assert_eq!(amd_tctl((752 << 21) | (1 << 19)), Some(45.));
    assert_eq!(amd_tctl(u32::MAX), None);
}
#[test]
fn energy_window() {
    assert_eq!(power(5, 16389, 1. / 16384., 0.5), Some(2.));
    assert_eq!(power(u32::MAX - 99, 100, 0.25, 1.), Some(50.));
    assert_eq!(power(900000, 1, 1. / 16384., 1.), None);
    assert_eq!(power(4, 4, 1., 1.), None);
    assert_eq!(power(0, 1, 1., 6.), None);
}
