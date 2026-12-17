//! Driver-level FPS limiter with a crash-safe restore journal and zero DLL injection:
//! - NVIDIA via NVAPI DRS (`nvapi64.dll` from System32)
//! - Intel Arc via IGCL (`ControlLib.dll` from System32)
//! - AMD Radeon via ADLX FRTC (`amdadlx64.dll` from System32)
use crate::metrics::wide;
use serde::{Deserialize, Serialize};
use std::{
    ffi::{c_char, c_void},
    fs,
    mem::offset_of,
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE},
    System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
};

struct Library(HMODULE);

impl Library {
    unsafe fn load(dll: &str) -> Option<Self> {
        let module =
            unsafe { LoadLibraryExW(wide(dll).as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        (!module.is_null()).then_some(Self(module))
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                FreeLibrary(self.0);
            }
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Vendor {
    #[default]
    Nvidia,
    Intel,
    Amd,
}

enum Probe<T> {
    Ready(T),
    Missing,
    Error(String),
}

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
    #[serde(default)]
    pub vendor: Vendor,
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
    query: QueryFn,
    _module: Library,
}

impl Nvapi {
    fn probe() -> Probe<Self> {
        unsafe {
            let Some(module) = Library::load("nvapi64.dll") else {
                return Probe::Missing;
            };
            let Some(raw) = GetProcAddress(module.0, c"nvapi_QueryInterface".as_ptr().cast())
            else {
                return Probe::Error(
                    crate::locale::tr(
                        "NVIDIA driver entry point missing",
                        "Не найдена точка входа драйвера NVIDIA",
                    )
                    .to_owned(),
                );
            };
            let query: QueryFn =
                std::mem::transmute::<unsafe extern "system" fn() -> isize, QueryFn>(raw);
            let init_ptr = query(NVAPI_INIT);
            if init_ptr.is_null() {
                return Probe::Error(
                    crate::locale::tr(
                        "NVAPI initialization entry missing",
                        "NVAPI не предоставил инициализацию",
                    )
                    .to_owned(),
                );
            }
            let init: InitFn = std::mem::transmute::<*const c_void, InitFn>(init_ptr);
            let rc = init();
            if rc != 0 {
                return Probe::Error(driver_error(rc));
            }
            Probe::Ready(Self {
                query,
                _module: module,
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
                    vendor: Vendor::Nvidia,
                    had_value: false,
                    was_predefined: false,
                    value: 0,
                    applied_fps: 0,
                });
            }
            let (value, was_predefined) = buf.dword_state();
            Ok(RestorePoint {
                vendor: Vendor::Nvidia,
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

const CTL_3D_FEATURE_FRAME_LIMIT: u32 = 2;
const CTL_PROP_INT32: u32 = 2;
const CTL_PROP_UINT32: u32 = 3;
const CTL_RESULT_SUCCESS: u32 = 0;

type CtlInitFn = unsafe extern "system" fn(*mut CtlInitArgs, *mut Handle) -> u32;
type CtlCloseFn = unsafe extern "system" fn(Handle) -> u32;
type CtlEnumFn = unsafe extern "system" fn(Handle, *mut u32, *mut Handle) -> u32;
type CtlGetSet3dFn = unsafe extern "system" fn(Handle, *mut Ctl3dFeatureGetSet) -> u32;

#[repr(C)]
#[derive(Clone, Copy)]
struct CtlInitArgs {
    size: u32,
    version: u8,
    app_version: u32,
    flags: u32,
    supported: u32,
    uid: [u8; 16],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CtlPropertyInt {
    enable: u8,
    value: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Ctl3dFeatureGetSet {
    size: u32,
    version: u8,
    feature_type: u32,
    app_name: *const c_char,
    app_name_len: i8,
    b_set: u8,
    value_type: u32,
    value: CtlPropertyInt,
    custom_value_size: i32,
    custom_value: *mut c_void,
}

const _: () = {
    assert!(size_of::<CtlInitArgs>() == 36);
    assert!(size_of::<CtlPropertyInt>() == 8);
    assert!(offset_of!(CtlPropertyInt, value) == 4);
    assert!(size_of::<Ctl3dFeatureGetSet>() == 56);
    assert!(offset_of!(Ctl3dFeatureGetSet, feature_type) == 8);
    assert!(offset_of!(Ctl3dFeatureGetSet, app_name) == 16);
    assert!(offset_of!(Ctl3dFeatureGetSet, b_set) == 25);
    assert!(offset_of!(Ctl3dFeatureGetSet, value_type) == 28);
    assert!(offset_of!(Ctl3dFeatureGetSet, value) == 32);
    assert!(offset_of!(Ctl3dFeatureGetSet, custom_value) == 48);
};

fn intel_error(code: u32) -> String {
    crate::local_format!(
        "Intel Arc driver refused FPS limit (0x{code:08X})",
        "Драйвер Intel Arc отклонил лимит FPS (0x{code:08X})"
    )
}

struct IntelSession {
    api: Handle,
    close: CtlCloseFn,
}

impl Drop for IntelSession {
    fn drop(&mut self) {
        if !self.api.is_null() {
            unsafe {
                let _ = (self.close)(self.api);
            }
        }
    }
}

struct IntelIgcl {
    adapter: Handle,
    value_type: u32,
    get_set: CtlGetSet3dFn,
    _session: IntelSession,
    _module: Library,
}

impl IntelIgcl {
    fn feature(&self, b_set: bool, enable: bool, value: i32) -> Ctl3dFeatureGetSet {
        Ctl3dFeatureGetSet {
            size: size_of::<Ctl3dFeatureGetSet>() as u32,
            version: 0,
            feature_type: CTL_3D_FEATURE_FRAME_LIMIT,
            app_name: c"".as_ptr(),
            app_name_len: 0,
            b_set: u8::from(b_set),
            value_type: self.value_type,
            value: CtlPropertyInt {
                enable: u8::from(enable),
                value,
            },
            custom_value_size: 0,
            custom_value: null_mut(),
        }
    }

    fn probe() -> Probe<Self> {
        unsafe {
            let Some(module) = Library::load("ControlLib.dll") else {
                return Probe::Missing;
            };
            macro_rules! sym {
                ($name:expr, $ty:ty) => {{
                    let Some(raw) = GetProcAddress(module.0, $name.as_ptr().cast()) else {
                        return Probe::Error(
                            crate::locale::tr(
                                "Intel IGCL entry point missing",
                                "Не найдена точка входа Intel IGCL",
                            )
                            .to_owned(),
                        );
                    };
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(raw)
                }};
            }
            let init = sym!(c"ctlInit", CtlInitFn);
            let close = sym!(c"ctlClose", CtlCloseFn);
            let enumerate = sym!(c"ctlEnumerateDevices", CtlEnumFn);
            let get_set = sym!(c"ctlGetSet3DFeature", CtlGetSet3dFn);

            let mut args = CtlInitArgs {
                size: size_of::<CtlInitArgs>() as u32,
                version: 0,
                app_version: 0x10001,
                flags: 0,
                supported: 0,
                uid: [0; 16],
            };
            let mut api = null_mut();
            let rc = init(&mut args, &mut api);
            if rc != CTL_RESULT_SUCCESS || api.is_null() {
                return Probe::Error(intel_error(rc));
            }
            let session = IntelSession { api, close };
            let mut count = 0u32;
            let rc = enumerate(api, &mut count, null_mut());
            if rc != CTL_RESULT_SUCCESS || !(1..=64).contains(&count) {
                return Probe::Error(intel_error(rc));
            }
            let mut adapters = vec![null_mut(); count as usize];
            let rc = enumerate(api, &mut count, adapters.as_mut_ptr());
            if rc != CTL_RESULT_SUCCESS {
                return Probe::Error(intel_error(rc));
            }

            let mut last_rc = None;
            for adapter in adapters
                .into_iter()
                .take(count as usize)
                .filter(|p| !p.is_null())
            {
                for value_type in [CTL_PROP_INT32, CTL_PROP_UINT32] {
                    let mut req = Ctl3dFeatureGetSet {
                        size: size_of::<Ctl3dFeatureGetSet>() as u32,
                        version: 0,
                        feature_type: CTL_3D_FEATURE_FRAME_LIMIT,
                        app_name: c"".as_ptr(),
                        app_name_len: 0,
                        b_set: 0,
                        value_type,
                        value: CtlPropertyInt::default(),
                        custom_value_size: 0,
                        custom_value: null_mut(),
                    };
                    let rc = get_set(adapter, &mut req);
                    if rc == CTL_RESULT_SUCCESS {
                        return Probe::Ready(Self {
                            adapter,
                            value_type,
                            get_set,
                            _session: session,
                            _module: module,
                        });
                    }
                    last_rc = Some(rc);
                }
            }

            match last_rc {
                Some(rc) => Probe::Error(intel_error(rc)),
                None => Probe::Missing,
            }
        }
    }

    fn capture(&self) -> Result<RestorePoint, String> {
        let mut req = self.feature(false, false, 0);
        let rc = unsafe { (self.get_set)(self.adapter, &mut req) };
        if rc != CTL_RESULT_SUCCESS {
            return Err(intel_error(rc));
        }
        Ok(RestorePoint {
            vendor: Vendor::Intel,
            had_value: req.value.enable != 0,
            was_predefined: false,
            value: req.value.value.max(0) as u32,
            applied_fps: 0,
        })
    }

    fn set_fps(&self, fps: u32) -> Result<(), String> {
        let mut req = self.feature(true, true, fps as i32);
        let rc = unsafe { (self.get_set)(self.adapter, &mut req) };
        (rc == CTL_RESULT_SUCCESS)
            .then_some(())
            .ok_or_else(|| intel_error(rc))
    }

    fn restore(&self, pt: &RestorePoint) -> Result<(), String> {
        let mut req = self.feature(true, pt.had_value, pt.value as i32);
        let rc = unsafe { (self.get_set)(self.adapter, &mut req) };
        (rc == CTL_RESULT_SUCCESS)
            .then_some(())
            .ok_or_else(|| intel_error(rc))
    }
}

fn adlx_ok(rc: i32) -> bool {
    matches!(rc, 0..=2)
}

fn amd_error(code: i32) -> String {
    crate::local_format!(
        "AMD driver refused FPS limit (code {code})",
        "Драйвер AMD отклонил лимит FPS (код {code})"
    )
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AdlxIntRange {
    min_value: i32,
    max_value: i32,
    step: i32,
}

const _: () = {
    assert!(size_of::<AdlxIntRange>() == 12);
};

type AdlxQueryVersionFn = unsafe extern "C" fn(*mut u64) -> i32;
type AdlxInitFn = unsafe extern "C" fn(u64, *mut *mut IAdlxSystem) -> i32;
type AdlxTerminateFn = unsafe extern "C" fn() -> i32;

#[repr(C)]
struct IAdlxInterfaceVtbl {
    _acquire: unsafe extern "system" fn(*mut c_void) -> i32,
    release: unsafe extern "system" fn(*mut c_void) -> i32,
    _query_interface: *const c_void,
}

#[repr(C)]
struct IAdlxInterface {
    vtbl: *const IAdlxInterfaceVtbl,
}

struct AdlxGuard(*mut c_void);

impl Drop for AdlxGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let iface = self.0.cast::<IAdlxInterface>();
                ((*(*iface).vtbl).release)(self.0);
            }
        }
    }
}

struct AdlxRuntime(AdlxTerminateFn);

impl Drop for AdlxRuntime {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.0)();
        }
    }
}

#[repr(C)]
struct IAdlxSystemVtbl {
    _get_hybrid_graphics_type: *const c_void,
    get_gpus: unsafe extern "system" fn(*mut IAdlxSystem, *mut *mut IAdlxGpuList) -> i32,
    _reserved: [*const c_void; 5],
    get_3d_settings_services:
        unsafe extern "system" fn(*mut IAdlxSystem, *mut *mut IAdlx3dSettingsServices) -> i32,
}

#[repr(C)]
struct IAdlxSystem {
    vtbl: *const IAdlxSystemVtbl,
}

#[repr(C)]
struct IAdlxGpuListVtbl {
    _acquire: unsafe extern "system" fn(*mut IAdlxGpuList) -> i32,
    _release: unsafe extern "system" fn(*mut IAdlxGpuList) -> i32,
    _query_interface: *const c_void,
    size: unsafe extern "system" fn(*mut IAdlxGpuList) -> u32,
    _empty: unsafe extern "system" fn(*mut IAdlxGpuList) -> u8,
    _begin: *const c_void,
    _end: *const c_void,
    at: unsafe extern "system" fn(*mut IAdlxGpuList, u32, *mut *mut IAdlxGpu) -> i32,
}

#[repr(C)]
struct IAdlxGpuList {
    vtbl: *const IAdlxGpuListVtbl,
}

#[repr(C)]
struct IAdlxGpu {
    _vtbl: *const IAdlxInterfaceVtbl,
}

#[repr(C)]
struct IAdlx3dSettingsServicesVtbl {
    _acquire: unsafe extern "system" fn(*mut IAdlx3dSettingsServices) -> i32,
    _release: unsafe extern "system" fn(*mut IAdlx3dSettingsServices) -> i32,
    _query_interface: *const c_void,
    _reserved: [*const c_void; 6],
    get_frame_rate_target_control: unsafe extern "system" fn(
        *mut IAdlx3dSettingsServices,
        *mut IAdlxGpu,
        *mut *mut IAdlxFrtc,
    ) -> i32,
}

#[repr(C)]
struct IAdlx3dSettingsServices {
    vtbl: *const IAdlx3dSettingsServicesVtbl,
}

#[repr(C)]
struct IAdlxFrtcVtbl {
    _acquire: unsafe extern "system" fn(*mut IAdlxFrtc) -> i32,
    release: unsafe extern "system" fn(*mut IAdlxFrtc) -> i32,
    _query_interface: *const c_void,
    is_supported: unsafe extern "system" fn(*mut IAdlxFrtc, *mut u8) -> i32,
    is_enabled: unsafe extern "system" fn(*mut IAdlxFrtc, *mut u8) -> i32,
    get_fps_range: unsafe extern "system" fn(*mut IAdlxFrtc, *mut AdlxIntRange) -> i32,
    get_fps: unsafe extern "system" fn(*mut IAdlxFrtc, *mut i32) -> i32,
    set_enabled: unsafe extern "system" fn(*mut IAdlxFrtc, u8) -> i32,
    set_fps: unsafe extern "system" fn(*mut IAdlxFrtc, i32) -> i32,
}

#[repr(C)]
struct IAdlxFrtc {
    vtbl: *const IAdlxFrtcVtbl,
}

struct AmdAdlx {
    frtc: *mut IAdlxFrtc,
    _runtime: AdlxRuntime,
    _module: Library,
}

impl Drop for AmdAdlx {
    fn drop(&mut self) {
        if !self.frtc.is_null() {
            unsafe {
                let _ = ((*(*self.frtc).vtbl).release)(self.frtc);
            }
        }
    }
}

impl AmdAdlx {
    fn probe() -> Probe<Self> {
        unsafe {
            let Some(module) = Library::load("amdadlx64.dll") else {
                return Probe::Missing;
            };
            macro_rules! sym {
                ($name:expr, $ty:ty) => {{
                    let Some(raw) = GetProcAddress(module.0, $name.as_ptr().cast()) else {
                        return Probe::Error(
                            crate::locale::tr(
                                "AMD ADLX entry point missing",
                                "Не найдена точка входа AMD ADLX",
                            )
                            .to_owned(),
                        );
                    };
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(raw)
                }};
            }
            let query_ver = sym!(c"ADLXQueryFullVersion", AdlxQueryVersionFn);
            let init = sym!(c"ADLXInitialize", AdlxInitFn);
            let terminate = sym!(c"ADLXTerminate", AdlxTerminateFn);

            let mut ver = 0u64;
            let rc = query_ver(&mut ver);
            if !adlx_ok(rc) {
                return Probe::Error(amd_error(rc));
            }
            let mut sys: *mut IAdlxSystem = null_mut();
            let rc = init(ver, &mut sys);
            if !adlx_ok(rc) || sys.is_null() {
                return Probe::Error(amd_error(rc));
            }
            let runtime = AdlxRuntime(terminate);

            let mut settings: *mut IAdlx3dSettingsServices = null_mut();
            let rc = ((*(*sys).vtbl).get_3d_settings_services)(sys, &mut settings);
            if !adlx_ok(rc) || settings.is_null() {
                return Probe::Error(amd_error(rc));
            }
            let _settings_guard = AdlxGuard(settings.cast());

            let mut gpus: *mut IAdlxGpuList = null_mut();
            let rc = ((*(*sys).vtbl).get_gpus)(sys, &mut gpus);
            if !adlx_ok(rc) || gpus.is_null() {
                return Probe::Error(amd_error(rc));
            }
            let _gpus_guard = AdlxGuard(gpus.cast());

            let count = ((*(*gpus).vtbl).size)(gpus);
            let mut last_rc = None;
            for i in 0..count {
                let mut gpu: *mut IAdlxGpu = null_mut();
                let rc = ((*(*gpus).vtbl).at)(gpus, i, &mut gpu);
                if !adlx_ok(rc) || gpu.is_null() {
                    last_rc = Some(rc);
                    continue;
                }
                let _gpu_guard = AdlxGuard(gpu.cast());
                let mut frtc: *mut IAdlxFrtc = null_mut();
                let rc =
                    ((*(*settings).vtbl).get_frame_rate_target_control)(settings, gpu, &mut frtc);
                if !adlx_ok(rc) || frtc.is_null() {
                    last_rc = Some(rc);
                    continue;
                }
                let mut supported = 0u8;
                let rc = ((*(*frtc).vtbl).is_supported)(frtc, &mut supported);
                if adlx_ok(rc) && supported != 0 {
                    drop(_gpu_guard);
                    drop(_gpus_guard);
                    drop(_settings_guard);
                    return Probe::Ready(Self {
                        frtc,
                        _runtime: runtime,
                        _module: module,
                    });
                }
                let _ = ((*(*frtc).vtbl).release)(frtc);
                last_rc = Some(rc);
            }

            match last_rc {
                Some(rc) if !adlx_ok(rc) => Probe::Error(amd_error(rc)),
                _ => Probe::Error(
                    crate::locale::tr(
                        "AMD FRTC is not supported on this GPU",
                        "AMD FRTC не поддерживается на этом GPU",
                    )
                    .to_owned(),
                ),
            }
        }
    }

    fn capture(&self) -> Result<RestorePoint, String> {
        unsafe {
            let mut enabled = 0u8;
            let rc = ((*(*self.frtc).vtbl).is_enabled)(self.frtc, &mut enabled);
            if !adlx_ok(rc) {
                return Err(amd_error(rc));
            }
            let mut fps = 0i32;
            let rc = ((*(*self.frtc).vtbl).get_fps)(self.frtc, &mut fps);
            if !adlx_ok(rc) {
                return Err(amd_error(rc));
            }
            Ok(RestorePoint {
                vendor: Vendor::Amd,
                had_value: enabled != 0,
                was_predefined: false,
                value: fps.max(0) as u32,
                applied_fps: 0,
            })
        }
    }

    fn set_fps(&self, fps: u32) -> Result<(), String> {
        unsafe {
            let target = fps as i32;
            let mut range = AdlxIntRange::default();
            let rc = ((*(*self.frtc).vtbl).get_fps_range)(self.frtc, &mut range);
            if !adlx_ok(rc) {
                return Err(amd_error(rc));
            }
            if !(range.min_value..=range.max_value).contains(&target)
                || (range.step > 1 && (target - range.min_value) % range.step != 0)
            {
                return Err(crate::locale::tr(
                    "Unsupported FPS limit",
                    "Драйвер не поддерживает этот лимит FPS",
                )
                .into());
            }
            let rc = ((*(*self.frtc).vtbl).set_fps)(self.frtc, target);
            if !adlx_ok(rc) {
                return Err(amd_error(rc));
            }
            let rc = ((*(*self.frtc).vtbl).set_enabled)(self.frtc, 1);
            adlx_ok(rc).then_some(()).ok_or_else(|| amd_error(rc))
        }
    }

    fn restore(&self, pt: &RestorePoint) -> Result<(), String> {
        unsafe {
            if pt.had_value {
                self.set_fps(pt.value)
            } else {
                if pt.value > 0 {
                    let rc = ((*(*self.frtc).vtbl).set_fps)(self.frtc, pt.value as i32);
                    if !adlx_ok(rc) {
                        return Err(amd_error(rc));
                    }
                }
                let rc = ((*(*self.frtc).vtbl).set_enabled)(self.frtc, 0);
                adlx_ok(rc).then_some(()).ok_or_else(|| amd_error(rc))
            }
        }
    }
}

enum Backend {
    Nvidia(Nvapi),
    Intel(IntelIgcl),
    Amd(AmdAdlx),
}

impl Backend {
    fn vendor(&self) -> Vendor {
        match self {
            Self::Nvidia(_) => Vendor::Nvidia,
            Self::Intel(_) => Vendor::Intel,
            Self::Amd(_) => Vendor::Amd,
        }
    }

    fn open() -> Result<Self, String> {
        let mut first_error = None;
        match Nvapi::probe() {
            Probe::Ready(api) => return Ok(Self::Nvidia(api)),
            Probe::Error(err) => first_error = first_error.or(Some(err)),
            Probe::Missing => {}
        }
        match IntelIgcl::probe() {
            Probe::Ready(api) => return Ok(Self::Intel(api)),
            Probe::Error(err) => first_error = first_error.or(Some(err)),
            Probe::Missing => {}
        }
        match AmdAdlx::probe() {
            Probe::Ready(api) => return Ok(Self::Amd(api)),
            Probe::Error(err) => first_error = first_error.or(Some(err)),
            Probe::Missing => {}
        }
        Err(first_error.unwrap_or_else(|| {
            crate::locale::tr(
                "FPS limit requires an NVIDIA, Intel Arc, or AMD Radeon driver",
                "Лимит FPS требует драйвер NVIDIA, Intel Arc или AMD Radeon",
            )
            .to_owned()
        }))
    }

    fn open_vendor(vendor: Vendor) -> Result<Self, String> {
        match vendor {
            Vendor::Nvidia => match Nvapi::probe() {
                Probe::Ready(api) => Ok(Self::Nvidia(api)),
                Probe::Error(err) => Err(err),
                Probe::Missing => Err(crate::locale::tr(
                    "FPS limit requires an NVIDIA driver",
                    "Лимит FPS требует установленный драйвер NVIDIA",
                )
                .to_owned()),
            },
            Vendor::Intel => match IntelIgcl::probe() {
                Probe::Ready(api) => Ok(Self::Intel(api)),
                Probe::Error(err) => Err(err),
                Probe::Missing => Err(crate::locale::tr(
                    "FPS limit requires an Intel Arc driver",
                    "Лимит FPS требует установленный драйвер Intel Arc",
                )
                .to_owned()),
            },
            Vendor::Amd => match AmdAdlx::probe() {
                Probe::Ready(api) => Ok(Self::Amd(api)),
                Probe::Error(err) => Err(err),
                Probe::Missing => Err(crate::locale::tr(
                    "FPS limit requires an AMD Radeon driver",
                    "Лимит FPS требует установленный драйвер AMD Radeon",
                )
                .to_owned()),
            },
        }
    }

    fn capture(&self) -> Result<RestorePoint, String> {
        match self {
            Self::Nvidia(api) => api.session()?.capture(),
            Self::Intel(api) => api.capture(),
            Self::Amd(api) => api.capture(),
        }
    }

    fn set_fps(&self, fps: u32) -> Result<(), String> {
        match self {
            Self::Nvidia(api) => api.session()?.set_fps(fps),
            Self::Intel(api) => api.set_fps(fps),
            Self::Amd(api) => api.set_fps(fps),
        }
    }

    fn restore(&self, pt: &RestorePoint) -> Result<(), String> {
        match self {
            Self::Nvidia(api) => api.session()?.restore(pt),
            Self::Intel(api) => api.restore(pt),
            Self::Amd(api) => api.restore(pt),
        }
    }
}

pub struct Limiter {
    journal: PathBuf,
    active: Option<RestorePoint>,
    api: Option<Result<Backend, String>>,
}

impl Limiter {
    pub fn new(folder: &Path) -> Self {
        Self {
            journal: folder.join("frame-limit.json"),
            active: None,
            api: None,
        }
    }

    fn api(&mut self) -> Result<&Backend, String> {
        self.api
            .get_or_insert_with(Backend::open)
            .as_ref()
            .map_err(Clone::clone)
    }

    fn restore_saved(&mut self, pt: &RestorePoint) -> Result<(), String> {
        let reuse = matches!(&self.api, Some(Ok(b)) if b.vendor() == pt.vendor);
        if reuse {
            if let Some(Ok(b)) = &self.api {
                b.restore(pt)?;
            }
        } else {
            Backend::open_vendor(pt.vendor)?.restore(pt)?;
        }
        if let Err(e) = fs::remove_file(&self.journal)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(e.to_string());
        }
        self.active = None;
        Ok(())
    }

    fn saved(&self) -> Result<Option<RestorePoint>, String> {
        if let Some(pt) = &self.active {
            return Ok(Some(pt.clone()));
        }
        match fs::read(&self.journal) {
            Ok(bytes) => serde_json::from_slice::<RestorePoint>(&bytes)
                .map(Some)
                .map_err(|e| format!("frame-limit.json • {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn apply(&mut self, fps: u16) -> Result<(), String> {
        let fps = clamp_fps(fps);
        let saved = self.saved()?;
        if fps == 0 {
            return saved.map_or(Ok(()), |pt| self.restore_saved(&pt));
        }
        let vendor = self.api()?.vendor();
        let mut base = match saved {
            Some(pt) if pt.vendor == vendor => pt,
            other => {
                if let Some(pt) = other {
                    self.restore_saved(&pt)?;
                }
                self.api()?.capture()?
            }
        };
        base.applied_fps = fps;
        crate::config::write_atomic_json(&self.journal, &base).map_err(|e| e.to_string())?;
        self.active = Some(base.clone());

        let res = self.api()?.set_fps(u32::from(fps));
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
    fn igcl_and_adlx_abi_and_legacy_restore_point_deserialize() {
        assert_eq!(size_of::<CtlInitArgs>(), 36);
        assert_eq!(size_of::<CtlPropertyInt>(), 8);
        assert_eq!(size_of::<Ctl3dFeatureGetSet>(), 56);
        assert_eq!(size_of::<AdlxIntRange>(), 12);

        let legacy = r#"{"had_value":true,"was_predefined":false,"value":120,"applied_fps":60}"#;
        let got: RestorePoint = serde_json::from_str(legacy).unwrap();
        assert_eq!(got.vendor, Vendor::Nvidia);
        assert_eq!(got.value, 120);
    }

    #[test]
    #[ignore = "requires a compatible Intel driver"]
    fn intel_igcl_capture_works_when_driver_is_present() {
        if !Path::new(r"C:\Windows\System32\ControlLib.dll").is_file() {
            return;
        }
        match IntelIgcl::probe() {
            Probe::Ready(igcl) => {
                let pt = igcl.capture().unwrap();
                assert_eq!(pt.vendor, Vendor::Intel);
                println!("IGCL capture ok: value_type={} {:?}", igcl.value_type, pt);
            }
            Probe::Missing => panic!("ControlLib.dll exists but probe returned Missing"),
            Probe::Error(err) => panic!("IGCL probe failed on live ControlLib.dll: {err}"),
        }
    }

    #[test]
    fn restore_point_roundtrips_and_zero_limit_is_noop() {
        let dir = std::env::temp_dir().join(format!("FastestMon-limiter-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let pt = RestorePoint {
            vendor: Vendor::Intel,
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
        fs::write(&path, b"{").unwrap();
        assert!(lim.apply(0).is_err());
        assert!(lim.apply(144).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{");
        fs::remove_dir_all(&dir).unwrap();
    }
}
