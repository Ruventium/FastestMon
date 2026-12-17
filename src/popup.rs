//! A native popup keeps keyboard navigation, dismissal and screen-edge
//! placement. Its modal message loop runs on a short-lived window thread.
use crate::{
    metrics::wide,
    shape,
    theme::{Palette, rgb},
};
use std::{cell::RefCell, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Accessibility::*,
        Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED, ODT_MENU},
        HiDpi::*,
        WindowsAndMessaging::*,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Normal,
    Header,
    Group,
    Danger,
    Divider,
}
#[derive(Clone)]
pub struct Row {
    pub id: usize,
    text: String,
    hint: String,
    glyph: char,
    role: Role,
    enabled: bool,
    checked: bool,
    children: Vec<Row>,
}
impl Row {
    pub fn new(id: usize, text: &str, glyph: char) -> Self {
        Self {
            id,
            text: text.to_owned(),
            glyph,
            role: Role::Normal,
            hint: String::new(),
            enabled: true,
            checked: false,
            children: Vec::new(),
        }
    }
    pub fn hint(mut self, s: &str) -> Self {
        self.hint = s.to_owned();
        self
    }
    pub fn enabled(mut self, v: bool) -> Self {
        self.enabled = v;
        self
    }
    pub fn checked(mut self, v: bool) -> Self {
        self.checked = v;
        self
    }
    pub fn danger(mut self) -> Self {
        self.role = Role::Danger;
        self
    }
    pub fn nested(mut self, children: Vec<Row>) -> Self {
        self.children = children;
        self
    }
    pub fn heading(text: &str, hint: &str) -> Self {
        let mut row = Self::new(0, text, '\u{e7fc}').hint(hint).enabled(false);
        row.role = Role::Header;
        row
    }
    pub fn group(text: &str) -> Self {
        let mut row = Self::new(0, text, '\u{e71d}').enabled(false);
        row.role = Role::Group;
        row
    }
    pub fn divider() -> Self {
        let mut row = Self::new(0, "", ' ').enabled(false);
        row.role = Role::Divider;
        row
    }
    fn height(&self) -> i32 {
        match self.role {
            Role::Header => 48,
            Role::Divider => 11,
            Role::Group => 33,
            _ => 34,
        }
    }
    fn native_label(&self) -> Vec<u16> {
        let mut s = self.text.replace('&', "&&");
        if !self.hint.is_empty() {
            s.push('\t');
            s.push_str(&self.hint);
        }
        wide(&s)
    }
}

struct Style {
    scale: i32,
    palette: Palette,
    fonts: [HFONT; 4],
    background: HBRUSH,
    rows: Vec<(Row, i32)>,
}
impl Drop for Style {
    fn drop(&mut self) {
        unsafe {
            for h in self.fonts {
                DeleteObject(h);
            }
            DeleteObject(self.background);
        }
    }
}
fn px(v: i32, dpi: i32) -> i32 {
    (v * dpi + 48) / 96
}
impl Style {
    fn new(dpi: i32, palette: Palette, system_font: bool) -> Self {
        let icon = unsafe {
            CreateFontW(
                -px(16, dpi),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET.into(),
                0,
                0,
                ANTIALIASED_QUALITY.into(),
                0,
                wide("Segoe MDL2 Assets").as_ptr(),
            )
        };
        Self {
            scale: dpi,
            palette,
            rows: vec![],
            background: unsafe { CreateSolidBrush(rgb(palette.bg)) },
            fonts: [
                crate::font::create(px(15, dpi), 0, system_font),
                crate::font::create(px(16, dpi), 1, system_font),
                crate::font::create(px(13, dpi), 0, system_font),
                icon,
            ],
        }
    }
    fn draw(&self, dc: HDC, rect: RECT, row: &Row, selected: bool) {
        let palette = self.palette;
        let px = |v| px(v, self.scale);
        let saved = unsafe { SaveDC(dc) };
        let area = |l, t, r, b| RECT {
            left: rect.left + px(l),
            top: rect.top + px(t),
            right: rect.right - px(r),
            bottom: rect.bottom - px(b),
        };
        let text = |value: &str, mut r: RECT, color: u32, font: usize, align| unsafe {
            SelectObject(dc, self.fonts[font]);
            SetTextColor(dc, rgb(color));
            SetBkMode(dc, TRANSPARENT as i32);
            DrawTextW(
                dc,
                wide(value).as_ptr(),
                -1,
                &mut r,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX | align,
            );
        };
        unsafe {
            FillRect(dc, &rect, self.background);
        }
        if row.role == Role::Divider {
            let rule = area(14, 5, 14, 5);
            unsafe {
                SetDCBrushColor(dc, rgb(palette.tile));
                FillRect(dc, &rule, GetStockObject(DC_BRUSH));
            }
        } else {
            let header = row.role == Role::Header;
            let group = row.role == Role::Group;
            let hot = selected && row.enabled;
            if hot || header {
                let bounds = if header {
                    area(6, 5, 6, 2)
                } else {
                    area(6, 1, 6, 1)
                };
                shape::rounded(
                    dc,
                    bounds,
                    px(14),
                    if hot {
                        palette.highlight
                    } else {
                        palette.panel
                    },
                    palette.bg,
                );
            }
            let mark = if row.role == Role::Danger {
                palette.danger
            } else if header || row.checked || hot {
                palette.accent
            } else {
                palette.muted
            };
            let color = if header || row.checked {
                palette.accent
            } else if !row.enabled {
                palette.muted
            } else if row.role == Role::Danger {
                palette.danger
            } else {
                palette.ink
            };
            let mut icon = area(12, 0, 0, 0);
            icon.right = rect.left + px(38);
            let glyph = if row.checked { '\u{e73e}' } else { row.glyph };
            if glyph != ' ' {
                text(&glyph.to_string(), icon, mark, 3, DT_CENTER);
            }
            let right = if row.hint.is_empty() {
                25
            } else if header {
                133
            } else {
                122
            };
            text(
                &row.text,
                area(46, 0, right, 0),
                color,
                if header {
                    1
                } else if group {
                    2
                } else {
                    0
                },
                DT_LEFT,
            );
            if !row.hint.is_empty() {
                text(&row.hint, area(0, 0, 18, 0), palette.muted, 2, DT_RIGHT);
            }
            if !row.children.is_empty() {
                text("\u{e76c}", area(0, 0, 19, 0), mark, 3, DT_RIGHT);
            }
        }
        unsafe {
            RestoreDC(dc, saved);
        }
    }
}

thread_local! {static STYLE:RefCell<Option<Style>>=const {RefCell::new(None)};}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        match msg {
            WM_MEASUREITEM if w == 0 && l != 0 => {
                let data = &mut *(l as *mut MEASUREITEMSTRUCT);
                if data.CtlType == ODT_MENU
                    && STYLE.with_borrow(|slot| {
                        let Some(style) = slot.as_ref() else {
                            return false;
                        };
                        let Some((row, width)) = style.rows.get(data.itemData.wrapping_sub(1))
                        else {
                            return false;
                        };
                        data.itemWidth = px(*width, style.scale) as u32;
                        data.itemHeight = px(row.height(), style.scale) as u32;
                        true
                    })
                {
                    return 1;
                }
            }
            WM_DRAWITEM if w == 0 && l != 0 => {
                let data = &*(l as *const DRAWITEMSTRUCT);
                if data.CtlType == ODT_MENU
                    && STYLE.with_borrow(|slot| {
                        let Some(style) = slot.as_ref() else {
                            return false;
                        };
                        let Some((row, _)) = style.rows.get(data.itemData.wrapping_sub(1)) else {
                            return false;
                        };
                        style.draw(
                            data.hDC,
                            data.rcItem,
                            row,
                            data.itemState & ODS_SELECTED != 0,
                        );
                        true
                    })
                {
                    return 1;
                }
            }
            WM_CLOSE => {
                EndMenu();
                return 0;
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
}

// Native labels remain present alongside the drawing data. The indices
// refer only to this thread's rows, never to pointers from a menu item.
fn create_menu(rows: &[Row], style: &mut Option<Style>, top: bool) -> HMENU {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return menu;
        }
        for (index, row) in rows.iter().enumerate() {
            let child = if row.children.is_empty() {
                null_mut()
            } else {
                create_menu(&row.children, style, false)
            };
            let mut flags = if row.role == Role::Divider {
                MF_SEPARATOR
            } else {
                MF_STRING
            };
            if !row.enabled {
                flags |= MF_GRAYED;
            }
            if row.checked {
                flags |= MF_CHECKED;
            }
            if !child.is_null() {
                flags |= MF_POPUP;
            }
            let id = if child.is_null() {
                row.id
            } else {
                child as usize
            };
            if AppendMenuW(menu, flags, id, row.native_label().as_ptr()) == 0 {
                if !child.is_null() {
                    DestroyMenu(child);
                }
                DestroyMenu(menu);
                return null_mut();
            }
            if let Some(style) = style.as_mut() {
                style.rows.push((row.clone(), if top { 352 } else { 236 }));
                let info = MENUITEMINFOW {
                    cbSize: size_of::<MENUITEMINFOW>() as u32,
                    fMask: MIIM_FTYPE | MIIM_DATA,
                    fType: MFT_OWNERDRAW,
                    dwItemData: style.rows.len(),
                    ..Default::default()
                };
                SetMenuItemInfoW(menu, index as u32, 1, &info);
            }
        }
        if let Some(style) = style {
            let info = MENUINFO {
                cbSize: size_of::<MENUINFO>() as u32,
                fMask: MIM_BACKGROUND | MIM_STYLE,
                hbrBack: style.background,
                dwStyle: MNS_NOCHECK,
                ..Default::default()
            };
            SetMenuInfo(menu, &info);
        }
        menu
    }
}

fn standard_colors() -> bool {
    let mut hc = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let ok =
        unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, (&raw mut hc).cast(), 0) };
    ok == 0 || hc.dwFlags & HCF_HIGHCONTRASTON != 0
}
pub fn show(rows: Vec<Row>, point: POINT, palette: Palette, system_font: bool) -> usize {
    unsafe {
        let module = GetModuleHandleW(null_mut());
        let name = wide("FastestMon-popup");
        RegisterClassW(&WNDCLASSW {
            hInstance: module,
            lpfnWndProc: Some(procedure),
            lpszClassName: name.as_ptr(),
            ..Default::default()
        });
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            name.as_ptr(),
            name.as_ptr(),
            WS_POPUP,
            point.x,
            point.y,
            1,
            1,
            null_mut(),
            null_mut(),
            module,
            null_mut(),
        );
        if window.is_null() {
            return 0;
        }
        let dpi = GetDpiForWindow(window).clamp(96, 768) as i32;
        let mut style = (!standard_colors()).then(|| Style::new(dpi, palette, system_font));
        let menu = create_menu(&rows, &mut style, true);
        let mut id = 0;
        if !menu.is_null() {
            STYLE.replace(style);
            SetForegroundWindow(window);
            id = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RIGHTALIGN,
                point.x,
                point.y,
                0,
                window,
                null_mut(),
            );
            PostMessageW(window, WM_NULL, 0, 0);
            DestroyMenu(menu);
            STYLE.replace(None);
        }
        DestroyWindow(window);
        id as usize
    }
}

#[cfg(test)]
pub fn preview(rows: &[Row], dc: HDC, palette: Palette, dpi: i32) -> (i32, i32) {
    let style = Style::new(dpi, palette, false);
    let width = px(356, dpi);
    let mut y = 0;
    for (i, row) in rows.iter().enumerate() {
        let next = y + px(row.height(), dpi);
        style.draw(
            dc,
            RECT {
                left: 0,
                top: y,
                right: width,
                bottom: next,
            },
            row,
            i == 1,
        );
        y = next;
    }
    (width, y)
}
