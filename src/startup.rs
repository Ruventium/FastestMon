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

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
pub fn enabled() -> io::Result<bool> {
    shortcut(None)
}
pub fn set(on: bool) -> io::Result<bool> {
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
            if request == Some(false) {
                drop(file);
                drop(shell);
                std::fs::remove_file(path)?;
                return Ok(false);
            }
        } else {
            shell.SetPath(&HSTRING::from(exe.as_os_str()))?;
            file.Save(&name, true)?;
        }
    }
    Ok(true)
}

// Only an explicit preference on a normal launch may request consent.
// Never forward arbitrary arguments to the elevated process.
pub fn request_admin() -> bool {
    use crate::metrics::wide;
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    unsafe {
        if IsUserAnAdmin() != 0 {
            return false;
        }
        ShellExecuteW(
            std::ptr::null_mut(),
            wide("runas").as_ptr(),
            wide(&exe.to_string_lossy()).as_ptr(),
            wide("--consented").as_ptr(),
            std::ptr::null(),
            1,
        ) as isize
            > 32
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
