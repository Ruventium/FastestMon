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
pub const RECENT: usize = 200;
pub const AUTO: usize = 108;
pub const ALLOW: usize = 109;
pub const DENY: usize = 110;
pub const APP_PROFILE_AUTO: usize = 111;
pub const APP_PROFILE_BASE: usize = 112;
pub const REPORTS: usize = 107;
static RESTART: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

// Explorer delivers notifications directly to the window procedure. Relay only
// our own menu actions to the message loop which owns all mutable UI state.
pub unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_POWERBROADCAST if w == PBT_POWERSETTINGCHANGE as usize && l != 0 => {
                crate::probe::display::receive(l);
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
            let tip = wide(&format!(
                "FastestMon {}{}",
                env!("CARGO_PKG_VERSION"),
                crate::locale::tr("  ·  Open settings", "  ·  Открыть настройки")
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
    pub fn menu(
        &self,
        visible: bool,
        editing: bool,
        focus: &crate::visibility::Focus,
        cfg: &crate::config::Config,
        shortcut: &str,
    ) -> usize {
        unsafe {
            let hwnd = self.data.hWnd;
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return 0;
            }
            let recent = &focus.recent;
            let rule = cfg.rules.get(recent).copied();
            if !recent.is_empty() {
                let title = crate::visibility::name(recent).replace('&', "&&");
                AppendMenuW(menu, MF_GRAYED, 0, wide(&title).as_ptr());
                for (id, label, value) in [
                    (
                        AUTO,
                        crate::locale::tr("Use default rules", "По общим правилам"),
                        None,
                    ),
                    (
                        ALLOW,
                        crate::locale::tr("Show in this app", "Показывать в приложении"),
                        Some(true),
                    ),
                    (
                        DENY,
                        crate::locale::tr("Hide in this app", "Скрывать в приложении"),
                        Some(false),
                    ),
                ] {
                    AppendMenuW(
                        menu,
                        if value == rule { MF_CHECKED } else { MF_STRING },
                        id,
                        wide(label).as_ptr(),
                    );
                }
                let pm = CreatePopupMenu();
                if !pm.is_null() {
                    let bound = cfg.app_profiles.get(recent).copied();
                    AppendMenuW(
                        pm,
                        if bound.is_none() {
                            MF_CHECKED
                        } else {
                            MF_STRING
                        },
                        APP_PROFILE_AUTO,
                        wide(crate::locale::tr("Default", "Общий")).as_ptr(),
                    );
                    for (i, name) in crate::config::modes().iter().enumerate() {
                        AppendMenuW(
                            pm,
                            if bound == Some(i) {
                                MF_CHECKED
                            } else {
                                MF_STRING
                            },
                            APP_PROFILE_BASE + i,
                            wide(name).as_ptr(),
                        );
                    }
                    if AppendMenuW(
                        menu,
                        MF_POPUP,
                        pm as usize,
                        wide(crate::locale::tr("App profile", "Профиль приложения")).as_ptr(),
                    ) == 0
                    {
                        DestroyMenu(pm);
                    }
                }
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
            }
            if focus.history.len() > 1 {
                let list = CreatePopupMenu();
                if !list.is_null() {
                    for (index, path) in focus.history.iter().enumerate() {
                        let sub = CreatePopupMenu();
                        if sub.is_null() {
                            continue;
                        }
                        for (offset, (title, value)) in [
                            (crate::locale::tr("Auto", "Авто"), None),
                            (crate::locale::tr("Show", "Показывать"), Some(true)),
                            (crate::locale::tr("Hide", "Скрывать"), Some(false)),
                        ]
                        .iter()
                        .enumerate()
                        {
                            let flags = if cfg.rules.get(path).copied() == *value {
                                MF_CHECKED
                            } else {
                                MF_STRING
                            };
                            AppendMenuW(
                                sub,
                                flags,
                                RECENT + index * 3 + offset,
                                wide(title).as_ptr(),
                            );
                        }
                        let title = crate::visibility::name(path).replace('&', "&&");
                        if AppendMenuW(list, MF_POPUP, sub as usize, wide(&title).as_ptr()) == 0 {
                            DestroyMenu(sub);
                        }
                    }
                    if AppendMenuW(
                        menu,
                        MF_POPUP,
                        list as usize,
                        wide(crate::locale::tr("Recent apps", "Недавние приложения")).as_ptr(),
                    ) == 0
                    {
                        DestroyMenu(list);
                    }
                }
            }
            for (id, label) in [
                (SETTINGS, crate::locale::tr("Settings", "Настройки")),
                (
                    TOGGLE,
                    if visible {
                        crate::locale::tr("Hide overlay", "Скрыть оверлей")
                    } else {
                        crate::locale::tr("Show overlay", "Показать оверлей")
                    },
                ),
                (
                    PROFILE,
                    crate::locale::tr("Next profile", "Следующий профиль"),
                ),
                (
                    RESET,
                    crate::locale::tr("Reset statistics", "Сбросить статистику"),
                ),
                (
                    REPORTS,
                    crate::locale::tr("Open recordings", "Открыть папку замеров"),
                ),
                (0, ""),
                (EXIT, crate::locale::tr("Exit", "Выход")),
            ] {
                let flags = match id {
                    0 => MF_SEPARATOR,
                    PROFILE if editing => MF_GRAYED,
                    _ => MF_STRING,
                };
                let label = if id == TOGGLE {
                    format!("{label}\t{shortcut}")
                } else {
                    label.to_owned()
                };
                AppendMenuW(menu, flags, id, wide(&label).as_ptr());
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
