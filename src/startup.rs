//! Share the per-user Startup shortcut with Inno Setup. Never replace
//! another installation's link or change Windows elevation policy.
use std::{
    io,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{System::Com::*, UI::Shell::*},
    core::{HSTRING, Interface},
};
use windows_sys::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};

#[path = "logon.rs"]
pub(crate) mod logon;
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
pub fn enabled(elevate: &mut bool) -> io::Result<bool> {
    if logon::state(None).ok().flatten() == Some(true) {
        *elevate = true;
        return Ok(true);
    }
    shortcut(None)
}
pub fn set(on: bool, elevate: bool) -> io::Result<bool> {
    if let Some(old) = logon::state(None).unwrap_or(None) {
        let desired = on && elevate;
        if old != desired {
            logon::state(Some(desired))?;
        }
        if let Err(e) = shortcut(Some(on && !desired)) {
            if old != desired {
                let _ = logon::state(Some(old));
            }
            return Err(e);
        }
        return Ok(on);
    }
    shortcut(Some(on))
}
fn shortcut(request: Option<bool>) -> io::Result<bool> {
    let mut dir = [0u16; 260];
    unsafe {
        SHGetFolderPathW(None, CSIDL_STARTUP as i32, None, 0, &mut dir)?;
    }
    let path = PathBuf::from(String::from_utf16_lossy(
        &dir[..dir.iter().position(|&n| n == 0).unwrap_or(dir.len())],
    ))
    .join("FastestMon.lnk");
    link(&path, &std::env::current_exe()?, request)
}
fn link(path: &Path, exe: &Path, request: Option<bool>) -> io::Result<bool> {
    let exists = path.try_exists()?;
    if !exists && request != Some(true) {
        return Ok(false);
    }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _guard = Apartment;
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = shell.cast()?;
        let name = HSTRING::from(path.as_os_str());
        if exists {
            file.Load(&name, STGM_READ)?;
            let mut dest = [0u16; 32768];
            shell.GetPath(&mut dest, std::ptr::null_mut(), 0)?;
            let dest = String::from_utf16_lossy(
                &dest[..dest.iter().position(|&n| n == 0).unwrap_or(dest.len())],
            );
            if dest.to_lowercase() != exe.to_string_lossy().to_lowercase() {
                return if request == Some(true) {
                    Err(io::Error::other(crate::locale::tr(
                        "Another copy of FastestMon is already configured to start at sign-in",
                        "В автозагрузке уже есть другая копия FastestMon",
                    )))
                } else {
                    Ok(false)
                };
            }
            if request == Some(true) {
                shell.SetArguments(&HSTRING::from("--startup"))?;
                file.Save(&name, true)?;
            }
            if request == Some(false) {
                drop(file);
                drop(shell);
                std::fs::remove_file(path)?;
                return Ok(false);
            }
        } else {
            shell.SetPath(&HSTRING::from(exe.as_os_str()))?;
            shell.SetArguments(&HSTRING::from("--startup"))?;
            file.Save(&name, true)?;
        }
    }
    Ok(true)
}

// Keep the current instance alive during consent so cancellation never
// drops a tray icon or a shortcut. The replacement waits for the old owner
// to finish. Only a fixed argument is accepted across the privilege boundary.
pub enum Launch {
    Background,
    Interactive,
    Settings,
}

pub fn request_admin(launch: Launch) -> io::Result<bool> {
    use crate::metrics::wide;
    use std::os::windows::ffi::OsStrExt;
    if unsafe { IsUserAnAdmin() != 0 } {
        return Ok(false);
    }
    let path = std::env::current_exe()?;
    let exe = path
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            wide("runas").as_ptr(),
            exe.as_ptr(),
            wide(match launch {
                Launch::Background => "--consented --startup",
                Launch::Interactive => "--consented",
                Launch::Settings => "--consented --settings",
            })
            .as_ptr(),
            std::ptr::null(),
            1,
        )
    } as isize;
    if result > 32 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(windows_sys::Win32::Foundation::ERROR_CANCELLED as i32) {
        return Ok(false);
    }
    Err(error)
}

pub fn consent_message(result: io::Result<bool>) -> String {
    match result {
        Err(e) => crate::local_format!(
            "Could not restart as administrator — {e}",
            "Не удалось запросить права — {e}"
        ),
        _ => crate::locale::tr(
            "Administrator access declined. Standard monitoring continues.",
            "Запрос отменён. Мониторинг продолжается с обычными правами.",
        )
        .to_owned(),
    }
}
#[test]
fn startup_uses_only_own_shortcut() {
    let path = std::env::temp_dir().join(format!("FastestMon-{}-test.lnk", std::process::id()));
    let exe = std::env::current_exe().unwrap();
    assert!(!link(&path, &exe, None).unwrap());
    assert!(link(&path, &exe, Some(true)).unwrap());
    assert!(link(&path, &exe, None).unwrap());
    assert!(link(&path, Path::new("different.exe"), Some(true)).is_err());
    assert!(!link(&path, Path::new("different.exe"), Some(false)).unwrap());
    assert!(path.exists());
    assert!(!link(&path, &exe, Some(false)).unwrap());
    assert!(!path.exists());
}
