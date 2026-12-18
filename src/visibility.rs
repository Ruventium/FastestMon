use crate::config::Config;
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE, RECT},
    Graphics::Gdi::*,
    System::{Diagnostics::ToolHelp::*, Threading::*},
    UI::WindowsAndMessaging::*,
};

#[derive(Default)]
pub struct Focus {
    pid: u32,
    path: String,
    pub api: &'static str,
    api_checked_at: Option<Instant>,
    pub recent: String,
    pub history: Vec<String>,
}
fn api_bit(module: &str) -> u8 {
    if module.eq_ignore_ascii_case("d3d12core.dll") || module.eq_ignore_ascii_case("d3d12.dll") {
        1
    } else if module.eq_ignore_ascii_case("vulkan-1.dll") {
        2
    } else if module.eq_ignore_ascii_case("d3d11.dll") {
        4
    } else if module.eq_ignore_ascii_case("d3d10.dll")
        || module.eq_ignore_ascii_case("d3d10core.dll")
        || module.eq_ignore_ascii_case("d3d10_1.dll")
    {
        8
    } else if module.eq_ignore_ascii_case("opengl32.dll") {
        16
    } else if module.eq_ignore_ascii_case("d3d9.dll") {
        32
    } else {
        0
    }
}
fn api_from_mask(mask: u8) -> &'static str {
    if mask & 1 != 0 {
        "DX12"
    } else if mask & 2 != 0 {
        "Vulkan"
    } else if mask & 4 != 0 {
        "DX11"
    } else if mask & 8 != 0 {
        "DX10"
    } else if mask & 16 != 0 {
        "OpenGL"
    } else if mask & 32 != 0 {
        "DX9"
    } else {
        ""
    }
}
#[cfg(test)]
fn detect_api<'a>(modules: impl IntoIterator<Item = &'a str>) -> &'static str {
    let mut mask = 0u8;
    for module in modules {
        mask |= api_bit(module);
    }
    api_from_mask(mask)
}
fn graphics_api(pid: u32) -> &'static str {
    if pid == 0 {
        return "";
    }
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return "";
        }
        let mut entry = MODULEENTRY32W {
            dwSize: size_of::<MODULEENTRY32W>() as u32,
            ..Default::default()
        };
        let mut mask = 0u8;
        if Module32FirstW(snap, &mut entry) != 0 {
            loop {
                let len = entry
                    .szModule
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szModule.len());
                let name = String::from_utf16_lossy(&entry.szModule[..len]);
                mask |= api_bit(&name);
                if Module32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        api_from_mask(mask)
    }
}
fn process_path(pid: u32) -> String {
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
            String::from_utf16_lossy(&buffer[..n as usize])
        }
    }
}
fn path(pid: u32) -> String {
    process_path(pid).to_lowercase()
}
pub fn game_name(pid: u32) -> String {
    let executable = process_path(pid);
    let p = std::path::Path::new(&executable);
    let mut parts = p.components();
    while let Some(part) = parts.next() {
        if part.as_os_str().eq_ignore_ascii_case("common")
            && let Some(game) = parts.next()
        {
            return game.as_os_str().to_string_lossy().into_owned();
        }
    }
    p.file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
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
            self.api = "";
            self.api_checked_at = None;
            return false;
        }
        if self.pid != pid {
            self.path = path(pid);
            self.pid = pid;
            if shell(&self.path) {
                self.api = "";
                self.api_checked_at = None;
            } else {
                self.api = graphics_api(pid);
                self.api_checked_at = Some(Instant::now());
                self.recent.clone_from(&self.path);
                self.history.retain(|old| old != &self.path);
                self.history.insert(0, self.path.clone());
                self.history.truncate(8);
            }
        } else if self.api.is_empty()
            && !shell(&self.path)
            && self
                .api_checked_at
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(2))
        {
            self.api = graphics_api(pid);
            self.api_checked_at = Some(Instant::now());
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
#[test]
fn detects_graphics_api_priority() {
    assert_eq!(detect_api(["kernel32.dll"]), "");
    assert_eq!(detect_api(["d3d9.dll"]), "DX9");
    assert_eq!(detect_api(["opengl32.dll", "d3d9.dll"]), "OpenGL");
    assert_eq!(detect_api(["d3d10core.dll", "opengl32.dll"]), "DX10");
    assert_eq!(
        detect_api(["d3d11.dll", "d3d10.dll", "opengl32.dll"]),
        "DX11"
    );
    assert_eq!(detect_api(["vulkan-1.dll", "d3d11.dll"]), "Vulkan");
    assert_eq!(
        detect_api(["D3D12Core.DLL", "d3d11.dll", "vulkan-1.dll"]),
        "DX12"
    );
}
