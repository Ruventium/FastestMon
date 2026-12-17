//! Driver-level FPS limiter backed by NVIDIA DRS (`nvapi64.dll` from System32)
//! with a crash-safe restore journal and zero DLL injection into game processes.
use crate::metrics::wide;
use serde::{Deserialize, Serialize};
use std::{
    ffi::c_void,
    fs,
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::HMODULE,
    System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
};

const FRL_FPS_ID: u32 = 0x1083_5002;
const DRS_SETTING_LEN: usize = 12320;
const DRS_SETTING_VER: u32 = (1 << 16) | DRS_SETTING_LEN as u32;

const NVAPI_INIT: u32 = 0x0150_E828;
const DRS_CREATE_SESSION: u32 = 0x0694_D52E;
const DRS_DESTROY_SESSION: u32 = 0xDAD9_CFF8;
const DRS_LOAD_SETTINGS: u32 = 0x375D_BD6B;
const DRS_SAVE_SETTINGS: u32 = 0xFCBC_7E14;
const DRS_GET_BASE_PROFILE: u32 = 0x617B_FF9F;
const DRS_GET_SETTING: u32 = 0x73BF_8338;
const DRS_SET_SETTING: u32 = 0x577D_D202;
const DRS_DELETE_PROFILE_SETTING: u32 = 0xE4A2_6362;
const DRS_RESTORE_PROFILE_DEFAULT: u32 = 0x53F0_381E;

const ID_WORD: usize = 4100 / 4;
const TYPE_WORD: usize = 4104 / 4;
const PREDEF_WORD: usize = 4112 / 4;
const VALUE_WORD: usize = 8220 / 4;

type Handle = *mut c_void;
type QueryFn = unsafe extern "C" fn(u32) -> *const c_void;
type InitFn = unsafe extern "C" fn() -> i32;
type CreateSessionFn = unsafe extern "C" fn(*mut Handle) -> i32;
type HandleFn = unsafe extern "C" fn(Handle) -> i32;
type BaseProfileFn = unsafe extern "C" fn(Handle, *mut Handle) -> i32;
type ProfileSettingFn = unsafe extern "C" fn(Handle, Handle, u32, *mut DrsSetting) -> i32;
type SetSettingFn = unsafe extern "C" fn(Handle, Handle, *mut DrsSetting) -> i32;
type ProfileKeyFn = unsafe extern "C" fn(Handle, Handle, u32) -> i32;

#[repr(C)]
struct DrsSetting([u32; DRS_SETTING_LEN / 4]);

impl DrsSetting {
    fn new() -> Self {
        let mut buf = [0u32; DRS_SETTING_LEN / 4];
        buf[0] = DRS_SETTING_VER;
        Self(buf)
    }

    fn set_dword(&mut self, id: u32, value: u32) {
        self.0[ID_WORD] = id;
        self.0[TYPE_WORD] = 0;
        self.0[VALUE_WORD] = value;
    }

    fn dword_state(&self) -> (u32, bool) {
        (self.0[VALUE_WORD], self.0[PREDEF_WORD] != 0)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct RestorePoint {
    pub had_value: bool,
    pub was_predefined: bool,
    pub value: u32,
    pub applied_fps: u16,
}

pub fn clamp_fps(fps: u16) -> u16 {
    if fps == 0 { 0 } else { fps.clamp(20, 1000) }
}

fn driver_error(code: i32) -> String {
    if code == -137 {
        crate::locale::tr(
            "NVIDIA driver rejected FPS limit without administrator access",
            "Драйвер NVIDIA отклонил лимит FPS без прав администратора",
        )
        .to_owned()
    } else {
        crate::local_format!(
            "NVIDIA driver refused (code {code})",
            "Драйвер NVIDIA ответил отказом (код {code})"
        )
    }
}

struct Nvapi {
    _module: HMODULE,
    query: QueryFn,
}

impl Nvapi {
    fn open() -> Result<Self, String> {
        unsafe {
            let module = LoadLibraryExW(
                wide("nvapi64.dll").as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if module.is_null() {
                return Err(crate::locale::tr(
                    "FPS limit requires an NVIDIA driver",
                    "Лимит FPS требует установленный драйвер NVIDIA",
                )
                .to_owned());
            }
            let Some(raw) = GetProcAddress(module, c"nvapi_QueryInterface".as_ptr().cast()) else {
                return Err(crate::locale::tr(
                    "NVIDIA driver entry point missing",
                    "Не найдена точка входа драйвера NVIDIA",
                )
                .to_owned());
            };
            let query: QueryFn =
                std::mem::transmute::<unsafe extern "system" fn() -> isize, QueryFn>(raw);
            let init_ptr = query(NVAPI_INIT);
            if init_ptr.is_null() {
                return Err(crate::locale::tr(
                    "NVAPI initialization entry missing",
                    "NVAPI не предоставил инициализацию",
                )
                .to_owned());
            }
            let init: InitFn = std::mem::transmute::<*const c_void, InitFn>(init_ptr);
            let rc = init();
            if rc != 0 {
                return Err(driver_error(rc));
            }
            Ok(Self {
                _module: module,
                query,
            })
        }
    }

    unsafe fn sym<T: Copy>(&self, id: u32) -> Result<T, String> {
        let ptr = unsafe { (self.query)(id) };
        if ptr.is_null() {
            return Err(format!("NVAPI 0x{id:08X} unavailable"));
        }
        Ok(unsafe { std::mem::transmute_copy::<*const c_void, T>(&ptr) })
    }

    fn session(&self) -> Result<DrsSession<'_>, String> {
        unsafe {
            let create: CreateSessionFn = self.sym(DRS_CREATE_SESSION)?;
            let destroy: HandleFn = self.sym(DRS_DESTROY_SESSION)?;
            let load: HandleFn = self.sym(DRS_LOAD_SETTINGS)?;
            let save: HandleFn = self.sym(DRS_SAVE_SETTINGS)?;
            let base: BaseProfileFn = self.sym(DRS_GET_BASE_PROFILE)?;
            let mut handle = null_mut();
            let rc = create(&mut handle);
            if rc != 0 {
                return Err(driver_error(rc));
            }
            let sess = DrsSession {
                api: self,
                handle,
                destroy,
                save,
                profile: null_mut(),
            };
            let rc = load(handle);
            if rc != 0 {
                return Err(driver_error(rc));
            }
            let mut profile = null_mut();
            let rc = base(handle, &mut profile);
            if rc != 0 {
                return Err(driver_error(rc));
            }
            Ok(DrsSession { profile, ..sess })
        }
    }
}

struct DrsSession<'a> {
    api: &'a Nvapi,
    handle: Handle,
    profile: Handle,
    destroy: HandleFn,
    save: HandleFn,
}

impl Drop for DrsSession<'_> {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                let _ = (self.destroy)(self.handle);
            }
        }
    }
}

impl DrsSession<'_> {
    fn capture(&self) -> Result<RestorePoint, String> {
        unsafe {
            let get: ProfileSettingFn = self.api.sym(DRS_GET_SETTING)?;
            let mut buf = DrsSetting::new();
            let rc = get(self.handle, self.profile, FRL_FPS_ID, &mut buf);
            if rc != 0 {
                return Ok(RestorePoint {
                    had_value: false,
                    was_predefined: false,
                    value: 0,
                    applied_fps: 0,
                });
            }
            let (value, was_predefined) = buf.dword_state();
            Ok(RestorePoint {
                had_value: true,
                was_predefined,
                value,
                applied_fps: 0,
            })
        }
    }

    fn set_fps(&self, fps: u32) -> Result<(), String> {
        unsafe {
            let set: SetSettingFn = self.api.sym(DRS_SET_SETTING)?;
            let mut buf = DrsSetting::new();
            buf.set_dword(FRL_FPS_ID, fps);
            let rc = set(self.handle, self.profile, &mut buf);
            if rc != 0 {
                return Err(driver_error(rc));
            }
            let rc = (self.save)(self.handle);
            if rc != 0 {
                return Err(driver_error(rc));
            }
            Ok(())
        }
    }

    fn restore(&self, pt: &RestorePoint) -> Result<(), String> {
        if pt.had_value && !pt.was_predefined {
            return self.set_fps(pt.value);
        }
        unsafe {
            let id = if pt.had_value {
                DRS_RESTORE_PROFILE_DEFAULT
            } else {
                DRS_DELETE_PROFILE_SETTING
            };
            let func: ProfileKeyFn = self.api.sym(id)?;
            let rc = func(self.handle, self.profile, FRL_FPS_ID);
            if rc != 0 {
                return Err(driver_error(rc));
            }
            let rc = (self.save)(self.handle);
            if rc != 0 {
                return Err(driver_error(rc));
            }
            Ok(())
        }
    }
}

pub struct Limiter {
    journal: PathBuf,
    active: Option<RestorePoint>,
    api: Option<Result<Nvapi, String>>,
}

impl Limiter {
    pub fn new(folder: &Path) -> Self {
        Self {
            journal: folder.join("frame-limit.json"),
            active: None,
            api: None,
        }
    }

    fn api(&mut self) -> Result<&Nvapi, String> {
        self.api
            .get_or_insert_with(Nvapi::open)
            .as_ref()
            .map_err(Clone::clone)
    }

    fn restore_saved(&mut self, pt: &RestorePoint) -> Result<(), String> {
        self.api()?.session()?.restore(pt)?;
        let _ = fs::remove_file(&self.journal);
        self.active = None;
        Ok(())
    }

    pub fn restore_leftover(&mut self) {
        if self.active.is_some() || !self.journal.is_file() {
            return;
        }
        if let Ok(bytes) = fs::read(&self.journal)
            && let Ok(pt) = serde_json::from_slice::<RestorePoint>(&bytes)
        {
            let _ = self.restore_saved(&pt);
        }
    }

    pub fn apply(&mut self, fps: u16) -> Result<(), String> {
        let fps = clamp_fps(fps);
        if fps == 0 {
            if let Some(pt) = self.active.clone() {
                return self.restore_saved(&pt);
            }
            if self.journal.is_file()
                && let Ok(bytes) = fs::read(&self.journal)
                && let Ok(pt) = serde_json::from_slice::<RestorePoint>(&bytes)
            {
                return self.restore_saved(&pt);
            }
            return Ok(());
        }

        let mut base = if let Some(pt) = self.active.clone() {
            pt
        } else if self.journal.is_file()
            && let Ok(bytes) = fs::read(&self.journal)
            && let Ok(pt) = serde_json::from_slice::<RestorePoint>(&bytes)
        {
            pt
        } else {
            self.api()?.session()?.capture()?
        };
        base.applied_fps = fps;
        crate::config::write_atomic_json(&self.journal, &base).map_err(|e| e.to_string())?;
        self.active = Some(base.clone());

        let res = self.api()?.session()?.set_fps(u32::from(fps));
        if let Err(err) = res {
            let _ = self.restore_saved(&base);
            return Err(err);
        }
        Ok(())
    }
}

impl Drop for Limiter {
    fn drop(&mut self) {
        if let Some(pt) = self.active.clone() {
            let _ = self.restore_saved(&pt);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drs_setting_offsets_and_clamp_match_abi() {
        assert_eq!(size_of::<DrsSetting>(), DRS_SETTING_LEN);
        assert_eq!(DRS_SETTING_VER, 77856);
        let mut s = DrsSetting::new();
        s.set_dword(FRL_FPS_ID, 144);
        assert_eq!(s.0[0], 77856);
        assert_eq!(s.0[ID_WORD], 277_041_154);
        assert_eq!(s.0[TYPE_WORD], 0);
        assert_eq!(s.0[VALUE_WORD], 144);
        s.0[PREDEF_WORD] = 1;
        assert_eq!(s.dword_state(), (144, true));

        assert_eq!(clamp_fps(0), 0);
        assert_eq!(clamp_fps(5), 20);
        assert_eq!(clamp_fps(144), 144);
        assert_eq!(clamp_fps(2000), 1000);
    }

    #[test]
    fn restore_point_roundtrips_and_zero_limit_is_noop() {
        let dir = std::env::temp_dir().join(format!("FastestMon-limiter-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let pt = RestorePoint {
            had_value: true,
            was_predefined: false,
            value: 120,
            applied_fps: 60,
        };
        let path = dir.join("frame-limit.json");
        crate::config::write_atomic_json(&path, &pt).unwrap();
        let got: RestorePoint = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(got, pt);

        fs::remove_file(&path).unwrap();
        let mut lim = Limiter::new(&dir);
        assert!(lim.apply(0).is_ok());
        fs::remove_dir_all(&dir).unwrap();
    }
}
