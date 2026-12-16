//! The installed app and each portable configuration have one owner per Windows session.
use crate::metrics::wide;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::Path,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    System::Threading::*,
    UI::{Shell::*, WindowsAndMessaging::*},
};

// One overlay window per process. A dimmed or unknown display is usable.
// Only a confirmed off notification suspends background sampling.
use std::sync::atomic::{AtomicU32, Ordering};
use windows_sys::Win32::System::{
    Power::{
        HPOWERNOTIFY, POWERBROADCAST_SETTING, RegisterPowerSettingNotification,
        UnregisterPowerSettingNotification,
    },
    SystemServices::GUID_SESSION_DISPLAY_STATUS,
};
static DISPLAY: AtomicU32 = AtomicU32::new(u32::MAX);

pub struct DisplayWatch(HPOWERNOTIFY);
impl DisplayWatch {
    pub fn new(hwnd: HWND) -> Self {
        Self(unsafe {
            RegisterPowerSettingNotification(
                hwnd,
                &GUID_SESSION_DISPLAY_STATUS,
                DEVICE_NOTIFY_WINDOW_HANDLE,
            )
        })
    }
    pub fn off(&self) -> bool {
        self.0 != 0 && DISPLAY.load(Ordering::Relaxed) == 0
    }
    pub fn status(&self) -> &'static str {
        match DISPLAY.load(Ordering::Relaxed) {
            0 => "off",
            1 => "on",
            2 => "dimmed",
            _ => "unknown",
        }
    }
}
impl Drop for DisplayWatch {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe {
                UnregisterPowerSettingNotification(self.0);
            }
        }
    }
}

pub struct Instance(HANDLE);
impl Instance {
    pub fn claim(path: &Path) -> io::Result<Option<Self>> {
        let mut key = DefaultHasher::new();
        path.to_string_lossy().to_lowercase().hash(&mut key);
        let name = wide(&format!("Local\\FastestMon.settings.{:016x}", key.finish()));
        unsafe {
            let event = CreateEventW(null(), 0, 0, name.as_ptr());
            let status = GetLastError();
            if event.is_null() {
                return Err(io::Error::from_raw_os_error(status as i32));
            }
            let owner = Self(event);
            if status == ERROR_ALREADY_EXISTS {
                if SetEvent(event) == 0 {
                    return Err(io::Error::last_os_error());
                }
                return Ok(None);
            }
            Ok(Some(owner))
        }
    }
    pub fn requested(&self) -> bool {
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
    }
}
impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

pub const CALLBACK: u32 = WM_APP + 51;
pub const COMMAND: u32 = WM_APP + 52;
pub const SETTINGS: usize = 101;
pub const TOGGLE: usize = 102;
pub const EXIT: usize = 103;
pub const PROFILE: usize = 104;
pub const RESET: usize = 105;
pub const RESTORE: usize = 106;
pub const REPORTS: usize = 107;
static RESTART: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

// Explorer delivers notifications directly to the window procedure. Relay only
// our own menu actions to the message loop which owns all mutable UI state.
pub unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_POWERBROADCAST if w == PBT_POWERSETTINGCHANGE as usize && l != 0 => {
                // Windows owns the payload for the duration of this call.
                let setting = l as *const POWERBROADCAST_SETTING;
                let id = (*setting).PowerSetting;
                let wanted = GUID_SESSION_DISPLAY_STATUS;
                if id.data1 == wanted.data1
                    && id.data2 == wanted.data2
                    && id.data3 == wanted.data3
                    && id.data4 == wanted.data4
                    && (*setting).DataLength == 4
                {
                    let state = std::ptr::addr_of!((*setting).Data)
                        .cast::<u32>()
                        .read_unaligned();
                    DISPLAY.store(state, Ordering::Relaxed);
                }
                1
            }
            m if m >= 0xc000 && m == RESTART.load(std::sync::atomic::Ordering::Relaxed) => {
                PostMessageW(hwnd, COMMAND, RESTORE, 0);
                0
            }
            CALLBACK if w == 1 => {
                match l as u32 {
                    WM_LBUTTONUP => {
                        PostMessageW(hwnd, COMMAND, SETTINGS, 0);
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        PostMessageW(hwnd, COMMAND, 0, 0);
                    }
                    _ => {}
                }
                0
            }
            WM_CLOSE => {
                PostMessageW(hwnd, COMMAND, EXIT, 0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}
pub struct Tray {
    data: NOTIFYICONDATAW,
}
impl Tray {
    pub fn install(hwnd: HWND, module: HMODULE) -> Self {
        unsafe {
            let mut icon = LoadIconW(module, std::ptr::without_provenance(1));
            if icon.is_null() {
                icon = LoadIconW(null_mut(), IDI_APPLICATION)
            }
            let mut data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_TIP | NIF_ICON | NIF_MESSAGE,
                uCallbackMessage: CALLBACK,
                hIcon: icon,
                ..Default::default()
            };
            let tip = wide(concat!(
                "FastestMon ",
                env!("CARGO_PKG_VERSION"),
                "  ·  Открыть настройки"
            ));
            data.szTip[..tip.len()].copy_from_slice(&tip);
            let restored = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
            RESTART.store(restored, std::sync::atomic::Ordering::Relaxed);
            let tray = Self { data };
            tray.restore();
            tray
        }
    }
    pub fn restore(&self) {
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &self.data);
        }
    }
    pub fn menu(&self, visible: bool, editing: bool) -> usize {
        unsafe {
            let hwnd = self.data.hWnd;
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return 0;
            }
            for (id, label) in [
                (SETTINGS, "Настройки"),
                (
                    TOGGLE,
                    if visible {
                        "Скрыть оверлей"
                    } else {
                        "Показать оверлей"
                    },
                ),
                (PROFILE, "Следующий профиль"),
                (RESET, "Сбросить статистику"),
                (REPORTS, "Открыть папку замеров"),
                (0, ""),
                (EXIT, "Выход"),
            ] {
                let flags = match id {
                    0 => MF_SEPARATOR,
                    PROFILE if editing => MF_GRAYED,
                    _ => MF_STRING,
                };
                AppendMenuW(menu, flags, id, wide(label).as_ptr());
            }
            let mut pos = POINT::default();
            GetCursorPos(&mut pos);
            SetForegroundWindow(hwnd);
            let choice = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
                pos.x,
                pos.y,
                0,
                hwnd,
                null(),
            );
            PostMessageW(hwnd, WM_NULL, 0, 0);
            DestroyMenu(menu);
            choice as usize
        }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &self.data);
        }
    }
}

#[test]
fn second_launch_only_signals_matching_config() {
    let name = format!("FastestMon-test-{}", std::process::id());
    let path = Path::new(&name);
    let owner = Instance::claim(path).unwrap().unwrap();
    assert!(!owner.requested());
    assert!(Instance::claim(path).unwrap().is_none());
    assert!(owner.requested());
    assert!(!owner.requested());
    drop(owner);
    assert!(Instance::claim(path).unwrap().is_some());
}
