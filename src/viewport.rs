//! Place the panel using the selected display's physical pixels, including
//! monitors to the left or above the primary screen (negative coordinates).
use crate::config::Layout;
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Gdi::*,
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewport {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    dpi: u32,
}

impl Viewport {
    pub fn for_window(window: HWND) -> Self {
        unsafe {
            let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return Self {
                    left: 0,
                    top: 0,
                    width: GetSystemMetrics(SM_CXSCREEN),
                    height: GetSystemMetrics(SM_CYSCREEN),
                    dpi: GetDpiForSystem(),
                };
            }
            let (mut x, mut y) = (0, 0);
            if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) != 0 || x == 0 {
                x = GetDpiForSystem();
            }
            let area = info.rcWork;
            Self {
                left: area.left,
                top: area.top,
                width: area.right - area.left,
                height: area.bottom - area.top,
                dpi: x,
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
