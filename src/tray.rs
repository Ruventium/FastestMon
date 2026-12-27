//! The installed app and each portable configuration have one owner per Windows session.
use crate::{
    config::{Config, modes},
    locale::tr,
    metrics::wide,
    popup::Row,
    visibility::Focus,
};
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
    // Only an interactive second launch is a request to edit settings.
    // Logon and elevation retries must never wake the current owner.
    pub fn claim(
        path: &Path,
        background: bool,
        timeout: std::time::Duration,
    ) -> io::Result<Option<Self>> {
        let start = std::time::Instant::now();
        let mut key = DefaultHasher::new();
        path.to_string_lossy().to_lowercase().hash(&mut key);
        let name = wide(&format!("Local\\FastestMon.settings.{:016x}", key.finish()));
        loop {
            unsafe {
                let event = CreateEventW(null(), 0, 0, name.as_ptr());
                let status = GetLastError();
                if event.is_null() {
                    if status == ERROR_ACCESS_DENIED {
                        if background {
                            return Ok(None);
                        }
                        // An elevated owner may reject EVENT_ALL_ACCESS. A second
                        // copy only needs to signal the existing settings event.
                        let signal = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
                        if !signal.is_null() {
                            let signal = Self(signal);
                            if SetEvent(signal.0) != 0 {
                                return Ok(None);
                            }
                        }
                        return Err(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            tr(
                                "Cannot open the running instance. Use its tray icon to open settings.",
                                "Нет доступа к запущенному экземпляру. Откройте настройки через значок в трее.",
                            ),
                        ));
                    }
                    return Err(io::Error::from_raw_os_error(status as i32));
                }
                let owner = Self(event);
                if status == ERROR_ALREADY_EXISTS {
                    if start.elapsed() < timeout {
                        drop(owner);
                        std::thread::sleep(std::time::Duration::from_millis(40));
                        continue;
                    }
                    if !background && SetEvent(event) == 0 {
                        return Err(io::Error::last_os_error());
                    }
                    return Ok(None);
                }
                return Ok(Some(owner));
            }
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
pub const DONE: usize = 100;
pub const DIAGNOSE: usize = 115;
pub const ADMIN: usize = 116;
pub const RECORD: usize = 117;
pub const UPDATE: usize = 118;
pub const CLOSE_WINDOW: usize = 119;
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
                PostMessageW(hwnd, COMMAND, CLOSE_WINDOW, 0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}
pub struct Menu<'a> {
    pub visible: bool,
    pub editing: bool,
    pub recording: bool,
    pub admin: bool,
    pub focus: &'a Focus,
    pub cfg: &'a Config,
    pub shortcuts: [String; crate::hotkeys::COUNT],
}
impl Menu<'_> {
    pub fn rows(&self) -> Vec<Row> {
        let cfg = self.cfg;
        let app = &self.focus.recent;
        let active = modes()[cfg.profile_for(app)];
        let access = if self.admin {
            tr("Administrator", "Администратор")
        } else {
            tr("Standard user", "Обычный доступ")
        };
        let profile = crate::local_format!("Profile · {active}", "Профиль · {active}");
        let shortcut = &self.shortcuts;
        let mut rows = vec![
            Row::heading(&profile, access),
            Row::new(SETTINGS, tr("Settings", "Настройки"), '\u{e713}').hint(&shortcut[2]),
            Row::new(
                TOGGLE,
                if self.visible {
                    tr("Hide overlay", "Скрыть оверлей")
                } else {
                    tr("Show overlay", "Показать оверлей")
                },
                '\u{e890}',
            )
            .hint(&shortcut[1]),
            Row::new(PROFILE, tr("Next profile", "Следующий профиль"), '\u{e7c4}')
                .hint(&shortcut[0])
                .enabled(!self.editing),
        ];
        if !app.is_empty() {
            let rule = cfg.rules.get(app).copied();
            rows.push(Row::divider());
            rows.push(Row::group(crate::visibility::name(app)));
            for (id, label, value) in [
                (AUTO, tr("Follow global rules", "По общим правилам"), None),
                (
                    ALLOW,
                    tr("Always show here", "Всегда показывать"),
                    Some(true),
                ),
                (DENY, tr("Always hide here", "Всегда скрывать"), Some(false)),
            ] {
                rows.push(Row::new(id, label, ' ').checked(rule == value));
            }
            let bound = cfg.app_profiles.get(app).copied();
            let mut profiles = vec![
                Row::new(APP_PROFILE_AUTO, tr("Global profile", "Общий профиль"), ' ')
                    .checked(bound.is_none()),
            ];
            for (i, mode) in modes().iter().enumerate() {
                profiles.push(Row::new(APP_PROFILE_BASE + i, mode, ' ').checked(bound == Some(i)));
            }
            rows.push(
                Row::new(0, tr("App profile", "Профиль приложения"), '\u{e7fc}')
                    .nested(profiles)
                    .enabled(!self.editing),
            );
        }
        if self.focus.history.len() > 1 {
            let mut apps = vec![];
            for (index, path) in self.focus.history.iter().enumerate() {
                let actions = [
                    (tr("Use defaults", "По общим правилам"), None),
                    (tr("Show", "Показывать"), Some(true)),
                    (tr("Hide", "Скрывать"), Some(false)),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, (name, value))| {
                    Row::new(RECENT + index * 3 + i, name, ' ')
                        .checked(cfg.rules.get(path).copied() == value)
                })
                .collect();
                apps.push(Row::new(0, crate::visibility::name(path), ' ').nested(actions));
            }
            rows.push(
                Row::new(0, tr("Recent apps", "Недавние приложения"), '\u{e81c}').nested(apps),
            );
        }
        rows.extend([
            Row::divider(),
            if self.recording {
                Row::new(
                    RECORD,
                    tr("Stop recording", "Остановить запись"),
                    '\u{e71a}',
                )
                .danger()
            } else {
                Row::new(RECORD, tr("Record CSV", "Записать CSV"), '\u{e7c8}')
                    .enabled(!self.editing)
            }
            .hint(&shortcut[4]),
            Row::new(
                RESET,
                tr("Reset statistics", "Сбросить статистику"),
                '\u{e72c}',
            )
            .hint(&shortcut[5]),
            Row::new(
                REPORTS,
                tr("Open recordings", "Открыть папку замеров"),
                '\u{e8b7}',
            ),
            Row::divider(),
            Row::new(DIAGNOSE, tr("Diagnostics", "Диагностика"), '\u{e9d9}'),
            Row::new(
                UPDATE,
                tr("Check for updates", "Проверить обновления"),
                '\u{e895}',
            ),
        ]);
        if !self.admin {
            rows.push(
                Row::new(
                    ADMIN,
                    tr(
                        "Restart as administrator",
                        "Перезапустить от администратора",
                    ),
                    '\u{ea18}',
                )
                .enabled(!self.editing && !self.recording),
            );
        }
        rows.push(
            Row::new(
                EXIT,
                tr("Quit FastestMon", "Выйти из FastestMon"),
                '\u{e7e8}',
            )
            .hint(&shortcut[3])
            .danger(),
        );
        rows
    }
}

pub struct Tray {
    pending: Option<std::thread::JoinHandle<usize>>,
    data: NOTIFYICONDATAW,
}
impl Tray {
    pub fn install(hwnd: HWND, module: HMODULE) -> Self {
        unsafe {
            // Choose the small icon resource for the taskbar DPI instead of
            // letting the shell downsample a large icon again.
            let mut icon = LoadImageW(
                module,
                std::ptr::without_provenance(1),
                IMAGE_ICON,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                LR_SHARED,
            );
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
            let tray = Self {
                data,
                pending: None,
            };
            tray.restore();
            tray
        }
    }
    pub fn restore(&self) {
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &self.data);
        }
    }
    pub fn refresh(&mut self) {
        let tip = wide(&format!(
            "FastestMon {}  ·  {}",
            env!("CARGO_PKG_VERSION"),
            tr("Open settings", "Открыть настройки")
        ));
        self.data.szTip.fill(0);
        let n = tip.len().min(self.data.szTip.len() - 1);
        self.data.szTip[..n].copy_from_slice(&tip[..n]);
        self.data.uFlags = NIF_TIP | NIF_ICON | NIF_MESSAGE;
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &self.data);
        }
    }
    fn show_balloon(&mut self, title: &str, body: &str, flags: u32) {
        let copy_wide = |dst: &mut [u16], text: &str| {
            dst.fill(0);
            let w = wide(text);
            let n = w.len().min(dst.len() - 1);
            dst[..n].copy_from_slice(&w[..n]);
        };
        copy_wide(&mut self.data.szInfoTitle, title);
        copy_wide(&mut self.data.szInfo, body);
        self.data.dwInfoFlags = flags;
        self.data.uFlags = NIF_TIP | NIF_ICON | NIF_MESSAGE | NIF_INFO;
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &self.data);
        }
        self.data.uFlags = NIF_TIP | NIF_ICON | NIF_MESSAGE;
    }
    pub fn notify(&mut self, title: &str, body: &str) {
        self.show_balloon(title, body, NIIF_INFO);
    }
    pub fn notify_alert(&mut self, title: &str, body: &str, critical: bool) {
        self.show_balloon(
            title,
            body,
            if critical { NIIF_ERROR } else { NIIF_WARNING },
        );
    }
    pub fn open(&mut self, menu: Menu<'_>) -> io::Result<()> {
        if self.pending.is_some() {
            return Ok(());
        }
        let hwnd = self.data.hWnd as usize;
        let rows = menu.rows();
        let palette = menu.cfg.theme.palette(menu.cfg.accent);
        let system_font = menu.cfg.system_font;
        let mut point = POINT::default();
        unsafe {
            GetCursorPos(&mut point);
        }
        self.pending = Some(
            std::thread::Builder::new()
                .name("FastestMon menu".into())
                .spawn(move || {
                    let result = crate::popup::show(rows, point, palette, system_font);
                    unsafe {
                        PostMessageW(hwnd as HWND, COMMAND, DONE, 0);
                    }
                    result
                })?,
        );
        Ok(())
    }
    pub fn finish(&mut self) -> usize {
        if self.pending.as_ref().is_some_and(|job| !job.is_finished()) {
            // The completion message can arrive just before the thread exits.
            return 0;
        }
        self.pending
            .take()
            .and_then(|job| job.join().ok())
            .unwrap_or(0)
    }
    pub fn menu_active(&self) -> bool {
        self.pending.is_some()
    }
    pub fn completed(&self) -> bool {
        self.pending.as_ref().is_some_and(|job| job.is_finished())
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
    let owner = Instance::claim(path, false, std::time::Duration::ZERO)
        .unwrap()
        .unwrap();
    assert!(!owner.requested());
    assert!(
        Instance::claim(path, true, std::time::Duration::ZERO)
            .unwrap()
            .is_none()
    );
    assert!(!owner.requested());
    assert!(
        Instance::claim(path, false, std::time::Duration::ZERO)
            .unwrap()
            .is_none()
    );
    assert!(owner.requested());
    assert!(!owner.requested());
    drop(owner);
    assert!(
        Instance::claim(path, false, std::time::Duration::ZERO)
            .unwrap()
            .is_some()
    );
}

#[test]
fn consented_handoff_waits_without_reopening_the_original_window() {
    let path = std::path::PathBuf::from(format!("FastestMon-handoff-{}", std::process::id()));
    let first = Instance::claim(&path, false, std::time::Duration::ZERO)
        .unwrap()
        .unwrap();
    let child = path.clone();
    let next = std::thread::spawn(move || {
        Instance::claim(&child, true, std::time::Duration::from_secs(2))
            .unwrap()
            .is_some()
    });
    std::thread::sleep(std::time::Duration::from_millis(120));
    assert!(!first.requested());
    drop(first);
    assert!(next.join().unwrap());
    assert!(
        Instance::claim(&path, false, std::time::Duration::ZERO)
            .unwrap()
            .is_some()
    );
}
