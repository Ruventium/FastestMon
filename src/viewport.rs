//! Place the panel using the selected display's physical pixels, including
//! monitors to the left or above the primary screen (negative coordinates).
use crate::config::Layout;
use std::ptr::{null, null_mut};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT},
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

/// The settings canvas has a fixed aspect ratio. Keep labels and hit targets
/// at the same scale even when only one edge is dragged.
#[derive(Clone, Copy)]
pub struct Resize {
    origin: (i32, i32),
    size: (i32, i32),
    right: bool,
    bottom: bool,
}

impl Resize {
    pub fn hit((x, y): (i32, i32), (w, h): (i32, i32)) -> Option<Self> {
        let corner = x >= w - 24 && y >= h - 24;
        let right = corner || x >= w - 6;
        let bottom = corner || y >= h - 6;
        (right || bottom).then_some(Self {
            origin: (x, y),
            size: (w, h),
            right,
            bottom,
        })
    }
    pub fn cursor(self) -> *const u16 {
        match (self.right, self.bottom) {
            (true, true) => IDC_SIZENWSE,
            (true, false) => IDC_SIZEWE,
            _ => IDC_SIZENS,
        }
    }
    pub fn width(self, (x, y): (i32, i32), view: Viewport) -> u16 {
        let (w, h) = self.size;
        let dx = if self.right { x - self.origin.0 } else { 0 };
        let dy = if self.bottom {
            (y - self.origin.1) * w / h
        } else {
            0
        };
        let delta = if dx.abs() >= dy.abs() { dx } else { dy };
        let logical = (f64::from(w + delta) * 96. / f64::from(view.dpi.max(1))).round();
        (logical as u16).max(MIN_WIDTH)
    }
}
const MIN_WIDTH: u16 = 720;

impl Viewport {
    pub fn at((x, y): (i32, i32)) -> Option<Self> {
        unsafe { from_monitor(MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL)) }
    }

    // Collapse the navigation or move the preview to its own page before
    // resorting to uniform scaling on small displays.
    pub fn editor_width(&self, preferred: u16) -> i32 {
        let available =
            ((self.width - 2 * self.margin()) as f64 * 96. / self.dpi.max(1) as f64) as i32;
        let width = if preferred == 0 {
            1168
        } else {
            i32::from(preferred)
        };
        let wanted = width.min(available).clamp(i32::from(MIN_WIDTH), 1168);
        // Share a smaller drag between reflow and scaling so a vertical drag
        // changes the height as well, without shrinking every label at once.
        if preferred == 0 {
            wanted
        } else {
            wanted + (1168 - wanted) / 4
        }
    }

    pub fn panel(
        &self,
        pos: Option<(i32, i32)>,
        width: u16,
        dims: (i32, i32),
    ) -> (i32, i32, (i32, i32)) {
        let scale = if width == 0 {
            1.
        } else {
            f64::from(width.max(MIN_WIDTH)) / f64::from(dims.0)
        };
        let (w, h) = self.fit(scale, dims);
        let (x, y) = pos.unwrap_or((
            self.left + (self.width - w) / 2,
            self.top + (self.height - h) / 2,
        ));
        (
            x.clamp(self.left, self.left + (self.width - w).max(0)),
            y.clamp(self.top, self.top + (self.height - h).max(0)),
            (w, h),
        )
    }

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

    fn fit(&self, scale: f64, (w, h): (i32, i32)) -> (i32, i32) {
        let scale = scale * f64::from(self.dpi.max(1)) / 96.;
        let margin = self.margin();
        let scale = scale
            .min((self.width - 2 * margin) as f64 / w as f64)
            .min((self.height - 2 * margin) as f64 / h as f64);
        (
            ((w as f64 * scale).round() as i32).max(1),
            ((h as f64 * scale).round() as i32).max(1),
        )
    }

    fn margin(&self) -> i32 {
        10.min(self.width.min(self.height).max(0) / 4)
    }

    pub fn overlay(&self, p: &Layout, dims: (i32, i32)) -> (i32, i32, (i32, i32)) {
        let margin = self.margin();
        let size = self.fit(p.scale as f64 / 100., dims);
        let offset = |free: i32, end: bool| {
            if end { free - margin } else { margin }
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
        bounds.overlay(&layout, (300, 400)),
        (-1910, -190, (450, 600))
    );
    layout.bottom = true;
    layout.right = true;
    assert_eq!(bounds.overlay(&layout, (300, 400)), (-460, 230, (450, 600)));
    assert_eq!(bounds.panel(None, 0, (640, 646)), (-1440, -165, (960, 969)));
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
    let (x, y, (w, h)) = bounds.overlay(&layout, (400, 1080));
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
                let (x, y, (w, h)) = if settings {
                    bounds.panel(None, 0, dims)
                } else {
                    bounds.overlay(layout, dims)
                };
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

#[test]
fn resizing_keeps_aspect_and_fits_the_current_monitor() {
    let v = Viewport {
        left: -2560,
        top: 0,
        width: 2560,
        height: 1440,
        dpi: 144,
    };
    let dims = crate::ui::MENU;
    let (_, _, size) = v.panel(None, 0, dims);
    let drag = Resize::hit((size.0 - 8, size.1 - 8), size).unwrap();
    let width = drag.width((size.0 + 142, size.1), v);
    assert_eq!(width, 1076);
    let (x, y, (w, h)) = v.panel(Some((-2500, 30)), width, dims);
    assert_eq!((x, y, w), (-2500, 30, 1614));
    assert!((h * dims.0 - w * dims.1).abs() <= dims.0);
    assert_eq!(drag.width((0, 0), v), MIN_WIDTH);
    assert!(Resize::hit((300, 100), size).is_none());
    let (x, y, (w, h)) = v.panel(Some((-50, 1400)), u16::MAX, dims);
    assert!(x >= v.left && x + w <= 0 && y >= 0 && y + h <= v.height);
}
