//! Non-blocking GitHub Releases update checker over System32 winhttp.dll.
use crate::metrics::wide;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE},
    System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    UI::Shell::ShellExecuteW,
};

const RELEASES_PREFIX: &str = "https://github.com/Ruventium/FastestMon/releases/";
const MAX_JSON_BYTES: usize = 256 * 1024;
const TIMEOUT_MS: i32 = 5000;
const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
const WINHTTP_QUERY_STATUS_CODE_NUMBER: u32 = 19 | 0x2000_0000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateStatus {
    UpToDate(String),
    Available { tag: String, url: String },
    Error(String),
}

pub fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let trimmed = s.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn is_newer(current: &str, latest: &str) -> bool {
    let (Some(cur), Some(lat)) = (parse_version(current), parse_version(latest)) else {
        return false;
    };
    lat > cur
}

pub fn parse_release_json(body: &str) -> Result<(String, String), String> {
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("invalid JSON: {e}"))?;
    let tag = v
        .get("tag_name")
        .and_then(|t| t.as_str())
        .map(str::trim)
        .filter(|s| parse_version(s).is_some())
        .ok_or_else(|| "missing valid tag_name".to_owned())?
        .to_owned();
    let url = v
        .get("html_url")
        .and_then(|u| u.as_str())
        .map(str::trim)
        .filter(|u| u.starts_with(RELEASES_PREFIX))
        .ok_or_else(|| "untrusted release URL".to_owned())?
        .to_owned();
    Ok((tag, url))
}

pub fn open_url(url: &str) {
    if !url.starts_with(RELEASES_PREFIX) {
        return;
    }
    unsafe {
        ShellExecuteW(
            null_mut(),
            wide("open").as_ptr(),
            wide(url).as_ptr(),
            null(),
            null(),
            1,
        );
    }
}

type HInternet = *mut c_void;
type FnOpen = unsafe extern "system" fn(*const u16, u32, *const u16, *const u16, u32) -> HInternet;
type FnSetTimeouts = unsafe extern "system" fn(HInternet, i32, i32, i32, i32) -> i32;
type FnConnect = unsafe extern "system" fn(HInternet, *const u16, u16, u32) -> HInternet;
type FnOpenRequest = unsafe extern "system" fn(
    HInternet,
    *const u16,
    *const u16,
    *const u16,
    *const u16,
    *const *const u16,
    u32,
) -> HInternet;
type FnSendRequest =
    unsafe extern "system" fn(HInternet, *const u16, u32, *const c_void, u32, u32, usize) -> i32;
type FnReceiveResponse = unsafe extern "system" fn(HInternet, *mut c_void) -> i32;
type FnQueryHeaders =
    unsafe extern "system" fn(HInternet, u32, *const u16, *mut c_void, *mut u32, *mut u32) -> i32;
type FnReadData = unsafe extern "system" fn(HInternet, *mut c_void, u32, *mut u32) -> i32;
type FnCloseHandle = unsafe extern "system" fn(HInternet) -> i32;

struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}

struct InternetHandle(HInternet, FnCloseHandle);
impl Drop for InternetHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                (self.1)(self.0);
            }
        }
    }
}

pub fn check(current: &str) -> UpdateStatus {
    match fetch_latest(current).and_then(|body| parse_release_json(&body)) {
        Ok((tag, url)) => {
            if is_newer(current, &tag) {
                UpdateStatus::Available { tag, url }
            } else {
                UpdateStatus::UpToDate(tag)
            }
        }
        Err(e) => UpdateStatus::Error(e),
    }
}

fn fetch_latest(current: &str) -> Result<String, String> {
    unsafe {
        let module = LoadLibraryExW(
            wide("winhttp.dll").as_ptr(),
            null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
        if module.is_null() {
            return Err(
                crate::locale::tr("winhttp.dll unavailable", "winhttp.dll недоступна").into(),
            );
        }
        let _lib = Library(module);
        macro_rules! sym {
            ($name:literal, $ty:ty) => {
                GetProcAddress(module, concat!($name, "\0").as_ptr())
                    .map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(f))
                    .ok_or_else(|| concat!("missing ", $name).to_owned())?
            };
        }
        let open = sym!("WinHttpOpen", FnOpen);
        let set_timeouts = sym!("WinHttpSetTimeouts", FnSetTimeouts);
        let connect = sym!("WinHttpConnect", FnConnect);
        let open_request = sym!("WinHttpOpenRequest", FnOpenRequest);
        let send_request = sym!("WinHttpSendRequest", FnSendRequest);
        let receive = sym!("WinHttpReceiveResponse", FnReceiveResponse);
        let query_headers = sym!("WinHttpQueryHeaders", FnQueryHeaders);
        let read_data = sym!("WinHttpReadData", FnReadData);
        let close = sym!("WinHttpCloseHandle", FnCloseHandle);

        let agent = wide(&format!("FastestMon/{current}"));
        let mut h_session = open(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        );
        if h_session.is_null() {
            h_session = open(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                null(),
                null(),
                0,
            );
        }
        if h_session.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let session = InternetHandle(h_session, close);
        set_timeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS);

        let host = wide("api.github.com");
        let h_conn = connect(session.0, host.as_ptr(), 443, 0);
        if h_conn.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let conn = InternetHandle(h_conn, close);

        let verb = wide("GET");
        let path = wide("/repos/Ruventium/FastestMon/releases/latest");
        let h_req = open_request(
            conn.0,
            verb.as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        );
        if h_req.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let req = InternetHandle(h_req, close);

        let headers = wide("Accept: application/vnd.github+json\r\n");
        if send_request(req.0, headers.as_ptr(), u32::MAX, null(), 0, 0, 0) == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        if receive(req.0, null_mut()) == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }

        let mut status: u32 = 0;
        let mut status_len = size_of::<u32>() as u32;
        if query_headers(
            req.0,
            WINHTTP_QUERY_STATUS_CODE_NUMBER,
            null(),
            (&raw mut status).cast(),
            &raw mut status_len,
            null_mut(),
        ) == 0
        {
            return Err(std::io::Error::last_os_error().to_string());
        }
        if status != 200 {
            return Err(format!("HTTP {status}"));
        }

        let mut body = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let remaining = MAX_JSON_BYTES.saturating_sub(body.len());
            if remaining == 0 {
                break;
            }
            let to_read = remaining.min(buf.len()) as u32;
            let mut read: u32 = 0;
            if read_data(req.0, buf.as_mut_ptr().cast(), to_read, &raw mut read) == 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buf[..read as usize]);
        }
        String::from_utf8(body).map_err(|e| format!("UTF-8 error: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison_handles_prefixes_and_semvers() {
        assert_eq!(parse_version("v1.0.0"), Some((1, 0, 0)));
        assert_eq!(parse_version("1.2.3-pre"), Some((1, 2, 3)));
        assert_eq!(parse_version("1.0"), None);
        assert!(is_newer("1.0.0", "v1.0.1"));
        assert!(is_newer("1.0.0", "v1.1.0"));
        assert!(!is_newer("1.0.0", "v1.0.0"));
        assert!(!is_newer("1.1.0", "v1.0.9"));
        assert!(!is_newer("1.0.0", "invalid"));
    }

    #[test]
    fn release_json_accepts_official_url_and_rejects_untrusted_or_bad_payloads() {
        let ok_json = r#"{"tag_name":"v1.1.0","html_url":"https://github.com/Ruventium/FastestMon/releases/tag/v1.1.0"}"#;
        assert_eq!(
            parse_release_json(ok_json),
            Ok((
                "v1.1.0".into(),
                "https://github.com/Ruventium/FastestMon/releases/tag/v1.1.0".into()
            ))
        );
        let evil_json = r#"{"tag_name":"v1.2.0","html_url":"https://example.com/malware"}"#;
        assert!(parse_release_json(evil_json).is_err());
        assert!(parse_release_json("not json").is_err());
        assert!(parse_release_json(r#"{"tag_name":"bad"}"#).is_err());
    }
}
