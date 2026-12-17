use windows_sys::Win32::{
    Foundation::{HWND, LPARAM},
    UI::WindowsAndMessaging::DEVICE_NOTIFY_WINDOW_HANDLE,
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

/// # Safety
/// Called only for the power setting broadcast delivered to the registered window.
pub unsafe fn receive(l: LPARAM) {
    unsafe {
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
    }
}
