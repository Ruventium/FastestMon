//! Place the panel using the selected display's physical pixels, including
//! monitors to the left or above the primary screen (negative coordinates).
use crate::config::Layout;
use std::ptr::{null, null_mut};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT},
        Graphics::Gdi::*,
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::BOOL,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewport {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    dpi: u32,
}

unsafe fn from_monitor(monitor: HMONITOR) -> Option<Viewport> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return None;
    }
    let (mut x, mut y) = (0, 0);
    if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) } != 0 || x == 0 {
        x = unsafe { GetDpiForSystem() };
    }
    let area = info.rcWork;
    Some(Viewport {
        left: area.left,
        top: area.top,
        width: area.right - area.left,
        height: area.bottom - area.top,
        dpi: x,
    })
}

fn monitors() -> Vec<HMONITOR> {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(monitor, &mut info) } != 0 {
            let entries = unsafe { &mut *(data as *mut Vec<(i32, i32, HMONITOR)>) };
            entries.push((info.rcWork.left, info.rcWork.top, monitor));
        }
        1
    }
    let mut entries = Vec::<(i32, i32, HMONITOR)>::new();
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(collect),
            std::ptr::from_mut(&mut entries) as LPARAM,
        );
    }
    entries.sort_by_key(|&(left, top, _)| (left, top));
    entries.into_iter().map(|(_, _, m)| m).collect()
}

pub fn monitor_count() -> u8 {
    monitors().len().clamp(1, 8) as u8
}

impl Viewport {
    pub fn for_preference(window: HWND, pref: u8) -> Self {
        if let Some(index) = pref.checked_sub(1)
            && let Some(&monitor) = monitors().get(index as usize)
            && let Some(view) = unsafe { from_monitor(monitor) }
        {
            return view;
        }
        Self::for_window(window)
    }

    pub fn for_window(window: HWND) -> Self {
        unsafe {
            let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
            if let Some(view) = from_monitor(monitor) {
                return view;
            }
            Self {
                left: 0,
                top: 0,
                width: GetSystemMetrics(SM_CXSCREEN),
                height: GetSystemMetrics(SM_CYSCREEN),
                dpi: GetDpiForSystem(),
            }
        }
    }

    pub fn place(&self, p: &Layout, settings: bool, (w, h): (i32, i32)) -> (i32, i32, (i32, i32)) {
        let scale =
            if settings { 1. } else { p.scale as f64 / 100. } * (self.dpi.max(1) as f64 / 96.);
        let margin = 10.min(self.width.min(self.height).max(0) / 4);
        let scale = scale
            .min((self.width - 2 * margin) as f64 / w as f64)
            .min((self.height - 2 * margin) as f64 / h as f64);
        let size = (
            ((w as f64 * scale) as i32).max(1),
            ((h as f64 * scale) as i32).max(1),
        );
        let offset = |free: i32, end: bool| {
            if settings {
                free / 2
            } else if end {
                free - margin
            } else {
                margin
            }
        };
        (
            self.left + offset(self.width - size.0, p.right),
            self.top + offset(self.height - size.1, p.bottom),
            size,
        )
    }
}

#[test]
fn negative_origin_and_dpi() {
    let mut layout = crate::config::Config::default().layouts[0].clone();
    let bounds = Viewport {
        left: -1920,
        top: -200,
        width: 1920,
        height: 1040,
        dpi: 144,
    };
    assert_eq!(
        bounds.place(&layout, false, (300, 400)),
        (-1910, -190, (450, 600))
    );
    layout.bottom = true;
    layout.right = true;
    assert_eq!(
        bounds.place(&layout, false, (300, 400)),
        (-460, 230, (450, 600))
    );
    assert_eq!(
        bounds.place(&layout, true, (640, 646)),
        (-1440, -165, (960, 969))
    );
}
#[test]
fn fit_in_small_work_area() {
    let bounds = Viewport {
        left: 5,
        top: 40,
        width: 800,
        height: 520,
        dpi: 192,
    };
    let layout = crate::config::Config::default().layouts[2].clone();
    let (x, y, (w, h)) = bounds.place(&layout, false, (400, 1080));
    assert_eq!(h, 500);
    assert!(x >= 15 && y >= 50 && x + w <= 795 && y + h <= 550);
}

#[test]
fn all_target_resolutions_and_dpis_fit_without_clipping() {
    let layouts = crate::config::Config::default().layouts;
    for (rw, rh) in [
        (1280, 720),
        (1280, 800),
        (1920, 1080),
        (2560, 1440),
        (3840, 2160),
    ] {
        for dpi in [96, 120, 144, 192] {
            let bounds = Viewport {
                left: 0,
                top: 0,
                width: rw,
                height: rh - 40,
                dpi,
            };
            for (settings, dims, layout) in [
                (true, (976, 646), &layouts[0]),
                (false, (296, 575), &layouts[0]),
                (false, (738, 38), &layouts[1]),
                (false, (400, 932), &layouts[2]),
            ] {
                let (x, y, (w, h)) = bounds.place(layout, settings, dims);
                assert!(w > 0 && h > 0, "{rw}x{rh}@{dpi}");
                assert!(
                    x >= bounds.left
                        && y >= bounds.top
                        && x + w <= bounds.left + bounds.width
                        && y + h <= bounds.top + bounds.height,
                    "overflow for {rw}x{rh}@{dpi}: placed ({x},{y},{w},{h})"
                );
            }
        }
    }
}
