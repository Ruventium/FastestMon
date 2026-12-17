use crate::config::Config;
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, RECT},
    Graphics::Gdi::*,
    System::Threading::*,
    UI::WindowsAndMessaging::*,
};

#[derive(Default)]
pub struct Focus {
    pid: u32,
    path: String,
    pub recent: String,
    pub history: Vec<String>,
}
fn path(pid: u32) -> String {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return String::new();
        }
        let mut buffer = vec![0u16; 32768];
        let mut n = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut n);
        CloseHandle(process);
        if ok == 0 {
            String::new()
        } else {
            String::from_utf16_lossy(&buffer[..n as usize]).to_lowercase()
        }
    }
}
pub fn name(p: &str) -> &str {
    p.rsplit('\\').next().unwrap_or_default()
}
fn shell(p: &str) -> bool {
    matches!(
        name(p),
        "" | "explorer.exe"
            | "shellexperiencehost.exe"
            | "startmenuexperiencehost.exe"
            | "searchhost.exe"
            | "dwm.exe"
            | "fastestmon.exe"
            | "textinputhost.exe"
            | "sihost.exe"
    )
}
fn engine(class: &str, exe: &str) -> bool {
    matches!(
        class,
        "UnityWndClass" | "UnrealWindow" | "Godot" | "Godot_Engine"
    ) || exe.ends_with("-shipping.exe")
}
fn decide(c: &Config, p: &str, evidence: bool) -> bool {
    if shell(p) {
        return false;
    }
    if let Some(&allow) = c.rules.get(p) {
        return allow;
    }
    if c.everywhere {
        return true;
    }
    match name(p) {
        "megabonk.exe" | "deadlock.exe" | "project8.exe" => true,
        "blender.exe"
        | "obs64.exe"
        | "unity.exe"
        | "unrealeditor.exe"
        | "wallpaper32.exe"
        | "wallpaper64.exe"
        | "losslessscaling.exe"
        | "steamerrorreporter.exe"
        | "fastestmon-diagnostics.exe"
        | "powerpnt.exe"
        | "photoshop.exe"
        | "devenv.exe"
        | "telegram.exe"
        | "mpc-hc64.exe"
        | "chrome.exe"
        | "msedge.exe"
        | "firefox.exe"
        | "brave.exe"
        | "opera.exe"
        | "steam.exe"
        | "steamwebhelper.exe"
        | "vlc.exe"
        | "mpv.exe"
        | "discord.exe"
        | "code.exe"
        | "windowsterminal.exe"
        | "applicationframehost.exe"
        | "epicgameslauncher.exe" => false,
        _ => {
            [
                r"\steamapps\common\",
                r"\xboxgames\",
                r"\epic games\",
                r"\gog games\",
            ]
            .iter()
            .any(|folder| p.contains(folder))
                || evidence
        }
    }
}
impl Focus {
    pub fn allowed(&mut self, c: &Config, hwnd: HWND, pid: u32) -> bool {
        if pid == 0 || hwnd.is_null() {
            self.pid = 0;
            return false;
        }
        if self.pid != pid {
            self.path = path(pid);
            self.pid = pid;
            if !shell(&self.path) {
                self.recent.clone_from(&self.path);
                self.history.retain(|old| old != &self.path);
                self.history.insert(0, self.path.clone());
                self.history.truncate(8);
            }
        }
        if shell(&self.path) {
            return false;
        }
        unsafe {
            let mut rect = RECT::default();
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if IsIconic(hwnd) != 0 || IsWindowVisible(hwnd) == 0 {
                return false;
            }
            let full = GetWindowRect(hwnd, &mut rect) != 0
                && GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info)
                    != 0
                && {
                    let m = info.rcMonitor;
                    rect.left == m.left
                        && rect.top == m.top
                        && rect.right == m.right
                        && rect.bottom == m.bottom
                };
            let mut class = [0u16; 128];
            let n = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
            decide(
                c,
                &self.path,
                full || engine(&String::from_utf16_lossy(&class[..n]), name(&self.path)),
            )
        }
    }
}
#[test]
fn scoped_rules() {
    assert!(engine("UnityWndClass", "foo.exe"));
    assert!(engine("", "foo-win64-shipping.exe"));
    assert!(!engine("Chrome_WidgetWin_1", "app.exe"));
    assert!(!decide(
        &Config::default(),
        r"d:\steamapps\common\example\wallpaper64.exe",
        true
    ));
    let mut c = Config::default();
    let game = r"d:\steamapps\common\game\game.exe";
    assert!(decide(&c, game, false));
    assert!(!decide(&c, "chrome.exe", true));
    assert!(!decide(&c, "editor.exe", false));
    assert!(decide(&c, "game.exe", true));
    c.rules.insert(game.into(), false);
    c.rules.insert("chrome.exe".into(), true);
    assert!(decide(&c, "chrome.exe", false));
    assert!(!decide(&c, r"d:\chrome.exe", false));
    c.everywhere = true;
    assert!(!decide(&c, game, true));
    assert!(!decide(&c, "explorer.exe", true));
}
