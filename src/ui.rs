#[path = "editor.rs"]
pub mod editor;
pub use crate::frame_view::FrameView;
use crate::theme::{Palette, Theme, rgb};
use crate::{config::*, metrics::*};
use std::ptr::null_mut;
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*};
fn accent_name(id: u8) -> &'static str {
    match id {
        1 => crate::locale::tr("Teal", "Бирюза"),
        2 => crate::locale::tr("Amber", "Янтарь"),
        3 => crate::locale::tr("Green", "Зелёный"),
        4 => crate::locale::tr("Neutral", "Нейтр."),
        _ => crate::locale::tr("Violet", "Фиолет"),
    }
}
fn block_order_name(id: u8) -> &'static str {
    match id {
        1 => "CPU·GPU·RAM",
        2 => "RAM·CPU·GPU",
        3 => "GPU·RAM·CPU",
        4 => "CPU·RAM·GPU",
        5 => "RAM·GPU·CPU",
        _ => "GPU·CPU·RAM",
    }
}

enum Graph {
    Time(u32),
    Utilization(u32),
}

pub struct Canvas {
    dc: HDC,
    palette: std::cell::Cell<Palette>,
    bitmap: HBITMAP,
    icons: HFONT,
    old: HGDIOBJ,
    fonts: [[HFONT; 3]; 2],
    custom_font: std::cell::RefCell<(String, Option<[HFONT; 3]>)>,
    system_font: std::cell::Cell<bool>,
    registration: crate::font::Registration,
    extent: (i32, i32),
    mapping: ((i32, i32), (i32, i32)),
}
impl Canvas {
    pub fn new(window: HWND) -> Option<Self> {
        unsafe {
            let screen = GetDC(window);
            let dc = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, 1024, 1400);
            ReleaseDC(window, screen);
            let old = SelectObject(dc, bitmap);
            let registration = crate::font::Registration::load();
            let fonts = [!registration.available(), true].map(|system| {
                let sizes = if system { [14, 15, 23] } else { [15, 16, 25] };
                std::array::from_fn(|style| crate::font::create(sizes[style], style, system))
            });
            SetBkMode(dc, TRANSPARENT as i32);
            let c = Self {
                dc,
                bitmap,
                icons: crate::font::create_named(17, 0, "Segoe MDL2 Assets"),
                old,
                fonts,
                custom_font: std::cell::RefCell::new((String::new(), None)),
                registration,
                system_font: std::cell::Cell::new(false),
                palette: std::cell::Cell::new(Theme::default().palette(0)),
                extent: (1024, 1400),
                mapping: ((1, 1), (1, 1)),
            };
            (!old.is_null() && fonts.iter().flatten().all(|f| !f.is_null())).then_some(c)
        }
    }
    fn select_font(&self, c: &Config) {
        self.system_font.set(c.system_font);
        let family = c.font_family.trim();
        let mut cache = self.custom_font.borrow_mut();
        if cache.0 == family {
            return;
        }
        if let Some(old) = cache.1.take() {
            unsafe {
                for f in old {
                    DeleteObject(f);
                }
            }
        }
        cache.0.clear();
        cache.0.push_str(family);
        if !family.is_empty() {
            let sizes = [14, 15, 23];
            let handles =
                std::array::from_fn(|style| crate::font::create_named(sizes[style], style, family));
            if handles.iter().all(|f| !f.is_null()) {
                cache.1 = Some(handles);
            } else {
                unsafe {
                    for f in handles {
                        if !f.is_null() {
                            DeleteObject(f);
                        }
                    }
                }
            }
        }
    }
    fn active_font(&self, style: usize) -> HFONT {
        if let Some(custom) = &self.custom_font.borrow().1 {
            custom[style % 3]
        } else {
            self.fonts[self.system_font.get() as usize][style % 3]
        }
    }
    // Keep layout and hit testing in logical units. GDI rasterizes glyphs
    // directly into the physical pixel grid, including fractional DPI scales.
    pub fn prepare(&mut self, logical: (i32, i32), physical: (i32, i32)) -> Result<bool, String> {
        if self.mapping == (logical, physical) {
            return Ok(false);
        }
        unsafe {
            if physical.0 > self.extent.0 || physical.1 > self.extent.1 {
                let extent = (physical.0.max(self.extent.0), physical.1.max(self.extent.1));
                let next = CreateCompatibleBitmap(self.dc, extent.0, extent.1);
                if next.is_null() {
                    return Err(crate::locale::tr(
                        "Not enough memory for the panel",
                        "Недостаточно памяти для панели",
                    )
                    .into());
                }
                if SelectObject(self.dc, next).is_null() {
                    DeleteObject(next);
                    return Err(crate::locale::tr(
                        "Could not select the panel buffer",
                        "Не удалось выбрать буфер панели",
                    )
                    .into());
                }
                DeleteObject(self.bitmap);
                self.bitmap = next;
                self.extent = extent;
            }
            if SetMapMode(self.dc, MM_ANISOTROPIC) == 0
                || SetWindowExtEx(self.dc, logical.0, logical.1, null_mut()) == 0
                || SetViewportExtEx(self.dc, physical.0, physical.1, null_mut()) == 0
            {
                return Err(crate::locale::tr(
                    "Could not set the panel scale",
                    "Не удалось установить масштаб панели",
                )
                .into());
            }
        }
        self.mapping = (logical, physical);
        Ok(true)
    }
    pub fn blit(&self, window: HWND, (x, y): (i32, i32)) -> bool {
        unsafe {
            let screen = GetDC(window);
            let saved = SaveDC(self.dc);
            let ok = saved != 0
                && SetMapMode(self.dc, MM_TEXT) != 0
                && BitBlt(screen, 0, 0, x, y, self.dc, 0, 0, SRCCOPY) != 0;
            if saved != 0 {
                RestoreDC(self.dc, saved);
            }
            ReleaseDC(window, screen);
            ok
        }
    }
    fn rect(&self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        unsafe {
            let b = GetStockObject(DC_BRUSH);
            SetDCBrushColor(self.dc, rgb(color));
            FillRect(
                self.dc,
                &RECT {
                    left: x,
                    top: y,
                    right: x + w,
                    bottom: y + h,
                },
                b,
            );
        }
    }
    fn text(&self, x: i32, y: i32, width: i32, s: &str, c: u32, style: usize) {
        unsafe {
            let old = SelectObject(self.dc, self.active_font(style));
            SetTextColor(self.dc, rgb(c));
            let mut r = RECT {
                left: x,
                top: y,
                right: x + width,
                bottom: y + if style % 3 == 2 { 32 } else { 22 },
            };
            DrawTextW(
                self.dc,
                wide(s).as_ptr(),
                -1,
                &mut r,
                DT_VCENTER
                    | DT_SINGLELINE
                    | DT_NOPREFIX
                    | DT_END_ELLIPSIS
                    | match style / 3 {
                        1 => DT_RIGHT,
                        2 => DT_CENTER,
                        _ => 0,
                    },
            );
            SelectObject(self.dc, old);
        }
    }
    fn pill(&self, x: i32, y: i32, w: i32, h: i32, d: i32, color: u32) {
        let colors = self.palette.get();
        let rect = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        crate::shape::rounded(
            self.dc,
            rect,
            d,
            color,
            if color == colors.bg {
                colors.tile
            } else {
                colors.bg
            },
        );
    }
    fn switch(&self, x: i32, y: i32, on: bool, accent: u32) {
        self.switch_on(x, y, on, accent, self.palette.get().bg);
    }
    fn switch_on(&self, x: i32, y: i32, on: bool, accent: u32, surface: u32) {
        let colors = self.palette.get();
        let track = if on { accent } else { colors.off };
        self.round_box((x, y, 36, 20), 20, track, surface);
        let left = x + if on { 19 } else { 3 };
        let thumb = RECT {
            left,
            top: y + 3,
            right: left + 14,
            bottom: y + 17,
        };
        crate::shape::rounded(
            self.dc,
            thumb,
            14,
            if on { colors.bg } else { colors.ink },
            track,
        );
    }
    #[cfg(test)]
    fn settings(
        &self,
        c: &Config,
        advanced: bool,
        package: &str,
        keys: &[String],
        applied: bool,
        error: &str,
    ) -> (i32, i32) {
        let mut editor = editor::Editor::default();
        editor.advanced = advanced;
        self.panel(
            c,
            &editor::Panel {
                shell: editor::Shell {
                    width: 976,
                    nav: 0,
                    left: 0,
                    preview: 336,
                },
                editor: &editor,
                package,
                keys,
                applied,
                dirty: false,
                error,
                feed: None,
                updating: false,
            },
        )
    }

    fn controls(&self, c: &Config, advanced: bool, package_status: &str, error: &str) {
        let colors = self.palette.get();
        let accent = colors.accent;
        if c.general && c.alerts_page {
            self.alerts_settings(c, error);
        } else if c.general {
            for (x, w, label, selected) in [
                (
                    20,
                    186,
                    crate::locale::tr("Language", "Язык"),
                    c.language.name(),
                ),
                (214, 180, crate::locale::tr("Theme", "Тема"), c.theme.name()),
            ] {
                self.pill(x, 59, w, 34, 10, colors.tile);
                self.text(x + 10, 65, 78, label, colors.muted, 0);
                self.text(x + 82, 65, w - 91, &format!("{selected}  ›"), accent, 4);
            }
            self.pill(402, 59, 218, 34, 10, colors.tile);
            self.text(
                412,
                65,
                54,
                crate::locale::tr("Font", "Шрифт"),
                colors.muted,
                0,
            );
            let face = if !c.font_family.trim().is_empty() {
                format!("{}  ›", c.font_family.trim())
            } else if !self.registration.available() || c.system_font {
                "Segoe UI  ›".to_owned()
            } else {
                "IBM Plex Sans  ›".to_owned()
            };
            self.text(468, 65, 140, &face, accent, 4);
            let hide_key = crate::hotkeys::requested(c, 1).label();
            let toggle = |on| {
                if on {
                    crate::locale::tr("On", "Включено")
                } else {
                    crate::locale::tr("Off", "Выключено")
                }
            };
            for (i, (title, value, note)) in [
                (
                    crate::locale::tr("Show overlay", "Показывать оверлей"),
                    if c.everywhere {
                        crate::locale::tr("All apps", "Во всех окнах")
                    } else {
                        crate::locale::tr("Games only", "Только в играх")
                    },
                    crate::locale::tr(
                        "Open an app and right-click the tray icon to set a rule for it.",
                        "Для отдельной программы откройте её и нажмите ПКМ по значку в трее.",
                    ),
                ),
                (
                    crate::locale::tr("Toggle overlay", "Скрыть или вернуть"),
                    hide_key.as_str(),
                    crate::locale::tr(
                        "This key works across all apps.",
                        "Выбранная клавиша будет действовать во всех приложениях.",
                    ),
                ),
                (
                    crate::locale::tr("Start at sign-in", "Запускать при входе в Windows"),
                    toggle(c.startup),
                    crate::locale::tr(
                        "Uses the sign-in task if configured, otherwise a startup shortcut.",
                        "Используется настроенное задание Windows или ярлык автозагрузки.",
                    ),
                ),
                (
                    crate::locale::tr(
                        "Administrator access",
                        "Права администратора",
                    ),
                    toggle(c.elevate),
                    crate::locale::tr(
                        "Manual launch asks for UAC. A configured sign-in task runs without a prompt.",
                        "При ручном запуске — запрос UAC. Через настроенное задание — без запроса.",
                    ),
                ),
            ]
            .iter()
            .enumerate()
            {
                let y = 100 + 98 * i as i32;
                self.pill(20, y, 600, 88, 12, colors.tile);
                self.text(36, y + 14, 368, title, colors.ink, 1);
                self.pill(414, y + 8, 192, 34, 9, colors.bg);
                self.text(428, y + 14, 160, value, accent, 1);
                self.text(36, y + 51, 568, note, colors.muted, 0);
            }
            let warn = if c.temp_warn_c == 0 {
                crate::locale::tr("Alert off", "Порог: Выкл").into()
            } else {
                crate::local_format!("Alert ≥ {} °C", "Порог: ≥ {} °C", c.temp_warn_c)
            };
            for (x, title, col) in [
                (
                    20,
                    crate::local_format!("Accent · {}", "Акцент: {}", accent_name(c.accent)),
                    accent,
                ),
                (
                    223,
                    warn,
                    if c.temp_warn_c > 0 {
                        colors.danger
                    } else {
                        colors.ink
                    },
                ),
                (
                    426,
                    crate::local_format!(
                        "Order · {}",
                        "Блоки: {}",
                        block_order_name(c.block_order)
                    ),
                    colors.ink,
                ),
            ] {
                self.pill(x, 494, 194, 32, 12, colors.tile);
                self.text(x + 10, 499, 160, &title, col, 0);
                self.text(x + 174, 499, 14, "›", accent, 1);
            }
            let _ = package_status;
            self.text(
                20,
                534,
                196,
                &crate::local_format!(
                    "Rules: {} · {}",
                    "Правил: {} · {}",
                    c.rules.len(),
                    if unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() } != 0 {
                        crate::locale::tr("Admin", "Админ")
                    } else {
                        crate::locale::tr("Std", "Обыч.")
                    }
                ),
                colors.muted,
                0,
            );
            let alerts_label = if c.alerts.enabled {
                crate::locale::tr("Alerts · On", "Уведомл.: Вкл")
            } else {
                crate::locale::tr("Alerts · Off", "Уведомл.: Выкл")
            };
            self.pill(223, 531, 194, 28, 10, colors.tile);
            self.text(
                233,
                534,
                160,
                alerts_label,
                if c.alerts.enabled {
                    accent
                } else {
                    colors.muted
                },
                0,
            );
            self.text(397, 534, 14, "›", accent, 1);
            let limit = if c.fps_limit == 0 {
                crate::locale::tr("FPS limit · Off", "Лимит FPS: Выкл").to_owned()
            } else {
                crate::local_format!("FPS limit · {}", "Лимит: {} FPS", c.fps_limit)
            };
            self.pill(426, 531, 194, 28, 10, colors.tile);
            self.text(
                436,
                534,
                160,
                &limit,
                if c.fps_limit > 0 { accent } else { colors.ink },
                0,
            );
            self.text(600, 534, 14, "›", accent, 1);
            self.text(
                20,
                560,
                600,
                if error.is_empty() {
                    crate::locale::tr(
                        "Select a row to change its value. Click Apply to save.",
                        "Нажмите на строку для выбора. Сохраните изменения кнопкой «Применить».",
                    )
                } else {
                    error
                },
                if error.is_empty() {
                    colors.muted
                } else {
                    colors.warning
                },
                0,
            );
        } else {
            for (i, name) in modes().iter().enumerate() {
                let x = 20 + i as i32 * 204;
                let selected = c.current == i;
                self.pill(
                    x,
                    58,
                    192,
                    36,
                    14,
                    if selected { accent } else { colors.tile },
                );
                self.text(
                    x + 8,
                    65,
                    176,
                    name,
                    if selected { colors.bg } else { colors.ink },
                    7,
                );
            }
            let p = &c.layouts[c.current];
            if c.sensor_page {
                self.sensor_settings(c, package_status, error);
            } else if advanced {
                for (i, (label, value)) in options(p, c.current == 2).into_iter().enumerate() {
                    let x = 20 + (i / 8) as i32 * 310;
                    let y = 110 + (i % 8) as i32 * 44;
                    self.text(x, y + 5, 184, label, colors.ink, 0);
                    self.pill(x + 184, y, 106, 32, 12, colors.tile);
                    self.text(
                        x + 193,
                        y + 5,
                        84,
                        &value,
                        if value == crate::locale::tr("Off", "Выкл") {
                            colors.muted
                        } else {
                            accent
                        },
                        0,
                    );
                    self.text(x + 274, y + 5, 14, "›", accent, 1);
                }
            } else {
                for (x, y, h) in [
                    (12, 101, 139),
                    (322, 101, 195),
                    (12, 244, 143),
                    (322, 300, 87),
                ] {
                    self.round_box((x, y, 306, h), 12, colors.panel, colors.bg);
                }
                for (x, y, title, col) in [
                    (20, 104, crate::locale::tr("FRAMES", "КАДРЫ"), accent),
                    (
                        20,
                        247,
                        crate::locale::tr("GRAPHICS", "ВИДЕОКАРТА"),
                        colors.gpu,
                    ),
                    (
                        330,
                        104,
                        crate::locale::tr("PROCESSOR", "ПРОЦЕССОР"),
                        accent,
                    ),
                    (
                        330,
                        303,
                        crate::locale::tr("MEMORY", "ПАМЯТЬ"),
                        colors.memory,
                    ),
                ] {
                    self.rect(x + 2, y + 5, 3, 13, col);
                    self.text(x + 13, y, 185, title, col, 1);
                }
                for (id, (x, y)) in CONTROLS.iter().copied().enumerate() {
                    let (name, active) = match id {
                        14 => ("AVG FPS", p.lows && !p.extra.hide_avg),
                        15 => (crate::locale::tr("GPU sensors", "Датчики GPU"), p.sensors),
                        _ => (features()[id], p.enabled[id]),
                    };
                    self.text(
                        x,
                        y,
                        if matches!(id, 0 | 2 | 4 | 5) {
                            145
                        } else {
                            244
                        },
                        name,
                        if active { colors.ink } else { colors.muted },
                        0,
                    );
                    if matches!(id, 0 | 2 | 4 | 5) {
                        let value = if id == 0 {
                            crate::local_format!("{} ms", "{} мс", p.readout_ms)
                        } else if id == 5 {
                            if p.extra.show_compositors {
                                "+ DWM".to_owned()
                            } else {
                                crate::locale::tr("Apps", "Без ОС").to_owned()
                            }
                        } else if id == 4 {
                            if p.extra.gpu_memory_breakdown.unwrap_or(c.current != 1) {
                                crate::locale::tr("+ RAM", "+ ОЗУ").to_owned()
                            } else {
                                "VRAM".to_owned()
                            }
                        } else {
                            crate::local_format!("{} s", "{} с", p.graph_seconds)
                        };
                        self.round_box((x + 150, y, 92, 22), 8, colors.tile, colors.panel);
                        self.text(x + 158, y, 64, &value, accent, 0);
                        self.text(x + 224, y, 14, "›", accent, 1);
                    }
                    self.switch_on(x + 253, y + 1, active, accent, colors.panel);
                }
                self.rect(20, 394, 600, 1, colors.tile);
                let position = match (p.right, p.bottom) {
                    (false, false) => crate::locale::tr("Top left", "Сверху слева"),
                    (true, false) => crate::locale::tr("Top right", "Сверху справа"),
                    (true, true) => crate::locale::tr("Bottom right", "Снизу справа"),
                    (false, true) => crate::locale::tr("Bottom left", "Снизу слева"),
                };
                for (i, (name, value)) in [
                    (
                        crate::locale::tr("List rows", "Строк в списке"),
                        format!("{}", p.rows),
                    ),
                    (
                        crate::locale::tr("Scale", "Масштаб"),
                        format!("{}%", p.scale),
                    ),
                    (
                        crate::locale::tr("Opacity", "Непрозрачность"),
                        format!("{}%", p.opacity),
                    ),
                    (
                        crate::locale::tr("Position", "Положение"),
                        position.to_string(),
                    ),
                ]
                .iter()
                .enumerate()
                {
                    let x = 20 + i as i32 * 152;
                    self.text(x, 403, 144, name, colors.muted, 0);
                    self.pill(x, 430, 144, 32, 12, colors.tile);
                    if i < 3 {
                        self.text(x + 12, 435, 18, "−", accent, 1);
                        self.text(x + 119, 435, 18, "+", accent, 1);
                        self.text(x + 32, 435, 80, value, colors.ink, 7);
                    } else {
                        self.text(x + 5, 435, 134, value, colors.ink, 7);
                    }
                }
            }
            if advanced && !c.sensor_page {
                let gpu = if p.extra.gpu.is_empty() {
                    crate::locale::tr("Auto", "Авто")
                } else {
                    &p.extra.gpu
                };
                let mon = if p.extra.monitor == 0 {
                    crate::locale::tr("Display · Auto", "Монитор: Авто").into()
                } else {
                    crate::local_format!("Display · #{}", "Монитор: #{}", p.extra.monitor)
                };
                self.text(
                    20,
                    468,
                    160,
                    crate::locale::tr("Graphics card", "Видеокарта"),
                    colors.gpu,
                    0,
                );
                self.pill(184, 463, 272, 32, 12, colors.tile);
                self.text(196, 468, 238, gpu, colors.ink, 0);
                self.text(436, 468, 16, "›", accent, 1);
                self.pill(464, 463, 156, 32, 12, colors.tile);
                self.text(
                    474,
                    468,
                    124,
                    &mon,
                    if p.extra.monitor > 0 {
                        accent
                    } else {
                        colors.ink
                    },
                    0,
                );
                self.text(600, 468, 16, "›", accent, 1);
                self.text(
                    20,
                    510,
                    160,
                    crate::locale::tr("GPU source", "Источник GPU"),
                    colors.gpu,
                    0,
                );
                for (i, title) in [
                    crate::locale::tr("Auto", "Авто"),
                    "WDDM",
                    "IGCL",
                    "NVML",
                    "ADL",
                ]
                .iter()
                .enumerate()
                {
                    let x = 184 + 88 * i as i32;
                    let selected = p.extra.driver as usize == i;
                    self.pill(
                        x,
                        505,
                        84,
                        32,
                        10,
                        if selected { accent } else { colors.tile },
                    );
                    self.text(
                        x + 4,
                        510,
                        76,
                        title,
                        if selected { colors.bg } else { colors.ink },
                        0,
                    );
                }
            }
            if !advanced && !c.sensor_page {
                for (i, (label, on)) in [
                    ("1% Low", p.lows && !p.extra.hide_one),
                    (
                        crate::locale::tr("0.1% Low", "0,1% Low"),
                        p.lows && !p.extra.hide_tenth,
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let x = 20 + 204 * i as i32;
                    self.pill(x, 478, 192, 52, 14, colors.panel);
                    self.text(
                        x + 14,
                        493,
                        124,
                        label,
                        if on { colors.ink } else { colors.muted },
                        1,
                    );
                    self.switch_on(x + 142, 494, on, accent, colors.panel);
                }
                let fg = match p.extra.frame_generation {
                    0 => crate::locale::tr("Auto", "Авто").to_owned(),
                    1 => crate::locale::tr("Off", "Выкл").to_owned(),
                    n if n < 0 => format!("÷{}", n.unsigned_abs()),
                    n => format!("×{n}"),
                };
                self.pill(428, 478, 192, 52, 14, colors.panel);
                self.text(442, 493, 58, "FG", colors.ink, 1);
                self.round_box((505, 488, 101, 32), 10, colors.tile, colors.panel);
                self.text(505, 493, 101, &format!("{fg}  ›"), accent, 7);
            }
            if advanced && !c.sensor_page {
                self.pill(426, 548, 194, 32, 12, colors.tile);
                self.text(
                    438,
                    553,
                    176,
                    if p.extra.ram_speed {
                        crate::locale::tr("RAM speed    On", "Скорость RAM    Вкл")
                    } else {
                        crate::locale::tr("RAM speed    Off", "Скорость RAM    Выкл")
                    },
                    if p.extra.ram_speed {
                        accent
                    } else {
                        colors.muted
                    },
                    0,
                );
            }
            if c.sensor_page {
                // The sensor page has its own status field.
            } else if advanced && error.is_empty() {
                let active = p.extra.cpu_sensors.unwrap_or(c.current != 1);
                let status = if !p.enabled[6] {
                    crate::locale::tr("CPU section off", "блок CPU выключен")
                } else if !active {
                    crate::locale::tr("off", "выкл")
                } else {
                    match package_status {
                        "ok" => crate::locale::tr("ready", "работает"),
                        "missing" => crate::locale::tr("not installed", "не установлен"),
                        "disabled" => {
                            crate::locale::tr("disabled at launch", "отключено при запуске")
                        }
                        "access_denied" => {
                            crate::locale::tr("admin access required", "нужны права администратора")
                        }
                        "unsupported" => crate::locale::tr("unsupported CPU", "нет поддержки CPU"),
                        "partial" => crate::locale::tr("partial data", "не все данные"),
                        "no_data" => crate::locale::tr("unavailable", "нет данных"),
                        "" => {
                            crate::locale::tr("checked after applying", "проверка после применения")
                        }
                        _ => crate::locale::tr("driver error", "ошибка драйвера"),
                    }
                };
                self.pill(20, 548, 394, 32, 12, colors.tile);
                self.text(
                    32,
                    553,
                    370,
                    &format!("CPU   ·   PawnIO   ·   {status}"),
                    if active && p.enabled[6] {
                        accent
                    } else {
                        colors.muted
                    },
                    0,
                );
            } else {
                if !advanced {
                    self.pill(436, 550, 184, 31, 8, colors.tile);
                    self.text(
                        436,
                        555,
                        184,
                        crate::locale::tr("Layout editor ›", "Конструктор ›"),
                        accent,
                        7,
                    );
                }
                self.text(
                    20,
                    554,
                    410,
                    if !error.is_empty() {
                        error
                    } else if let Some(app) = c.editing_app.as_ref() {
                        std::path::Path::new(app)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or(app)
                    } else if !advanced && c.layouts[c.current].extra.frame_generation != 1 {
                        crate::locale::tr(
                            "FG shows total FPS (game FPS).",
                            "FG показывает общий FPS и в скобках FPS игры.",
                        )
                    } else {
                        crate::locale::tr(
                            "Select a time value to adjust the interval.",
                            "Нажмите на интервал, чтобы изменить его.",
                        )
                    },
                    if error.is_empty() {
                        colors.muted
                    } else {
                        colors.warning
                    },
                    0,
                );
            }
        }
    }

    fn footer(&self, applied: bool, dirty: bool) {
        let colors = self.palette.get();
        let accent = colors.accent;
        for (i, label) in [
            if dirty {
                crate::locale::tr("Save and close", "Сохранить и закрыть")
            } else {
                crate::locale::tr("To tray", "В трей")
            },
            crate::locale::tr("Cancel", "Отмена"),
            if applied {
                crate::locale::tr("Applied", "Применено")
            } else {
                crate::locale::tr("Apply", "Применить")
            },
        ]
        .iter()
        .enumerate()
        {
            let x = 20 + i as i32 * 204;
            self.pill(
                x,
                590,
                192,
                36,
                14,
                if i == 2 { accent } else { colors.tile },
            );
            self.text(
                x + 8,
                597,
                176,
                label,
                if i == 2 { colors.bg } else { colors.ink },
                7,
            );
        }
    }

    fn resize_grip(&self) -> (i32, i32) {
        self.grip(MENU.0);
        MENU
    }

    fn grip(&self, width: i32) {
        let color = self.palette.get().muted;
        for row in 0..3 {
            for col in 0..=row {
                self.rect(width - 8 - col * 4, MENU.1 - 16 + row * 4, 2, 2, color);
            }
        }
    }

    /// A dedicated page keeps hardware switches independent of layout controls.
    fn sensor_settings(&self, c: &Config, package_status: &str, error: &str) {
        let colors = self.palette.get();
        let p = &c.layouts[c.current];
        let f = &p.extra.sensor_fields;
        if c.edit_blocks {
            self.block_editor(c, error);
            return;
        }
        if c.edit_rows {
            let labels = sensor_options(f);
            for (pos, &id) in f.order.iter().enumerate() {
                let y = 108 + pos as i32 * 32;
                let (label, on) = labels[id];
                let gpu = pos < 10;
                self.text(
                    26,
                    y + 2,
                    48,
                    if gpu { "GPU" } else { "CPU" },
                    if gpu { colors.gpu } else { colors.accent },
                    1,
                );
                self.text(
                    78,
                    y + 2,
                    208,
                    label,
                    if on { colors.ink } else { colors.muted },
                    0,
                );
                let selectable = SensorFields::WDDM_IDS.contains(&id) && p.extra.driver != 1;
                let forced = gpu && f.wddm[id];
                let source = if !gpu {
                    "PawnIO"
                } else if p.extra.driver == 1 && !SensorFields::WDDM_IDS.contains(&id) {
                    "—"
                } else if forced {
                    "WDDM"
                } else {
                    [
                        crate::locale::tr("Auto", "Авто"),
                        "WDDM",
                        "IGCL",
                        "NVML",
                        "ADL",
                    ][p.extra.driver as usize]
                };
                if selectable {
                    self.pill(294, y, 114, 25, 6, colors.tile);
                }
                self.text(
                    294,
                    y + 2,
                    114,
                    source,
                    if selectable {
                        colors.accent
                    } else {
                        colors.muted
                    },
                    7,
                );
                for (x, arrow, active) in [
                    (422, "↑", pos != 0 && pos != 10),
                    (470, "↓", pos != 9 && pos != 12),
                ] {
                    if active {
                        self.pill(x, y, 40, 25, 6, colors.tile);
                        self.text(x, y + 1, 40, arrow, colors.ink, 7);
                    }
                }
                self.switch(564, y + 2, on, colors.accent);
            }
            self.pill(20, 525, 182, 34, 8, colors.tile);
            self.text(
                20,
                531,
                182,
                crate::locale::tr("‹ Sensors", "‹ Датчики"),
                colors.accent,
                7,
            );
            self.pill(430, 525, 182, 34, 8, colors.tile);
            self.text(
                430,
                531,
                182,
                crate::locale::tr("Reset layout", "Сброс порядка"),
                colors.accent,
                7,
            );
            self.text(
                20,
                564,
                600,
                if error.is_empty() {
                    crate::locale::tr(
                        "Source affects the overlay only. WDDM power is a percentage.",
                        "Источник только для оверлея. Мощность WDDM в процентах.",
                    )
                } else {
                    error
                },
                colors.muted,
                0,
            );
            return;
        }
        for (x, w, title, on, color) in [
            (
                20,
                290,
                crate::locale::tr("GPU telemetry", "Датчики GPU"),
                p.sensors,
                colors.gpu,
            ),
            (
                330,
                290,
                crate::locale::tr("CPU package", "Датчики CPU"),
                p.enabled[6] && p.extra.cpu_sensors.unwrap_or(c.current != 1),
                colors.accent,
            ),
        ] {
            self.round_box((x, 106, w, 40), 10, colors.panel, colors.bg);
            self.text(x + 12, 115, w - 68, title, color, 1);
            self.switch(x + w - 48, 116, on, colors.accent);
        }
        for (index, (label, on)) in sensor_options(f).into_iter().enumerate() {
            let (x, y) = sensor_position(index);
            let enabled = if index < 10 {
                p.sensors
            } else {
                p.enabled[6] && p.extra.cpu_sensors.unwrap_or(c.current != 1)
            };
            self.text(
                x + 8,
                y + 1,
                222,
                label,
                if on && enabled {
                    colors.ink
                } else {
                    colors.muted
                },
                0,
            );
            self.switch(x + 244, y, on, colors.accent);
            self.rect(x + 8, y + 25, 270, 1, colors.tile);
        }
        let status = if !p.enabled[6]
            || !p.extra.cpu_sensors.unwrap_or(c.current != 1)
            || !f.cpu_requested()
        {
            crate::locale::tr("CPU package disabled", "Датчики CPU отключены")
        } else {
            match package_status {
                "ok" => "PawnIO · OK",
                "missing" => crate::locale::tr("PawnIO not installed", "PawnIO не установлен"),
                "access_denied" => {
                    crate::locale::tr("Administrator access needed", "Нужны права администратора")
                }
                "unsupported" => crate::locale::tr("CPU not supported", "CPU не поддерживается"),
                _ => crate::locale::tr("Checked while monitoring", "Проверка при мониторинге"),
            }
        };
        self.text(338, 250, 272, status, colors.muted, 0);
        self.text(
            338,
            280,
            272,
            crate::locale::tr("OVERLAY STYLE", "ОФОРМЛЕНИЕ ОВЕРЛЕЯ"),
            colors.accent,
            1,
        );
        let width = if p.extra.overlay_width == 0 {
            crate::locale::tr("Auto", "Авто").to_owned()
        } else {
            format!("{} px", p.extra.overlay_width)
        };
        self.text(
            338,
            314,
            148,
            crate::locale::tr("Minimum width", "Мин. ширина"),
            colors.ink,
            0,
        );
        self.pill(496, 310, 112, 30, 8, colors.tile);
        self.text(500, 314, 104, &width, colors.accent, 7);
        for (index, title) in ["FPS", "GPU", "CPU", crate::locale::tr("RAM", "ОЗУ")]
            .iter()
            .enumerate()
        {
            let y = 350 + index as i32 * 42;
            let shade = p.extra.section_colors[index];
            let base = match index {
                1 => colors.gpu,
                3 => colors.memory,
                _ => colors.accent,
            };
            let swatch = section_color(c, shade, base);
            self.text(338, y + 5, 92, title, colors.ink, 1);
            self.pill(430, y, 178, 32, 8, colors.tile);
            self.pill(440, y + 7, 18, 18, 5, swatch);
            self.text(
                468,
                y + 5,
                128,
                if shade == 0 {
                    crate::locale::tr("Theme", "Тема")
                } else {
                    accent_name(shade - 1)
                },
                colors.ink,
                0,
            );
        }
        self.text(
            28,
            474,
            264,
            crate::locale::tr("LATENCY · SDK", "ЗАДЕРЖКА · SDK"),
            colors.accent,
            1,
        );
        for (index, (label, on)) in [
            (
                crate::locale::tr("Frame to display", "Кадр → экран"),
                p.extra.display_latency,
            ),
            (
                crate::locale::tr("Input to display", "Ввод → экран"),
                p.extra.input_latency,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 500 + index as i32 * 27;
            self.text(
                28,
                y,
                218,
                label,
                if on { colors.ink } else { colors.muted },
                0,
            );
            self.switch(264, y, on, colors.accent);
        }
        self.pill(330, 516, 280, 32, 8, colors.tile);
        self.text(
            330,
            521,
            280,
            crate::locale::tr("Order and sources ›", "Порядок и источники ›"),
            colors.accent,
            7,
        );
        self.pill(330, 554, 280, 30, 8, colors.tile);
        self.text(
            330,
            558,
            280,
            crate::locale::tr("Layout editor ›", "Конструктор блоков ›"),
            colors.accent,
            7,
        );
        self.text(20, 558, 300, error, colors.warning, 0);
    }

    fn block_editor(&self, c: &Config, error: &str) {
        let colors = self.palette.get();
        let p = &c.layouts[c.current];
        let e = p.enabled;
        let tr = crate::locale::tr;
        self.text(
            26,
            106,
            580,
            tr(
                "Drag the rows or use the arrows",
                "Перетащите блоки мышью или используйте стрелки",
            ),
            colors.ink,
            1,
        );
        for (i, block) in p.extra.block_layout(c.block_order).into_iter().enumerate() {
            let y = BLOCK_TOP + i as i32 * BLOCK_STEP;
            let (label, shade, enabled) = match block {
                Block::Graph => (
                    tr("Frame time", "График времени кадра"),
                    colors.accent,
                    e[2],
                ),
                Block::Gpu => (
                    "GPU",
                    colors.gpu,
                    e[3] || p.sensors && p.extra.sensor_fields.gpu_requested(),
                ),
                Block::Vram => ("VRAM", colors.gpu, e[4]),
                Block::VideoApps => (tr("VRAM by process", "VRAM по процессам"), colors.gpu, e[5]),
                Block::Cpu => ("CPU", colors.accent, e[6] || e[7..12].contains(&true)),
                Block::Ram => ("RAM", colors.memory, e[12] || p.extra.ram_speed),
                Block::RamApps => (
                    tr("RAM by process", "ОЗУ по процессам"),
                    colors.memory,
                    e[13],
                ),
            };
            let active = c.dragging == Some(i);
            let bg = if active {
                colors.highlight
            } else {
                colors.panel
            };
            self.round_box((20, y, 600, 45), 9, bg, colors.bg);
            for j in 0..3 {
                self.rect(
                    36,
                    y + 17 + j * 5,
                    17,
                    2,
                    if active { shade } else { colors.muted },
                );
            }
            self.text(
                72,
                y + 11,
                255,
                label,
                if enabled { shade } else { colors.muted },
                1,
            );
            let status = if !enabled {
                tr("Off", "Отключено")
            } else if c.current == 1
                && matches!(block, Block::Gpu | Block::Vram | Block::Ram | Block::Cpu)
            {
                tr("Strip header fixed", "Шапка закреплена")
            } else {
                ""
            };
            self.text(326, y + 11, 162, status, colors.muted, 3);
            for (x, label, show) in [(502, "↑", i > 0), (558, "↓", i < 6)] {
                if show {
                    self.round_box((x, y + 6, 46, 33), 7, colors.tile, bg);
                    self.text(x, y + 11, 46, label, colors.ink, 7);
                }
            }
        }
        self.pill(20, 516, 188, 36, 8, colors.tile);
        self.text(20, 523, 188, tr("‹ Sensors", "‹ Датчики"), colors.accent, 7);
        self.pill(354, 516, 266, 36, 8, colors.tile);
        self.text(
            354,
            523,
            266,
            tr("Use global order", "Вернуть общий порядок"),
            colors.accent,
            7,
        );
        let hint = if !error.is_empty() {
            error
        } else if p.extra.blocks.is_some() {
            tr(
                "Custom order for this profile. Apply to save.",
                "Свой порядок для профиля. Нажмите «Применить».",
            )
        } else {
            tr(
                "Following the preset from General.",
                "Используется порядок из общих настроек.",
            )
        };
        self.text(
            26,
            560,
            590,
            hint,
            if error.is_empty() {
                colors.muted
            } else {
                colors.warning
            },
            0,
        );
    }

    fn alerts_settings(&self, c: &Config, error: &str) {
        let colors = self.palette.get();
        let accent = colors.accent;
        let a = &c.alerts;

        self.pill(20, 58, 102, 32, 10, colors.tile);
        self.text(
            26,
            63,
            90,
            crate::locale::tr("‹ Back", "‹ Назад"),
            accent,
            7,
        );
        self.text(
            132,
            63,
            240,
            crate::locale::tr("System alerts", "Системные уведомления"),
            colors.ink,
            1,
        );
        self.pill(380, 58, 112, 32, 10, colors.tile);
        self.text(
            386,
            63,
            100,
            if a.enabled {
                crate::locale::tr("Enabled", "Включены")
            } else {
                crate::locale::tr("Disabled", "Отключены")
            },
            if a.enabled { accent } else { colors.muted },
            7,
        );
        self.pill(500, 58, 120, 32, 10, colors.tile);
        self.text(
            508,
            63,
            88,
            &crate::local_format!("Every {} m", "Раз в {} м", a.repeat_min),
            colors.ink,
            0,
        );
        self.text(600, 63, 14, "›", accent, 1);

        let cards = [
            (
                crate::locale::tr("Overheating", "Перегрев"),
                a.overheat,
                crate::locale::tr(
                    "Alerts after 3 samples above limit. Tray icon turns red on severe heat.",
                    "Сигнал после 3 тактов выше порога. Красный значок при сильном перегреве.",
                ),
            ),
            (
                crate::locale::tr("Thermal throttling", "Тепловой троттлинг"),
                a.throttling,
                crate::locale::tr(
                    "Notifies on CPU THROT and GPU THM/HW caps. Ignores routine power limit.",
                    "CPU THROT и GPU THM/HW. Обычный лимит мощности пропускается.",
                ),
            ),
            (
                crate::locale::tr("VRAM & RAM pressure", "Нехватка VRAM и ОЗУ"),
                a.memory,
                crate::locale::tr(
                    "Warns on high memory use or VRAM budget overrun; highlights values.",
                    "При высокой загрузке памяти или превышении бюджета VRAM.",
                ),
            ),
            (
                crate::locale::tr("Battery & power drain", "Батарея и разряд от сети"),
                a.battery,
                crate::locale::tr(
                    "Alerts on low charge, critical ≤ 7%, and discharge above 1 W on AC.",
                    "Низкий заряд, критический ≤ 7% и разряд свыше 1 Вт от сети.",
                ),
            ),
        ];

        for (i, (title, on, note)) in cards.iter().enumerate() {
            let y = 104 + i as i32 * 102;
            self.pill(20, y, 600, 90, 12, colors.tile);
            self.text(
                36,
                y + 14,
                if i == 0 { 248 } else { 336 },
                title,
                if a.enabled && *on {
                    colors.ink
                } else {
                    colors.muted
                },
                1,
            );
            self.switch(564, y + 15, *on, accent);
            if i == 0 {
                self.pill(294, y + 10, 124, 30, 9, colors.bg);
                self.text(
                    304,
                    y + 14,
                    92,
                    &format!("GPU ≥ {}°", a.gpu_temp_c),
                    accent,
                    0,
                );
                self.text(400, y + 14, 14, "›", accent, 1);

                self.pill(426, y + 10, 124, 30, 9, colors.bg);
                self.text(
                    436,
                    y + 14,
                    92,
                    &format!("CPU ≥ {}°", a.cpu_temp_c),
                    accent,
                    0,
                );
                self.text(532, y + 14, 14, "›", accent, 1);
            } else if i == 2 {
                self.pill(382, y + 10, 168, 30, 9, colors.bg);
                self.text(
                    394,
                    y + 14,
                    134,
                    &crate::local_format!("Limit ≥ {}%", "Порог ≥ {}%", a.memory_pct),
                    accent,
                    0,
                );
                self.text(532, y + 14, 14, "›", accent, 1);
            } else if i == 3 {
                self.pill(382, y + 10, 168, 30, 9, colors.bg);
                self.text(
                    394,
                    y + 14,
                    134,
                    &crate::local_format!("Low ≤ {}%", "Заряд ≤ {}%", a.battery_pct),
                    accent,
                    0,
                );
                self.text(532, y + 14, 14, "›", accent, 1);
            }
            self.text(36, y + 51, 568, note, colors.muted, 0);
        }

        self.text(
            20,
            516,
            600,
            crate::locale::tr(
                "Tray alerts wait 3 samples to avoid spikes and repeat only after the cooldown.",
                "Сигналы ждут 3 такта от скачков и повторяются не чаще выбранного интервала.",
            ),
            colors.muted,
            0,
        );
        self.text(
            20,
            560,
            600,
            if error.is_empty() {
                crate::locale::tr(
                    "Click a threshold to cycle it or a card to toggle. Click Apply to save.",
                    "Нажмите порог или карточку для изменения. Нажмите «Применить».",
                )
            } else {
                error
            },
            if error.is_empty() {
                colors.muted
            } else {
                colors.warning
            },
            0,
        );
    }

    fn preview(&self, c: &Config, p: &editor::Panel, left: i32, width: i32) {
        let colors = self.palette.get();
        let expanded = left == 0;
        let live = p.editor.live;
        if !expanded {
            self.rect(left, 0, width, 646, colors.panel);
            self.rect(left, 0, 1, 646, colors.tile);
            self.text(
                left + 16,
                18,
                width - 148,
                crate::locale::tr("Preview", "Предпросмотр"),
                colors.ink,
                1,
            );
        }
        let x = if expanded { 20 } else { left + width - 130 };
        let w = if expanded { 420 } else { 118 };
        let label = if live {
            crate::locale::tr("Live  ›", "Данные ПК  ›")
        } else {
            crate::locale::tr("Sample  ›", "Пример  ›")
        };
        self.round_box(
            (x, 12, w, 34),
            10,
            colors.tile,
            if expanded { colors.bg } else { colors.panel },
        );
        self.text(
            x,
            18,
            w,
            label,
            if live { colors.memory } else { colors.accent },
            7,
        );
        let right = left + width - 16;
        let layout = &c.layouts[c.current];
        if live {
            if let Some(feed) = &p.feed {
                self.fitted_preview(layout, left, right, || {
                    self.overlay(
                        c,
                        feed.data,
                        feed.target,
                        feed.source,
                        feed.view,
                        feed.summary,
                    )
                });
            }
        } else {
            self.sample_preview(c, left, right);
        }
        self.palette.set(colors);
        let note = if live && p.feed.as_ref().is_none_or(|feed| feed.view.mean.is_none()) {
            crate::locale::tr("FPS needs an active game", "Для FPS нужна активная игра").to_owned()
        } else {
            crate::local_format!(
                "{}  ·  {}%  ·  Opacity {}%",
                "{}  ·  {}%  ·  Плотность {}%",
                modes()[c.current],
                layout.scale,
                layout.opacity
            )
        };
        self.text(left + 16, 607, width - 32, &note, colors.muted, 0);
    }

    fn sample_preview(&self, c: &Config, left: i32, right: i32) {
        let layout = &c.layouts[c.current];
        let data = example_data();
        let mut view = FrameView::new();
        view.mean = Some(8.33);
        view.latency = crate::service::generation::Latency {
            display_ms: Some(22.4),
            input_ms: Some(35.1),
        };
        if let Some((total, app)) =
            crate::service::generation::estimate(layout.extra.frame_generation, &[], 8.33)
        {
            view.app_fps = Some(app);
            view.estimated_display = Some(total);
            view.fg_label = crate::frame_view::estimate_label(layout.extra.frame_generation);
        }
        for (i, bar) in view.bars.iter_mut().enumerate() {
            *bar = if i % 43 == 21 {
                14.
            } else {
                8. + (i % 7) as f64 * 0.1
            }
        }
        let mut stats = crate::benchmark::Statistics::default();
        stats.update(&[8.33; 1000], true);
        let mut summary = if layout.lows {
            stats.selected(&layout.extra)
        } else {
            String::new()
        };
        if layout.extra.stutter_ms > 0 {
            summary.push_str(&crate::local_format!(
                "\n≥ {} ms    0 / 1,000",
                "\n≥ {} мс    0 / 1 000",
                layout.extra.stutter_ms
            ));
        }
        self.fitted_preview(layout, left, right, || {
            self.overlay(c, &data, 1, "DXGI ETW", &view, &summary)
        });
    }
    fn fitted_preview(
        &self,
        layout: &Layout,
        left: i32,
        right: i32,
        render: impl Fn() -> (i32, i32),
    ) {
        // Measure without painting, then render with the same GDI path as the
        // overlay. Keep the preview inside the card even on mixed DPI screens.
        unsafe {
            let saved = SaveDC(self.dc);
            if saved == 0 {
                return;
            }
            IntersectClipRect(self.dc, 0, 0, 0, 0);
            let (w, h) = render();
            RestoreDC(self.dc, saved);
            let scale = (layout.scale as f64 / 100.)
                .min((right - left - 16) as f64 / w as f64)
                .min(542. / h as f64);
            let (pw, ph) = ((w as f64 * scale) as i32, (h as f64 * scale) as i32);
            let x = if layout.right { right - pw } else { left + 16 };
            let y = if layout.bottom { 598 - ph } else { 56 };
            let mut pts = [
                POINT { x, y },
                POINT {
                    x: x + pw,
                    y: y + ph,
                },
            ];
            if LPtoDP(self.dc, pts.as_mut_ptr(), 2) == 0 {
                return;
            }
            let saved = SaveDC(self.dc);
            if saved == 0 {
                return;
            }
            IntersectClipRect(self.dc, x, y, x + pw, y + ph);
            SetMapMode(self.dc, MM_ANISOTROPIC);
            SetWindowExtEx(self.dc, w, h, null_mut());
            SetViewportExtEx(
                self.dc,
                pts[1].x - pts[0].x,
                pts[1].y - pts[0].y,
                null_mut(),
            );
            SetWindowOrgEx(self.dc, 0, 0, null_mut());
            SetViewportOrgEx(self.dc, pts[0].x, pts[0].y, null_mut());
            render();
            RestoreDC(self.dc, saved);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn graph(&self, x: i32, y: i32, w: i32, h: i32, values: &[f64], max: f64, kind: Graph) {
        let colors = self.palette.get();
        let (c, trace) = match kind {
            Graph::Time(color) => (color, true),
            Graph::Utilization(color) => (color, false),
        };
        self.rect(x, y, w, h, colors.tile);
        if values.is_empty() {
            return;
        }
        // Distribute bars in device pixels so a one-pixel gap remains one
        // pixel even at 125% or 150% display scaling.
        unsafe {
            let mut bounds = [POINT { x, y }, POINT { x: x + w, y: y + h }];
            if LPtoDP(self.dc, bounds.as_mut_ptr(), 2) == 0 {
                return;
            }
            let saved = SaveDC(self.dc);
            if saved == 0 {
                return;
            }
            SetMapMode(self.dc, MM_TEXT);
            SetViewportOrgEx(self.dc, 0, 0, null_mut());
            let width = (bounds[1].x - bounds[0].x).max(1);
            let height = (bounds[1].y - bounds[0].y).max(1);
            let n = values.len() as i32;
            let brush = CreateSolidBrush(rgb(c));
            let area = CreateSolidBrush(rgb(crate::shape::mix(colors.tile, c, 12)));
            let mut previous = None;
            for (i, v) in values.iter().enumerate() {
                if *v <= 0. {
                    previous = None;
                    continue;
                }
                let left = bounds[0].x + i as i32 * width / n;
                let right = bounds[0].x + (i as i32 + 1) * width / n;
                let len = (v / max * height as f64).round().clamp(1., height as f64) as i32;
                let rect = RECT {
                    left,
                    right: (right - 1).max(left + 1),
                    top: bounds[1].y - len,
                    bottom: bounds[1].y,
                };
                if trace {
                    let mut band = rect;
                    band.right = right.max(left + 1);
                    FillRect(self.dc, &band, area);
                    let top = band.top;
                    band.bottom = (top + 2).min(bounds[1].y);
                    FillRect(self.dc, &band, brush);
                    if let Some(last) = previous {
                        band.right = left + 1;
                        band.top = top.min(last);
                        band.bottom = top.max(last) + 1;
                        FillRect(self.dc, &band, brush);
                    }
                    previous = Some(top);
                } else {
                    FillRect(self.dc, &rect, brush);
                }
            }
            DeleteObject(area);
            DeleteObject(brush);
            RestoreDC(self.dc, saved);
        }
    }
    fn round_box(&self, (x, y, w, h): (i32, i32, i32, i32), d: i32, fill: u32, surface: u32) {
        crate::shape::rounded(
            self.dc,
            RECT {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            },
            d,
            fill,
            surface,
        );
    }
    fn plot_area(&self, (x, y, w, h): (i32, i32, i32, i32), paint: impl FnOnce(HDC, RECT)) {
        unsafe {
            let mut bounds = [POINT { x, y }, POINT { x: x + w, y: y + h }];
            if LPtoDP(self.dc, bounds.as_mut_ptr(), 2) == 0 {
                return;
            }
            let saved = SaveDC(self.dc);
            if saved == 0 {
                return;
            }
            SetMapMode(self.dc, MM_TEXT);
            SetViewportOrgEx(self.dc, 0, 0, null_mut());
            let area = RECT {
                left: bounds[0].x,
                top: bounds[0].y,
                right: bounds[1].x.max(bounds[0].x + 1),
                bottom: bounds[1].y.max(bounds[0].y + 1),
            };
            paint(self.dc, area);
            RestoreDC(self.dc, saved);
        }
    }
    pub fn benchmarks(&self, c: &Config, state: &crate::analysis::AnalyzerState) -> (i32, i32) {
        let colors = c.theme.palette(c.accent);
        self.palette.set(colors);
        self.select_font(c);
        let accent = colors.accent;
        self.rect(0, 0, MENU.0, MENU.1, colors.bg);

        // Top Navigation Bar
        self.pill(20, 12, 130, 30, 10, colors.tile);
        self.text(
            26,
            16,
            118,
            crate::locale::tr("‹ Settings", "‹ Настройки"),
            accent,
            7,
        );

        let nav_col = if state.files.len() > 1 {
            accent
        } else {
            colors.muted
        };
        self.pill(160, 12, 286, 30, 10, colors.panel);
        self.text(162, 16, 34, "‹", nav_col, 7);
        let picker_label = if let Some(p) = state.files.get(state.selected) {
            let title = state
                .labels
                .get(state.selected)
                .map(|v| format!("{} · #{}", v.0, v.2))
                .unwrap_or_else(|| crate::analysis::session_label(p).0);
            format!("{title} · {}/{}", state.selected + 1, state.files.len())
        } else {
            crate::locale::tr("No CSV sessions", "Нет CSV-сессий").to_owned()
        };
        self.text(196, 16, 214, &picker_label, colors.ink, 6);
        self.text(410, 16, 34, "›", nav_col, 7);

        let compare_bg = if state.compare.is_some() {
            accent
        } else {
            colors.tile
        };
        let compare_fg = if state.compare.is_some() {
            colors.bg
        } else if state.files.len() >= 2 {
            accent
        } else {
            colors.muted
        };
        self.pill(458, 12, 120, 30, 10, compare_bg);
        self.text(
            464,
            16,
            108,
            crate::locale::tr("A vs B", "Сравнение"),
            compare_fg,
            7,
        );

        self.pill(588, 12, 122, 30, 10, colors.tile);
        self.text(
            594,
            16,
            110,
            crate::locale::tr("Refresh", "Обновить"),
            accent,
            7,
        );

        self.pill(720, 12, 138, 30, 10, colors.tile);
        self.text(
            726,
            16,
            126,
            crate::locale::tr("Open folder", "Папка замеров"),
            accent,
            7,
        );

        let right_chip = if state.other.is_some() {
            format!(
                "B #{}/{}",
                state.compare.unwrap_or(0) + 1,
                state.files.len()
            )
        } else {
            crate::local_format!("{} runs", "{} записей", state.files.len())
        };
        self.pill(868, 12, 88, 30, 10, colors.panel);
        self.text(874, 16, 76, &right_chip, colors.muted, 6);

        let Some(s) = state.session.as_ref().filter(|s| !s.bins.is_empty()) else {
            self.round_box((20, 56, 936, 574), 14, colors.panel, colors.bg);
            self.text(
                60,
                268,
                856,
                crate::locale::tr("No benchmark recordings found", "Записей замеров пока нет"),
                colors.ink,
                8,
            );
            self.text(
                60,
                308,
                856,
                crate::locale::tr(
                    "Press Record in a game (or use the tray menu) to record frame times and telemetry.",
                    "Нажмите запись в игре (или через трей), чтобы сохранить время кадра и телеметрию.",
                ),
                colors.muted,
                6,
            );
            self.text(
                60,
                334,
                856,
                crate::locale::tr(
                    "Saved CSV sessions appear here automatically with FPS graphs, telemetry, and spike callouts.",
                    "Сохранённые CSV появятся здесь автоматически с графиками FPS, температур и разбором причин.",
                ),
                colors.muted,
                6,
            );
            return self.resize_grip();
        };

        // Hero Title Strip
        let session_title = state
            .files
            .get(state.selected)
            .map(|p| {
                state
                    .labels
                    .get(state.selected)
                    .map(|v| format!("{} · #{}", v.0, v.2))
                    .unwrap_or_else(|| crate::analysis::session_label(p).0)
            })
            .unwrap_or_else(|| s.name.clone());
        self.text(20, 48, 710, &session_title, colors.ink, 2);
        if let Some((_, time, _)) = state.labels.get(state.selected) {
            self.text(744, 52, 212, time, colors.muted, 3);
        }

        let floor_fps = s.avg_fps * 0.9;
        let insight = crate::local_format!(
            "{:.0}% of time ≥ {:.0} FPS · spikes: {} · switches: {} · throttle: {}",
            "{:.0}% времени ≥ {:.0} FPS · фризы: {} · смены: {} · троттлинг: {}",
            s.stability_pct,
            floor_fps,
            s.stutters,
            s.source_changes,
            s.throttle_frames
        );
        if s.bins.iter().any(|b| b.background_sdk) {
            self.text(
                24,
                79,
                686,
                crate::locale::tr(
                    "Background SDK samples · FPS may be understated",
                    "Есть замеры SDK в фоне · FPS может быть занижен",
                ),
                colors.warning,
                0,
            );
        } else {
            self.text(24, 79, 686, &insight, colors.muted, 0);
        }
        if let Some(o) = &state.other {
            self.text(
                726,
                79,
                230,
                &crate::local_format!(
                    "B {:.1} FPS  ·  A−B {:+.1}",
                    "B {:.1} FPS  ·  A−B {:+.1}",
                    o.avg_fps,
                    s.avg_fps - o.avg_fps
                ),
                accent,
                3,
            );
        }

        // Left Hero Telemetry Card (Chart 1: FPS + callouts, Chart 2: Temp / Load)
        self.round_box((20, 106, 626, 524), 14, colors.panel, colors.bg);
        use crate::analysis::FrameMetric;
        let metric = state.metric;
        let (title, unit) = match metric {
            FrameMetric::Fps => ("FPS  ›", "FPS"),
            FrameMetric::Mean => (
                crate::locale::tr("Mean frame  ›", "Средний кадр  ›"),
                crate::locale::tr("ms", "мс"),
            ),
            FrameMetric::Peak => (
                crate::locale::tr("Longest frame  ›", "Макс. кадр  ›"),
                crate::locale::tr("ms", "мс"),
            ),
        };
        self.round_box((32, 112, 164, 24), 7, colors.tile, colors.panel);
        self.text(32, 113, 164, title, accent, 7);
        let series = |session: &crate::analysis::SessionData| {
            session
                .bins
                .iter()
                .map(|b| Some(metric.value(b)))
                .collect::<Vec<_>>()
        };
        let primary = series(s);
        let secondary = state.other.as_ref().map(series);
        let peak = primary
            .iter()
            .chain(secondary.iter().flatten())
            .flatten()
            .copied()
            .fold(0.0_f64, f64::max);
        let step = if metric == FrameMetric::Fps {
            20.
        } else if peak > 50. {
            10.
        } else {
            2.
        };
        let chart_max = (peak * 1.08 / step).ceil().max(1.) * step;

        for (ly, factor) in [(136, 1.0), (195, 0.75), (254, 0.5), (313, 0.25), (366, 0.0)] {
            self.text(
                24,
                ly,
                40,
                &if chart_max < 20. {
                    format!("{:.1}", chart_max * factor)
                } else {
                    format!("{:.0}", chart_max * factor)
                },
                colors.muted,
                3,
            );
        }
        self.rect(68, 140, 566, 240, colors.bg);

        let cursor = state.cursor.min(s.bins.len().saturating_sub(1));

        // The plots share a normalized X axis. Show both times for unequal runs.
        let current = &s.bins[cursor];
        let fps = FrameMetric::Fps.value(current);
        let value = metric.value(current);
        if let Some(other) = state.other.as_ref().filter(|o| !o.bins.is_empty()) {
            let j = nearest_bin(other, time_fraction(s, cursor));
            let other_value = secondary.as_ref().and_then(|v| v[j]).unwrap_or_default();
            self.text(
                200,
                115,
                210,
                &crate::local_format!(
                    "A  {:.2}s · {value:.1} {unit}",
                    "A  {:.2}с · {value:.1} {unit}",
                    current.t_s
                ),
                colors.gpu,
                3,
            );
            self.text(
                418,
                115,
                216,
                &crate::local_format!(
                    "B  {:.2}s · {other_value:.1} {unit}",
                    "B  {:.2}с · {other_value:.1} {unit}",
                    other.bins[j].t_s
                ),
                accent,
                3,
            );
        } else {
            self.text(
                215,
                115,
                419,
                &crate::local_format!(
                    "{:.2}s   ·   {fps:.1} FPS   ·   Mean {:.2} ms   ·   Peak {:.2} ms",
                    "{:.2}с   ·   {fps:.1} FPS   ·   Ср. {:.2} мс   ·   Макс. {:.2} мс",
                    current.t_s,
                    current.avg_ms,
                    current.max_ms
                ),
                colors.gpu,
                3,
            );
        }
        let area_fill = crate::shape::mix(colors.bg, colors.gpu, 15);
        self.plot_area((68, 140, 566, 240), |dc, area| unsafe {
            let width = area.right - area.left;
            let height = area.bottom - area.top;
            for frac in [0.25, 0.5, 0.75] {
                let gy = area.top + ((height - 1) as f64 * frac).round() as i32;
                fill_rect_px(
                    dc,
                    RECT {
                        left: area.left,
                        top: gy,
                        right: area.right,
                        bottom: gy + 1,
                    },
                    colors.tile,
                );
            }
            fill_area(dc, area, s, chart_max, area_fill, &primary);
            for (i, b) in s.bins.iter().enumerate() {
                if !b.throttling && !b.source_change {
                    continue;
                }
                let px = plot_x(i, s, area.left, width);
                let col = if b.throttling {
                    colors.danger
                } else {
                    colors.warning
                };
                let line_col = crate::shape::mix(area_fill, col, 35);
                fill_rect_px(
                    dc,
                    RECT {
                        left: px,
                        top: area.top,
                        right: (px + 1).min(area.right),
                        bottom: area.bottom,
                    },
                    line_col,
                );
            }
            if let (Some(b_vals), Some(other)) = (&secondary, &state.other) {
                stroke_series(dc, area, other, chart_max, 1, accent, b_vals);
            }
            stroke_series(dc, area, s, chart_max, 2, colors.gpu, &primary);
            let cx = plot_x(cursor, s, area.left, width);
            fill_rect_px(
                dc,
                RECT {
                    left: cx,
                    top: area.top,
                    right: (cx + 2).min(area.right),
                    bottom: area.bottom,
                },
                colors.ink,
            );
            if let Some(cur_value) = primary[cursor] {
                let cy = plot_y(cur_value, chart_max, area.top, height);
                fill_rect_px(
                    dc,
                    RECT {
                        left: (cx - 3).max(area.left),
                        top: (cy - 3).max(area.top),
                        right: (cx + 4).min(area.right),
                        bottom: (cy + 4).min(area.bottom),
                    },
                    colors.gpu,
                );
            }
        });

        // Mark spikes without covering the curve. The inspector shows the details.
        for event in s.events.iter().take(8) {
            let dot_x = plot_x(event.bin_index, s, 68, 566);
            let dot_y = plot_y(primary[event.bin_index].unwrap_or(0.), chart_max, 140, 240);
            let color = if event.kind == crate::analysis::EventKind::SourceSwitch {
                colors.warning
            } else {
                colors.danger
            };
            self.rect(dot_x - 2, dot_y - 2, 5, 5, color);
        }

        // Chart 2: Temperature/Load OR Power/Battery
        self.rect(34, 398, 598, 1, colors.tile);
        let gpu_c: Vec<Option<f64>> = s.bins.iter().map(|b| b.gpu_c).collect();
        let cpu_c: Vec<Option<f64>> = s.bins.iter().map(|b| b.cpu_c).collect();
        let gpu_loads: Vec<Option<f64>> = s.bins.iter().map(|b| b.gpu_load).collect();
        let cpu_loads: Vec<Option<f64>> = s.bins.iter().map(|b| b.cpu_load).collect();
        let power_vals: Vec<Option<f64>> = s.bins.iter().map(|b| b.power_w).collect();
        let bat_pcts: Vec<Option<f64>> = s.bins.iter().map(|b| b.bat_pct).collect();
        let has_telem = [&gpu_c, &cpu_c, &gpu_loads, &cpu_loads]
            .into_iter()
            .any(|v| v.iter().any(Option::is_some));
        let has_power = power_vals.iter().any(Option::is_some);
        let has_bat_pct = bat_pcts.iter().any(Option::is_some);
        let has_gpu_c = gpu_c.iter().any(Option::is_some);
        let thermal_max = (gpu_c
            .iter()
            .chain(&cpu_c)
            .flatten()
            .copied()
            .fold(100., f64::max)
            / 10.)
            .ceil()
            * 10.;
        let power_mode = state.chart_mode == crate::analysis::ChartMode::Power;
        let latency_mode = state.chart_mode == crate::analysis::ChartMode::Latency;
        let display_latencies: Vec<_> = s.bins.iter().map(|b| b.display_latency_ms).collect();
        let input_latencies: Vec<_> = s.bins.iter().map(|b| b.input_latency_ms).collect();
        let latency_at_cursor =
            |value: Option<f64>| value.map_or("—".into(), |v| format!("{v:.1}"));
        let has_latency = display_latencies
            .iter()
            .chain(&input_latencies)
            .any(Option::is_some);
        let latency_max = (display_latencies
            .iter()
            .chain(&input_latencies)
            .flatten()
            .copied()
            .fold(0., f64::max)
            * 1.12
            / 10.)
            .ceil()
            * 10.;
        let latency_max = latency_max.clamp(10., 6000.);
        let power_max = {
            let raw_w = power_vals.iter().flatten().copied().fold(0.0_f64, f64::max);
            ((raw_w * 1.15 / 5.0).ceil() * 5.0).clamp(10.0, 1000.0)
        };

        if latency_mode {
            self.text(
                34,
                404,
                126,
                crate::locale::tr("LATENCY", "ЗАДЕРЖКА"),
                colors.muted,
                1,
            );
            self.text(
                158,
                404,
                173,
                &crate::local_format!(
                    "— Frame {} ms",
                    "— Кадр {} мс",
                    latency_at_cursor(display_latencies[cursor])
                ),
                colors.gpu,
                3,
            );
            self.text(
                344,
                404,
                164,
                &crate::local_format!(
                    "— Input {} ms",
                    "— Ввод {} мс",
                    latency_at_cursor(input_latencies[cursor])
                ),
                colors.memory,
                3,
            );
            for (ly, scale) in [(434, 1.), (503, 0.5), (574, 0.)] {
                self.text(
                    24,
                    ly,
                    40,
                    &format!("{:.0}", latency_max * scale),
                    colors.muted,
                    3,
                );
            }
        } else if power_mode {
            self.text(
                34,
                404,
                188,
                crate::locale::tr("POWER & BATTERY", "МОЩНОСТЬ И БАТ."),
                colors.muted,
                1,
            );
            let pw_lbl = if s.power_is_battery {
                crate::locale::tr("— Battery W", "— Вт бат.")
            } else {
                crate::locale::tr("— Power W", "— Мощн. Вт")
            };
            self.text(230, 404, 134, pw_lbl, colors.warning, 3);
            if has_bat_pct {
                self.text(
                    372,
                    404,
                    140,
                    crate::locale::tr("— Charge 0–100%", "— Заряд 0–100%"),
                    colors.memory,
                    3,
                );
            } else if has_gpu_c {
                self.text(
                    372,
                    404,
                    140,
                    &format!("— GPU 0–{thermal_max:.0}°C"),
                    colors.danger,
                    3,
                );
            }
            let unit = crate::locale::tr("W", "Вт");
            for (ly, label) in [
                (434, format!("{:.0}{unit}", power_max)),
                (503, format!("{:.0}{unit}", power_max * 0.5)),
                (574, "0".to_owned()),
            ] {
                self.text(24, ly, 40, &label, colors.muted, 3);
            }
        } else {
            self.text(
                34,
                404,
                184,
                crate::locale::tr("TEMP & LOAD", "НАГРЕВ И НАГР."),
                colors.muted,
                1,
            );
            self.text(222, 404, 70, "— GPU °C", colors.danger, 3);
            self.text(296, 404, 70, "— CPU °C", colors.warning, 3);
            self.text(370, 404, 68, "— GPU%", colors.gpu, 3);
            self.text(442, 404, 70, "— CPU%", accent, 3);
            for (ly, scale) in [(434, 1.), (503, 0.5), (574, 0.)] {
                self.text(
                    24,
                    ly,
                    40,
                    &format!("{:.0}", thermal_max * scale),
                    colors.muted,
                    3,
                );
            }
        }

        let mode_bg = colors.tile;
        let mode_fg = accent;
        self.pill(522, 403, 112, 23, 8, mode_bg);
        self.text(
            526,
            404,
            104,
            match state.chart_mode {
                crate::analysis::ChartMode::Thermal => crate::locale::tr("Power ›", "Питание ›"),
                crate::analysis::ChartMode::Power => crate::locale::tr("Latency ›", "Задержка ›"),
                crate::analysis::ChartMode::Latency => {
                    crate::locale::tr("Temp / load ›", "Нагрев ›")
                }
            },
            mode_fg,
            7,
        );

        self.rect(68, 438, 566, 154, colors.bg);
        let power_fill = crate::shape::mix(colors.bg, colors.warning, 16);
        self.plot_area((68, 438, 566, 154), |dc, area| unsafe {
            let width = area.right - area.left;
            let height = area.bottom - area.top;
            let mid_y = area.top + height / 2;
            fill_rect_px(
                dc,
                RECT {
                    left: area.left,
                    top: mid_y,
                    right: area.right,
                    bottom: mid_y + 1,
                },
                colors.tile,
            );
            if latency_mode {
                stroke_series(dc, area, s, latency_max, 2, colors.gpu, &display_latencies);
                stroke_series(dc, area, s, latency_max, 2, colors.memory, &input_latencies);
            } else if power_mode {
                if has_power {
                    fill_area(dc, area, s, power_max, power_fill, &power_vals);
                }
                if has_bat_pct {
                    stroke_series(dc, area, s, 100.0, 2, colors.memory, &bat_pcts);
                } else if has_gpu_c {
                    stroke_series(dc, area, s, thermal_max, 1, colors.danger, &gpu_c);
                }
                if has_power {
                    stroke_series(dc, area, s, power_max, 2, colors.warning, &power_vals);
                }
            } else if has_telem {
                stroke_series(dc, area, s, thermal_max, 1, colors.gpu, &gpu_loads);
                stroke_series(dc, area, s, thermal_max, 1, accent, &cpu_loads);
                stroke_series(dc, area, s, thermal_max, 2, colors.warning, &cpu_c);
                stroke_series(dc, area, s, thermal_max, 2, colors.danger, &gpu_c);
            }
            let cx = plot_x(cursor, s, area.left, width);
            fill_rect_px(
                dc,
                RECT {
                    left: cx,
                    top: area.top,
                    right: (cx + 2).min(area.right),
                    bottom: area.bottom,
                },
                colors.ink,
            );
        });
        if latency_mode && !has_latency {
            self.text(
                76,
                504,
                550,
                crate::locale::tr(
                    "No latency readings in this CSV",
                    "В этом CSV нет измерений задержки",
                ),
                colors.muted,
                6,
            );
        } else if power_mode && !has_power && !has_bat_pct {
            self.text(
                76,
                504,
                550,
                crate::locale::tr(
                    "No power or battery telemetry in this CSV",
                    "В этом CSV нет данных о мощности и батарее",
                ),
                colors.muted,
                6,
            );
        } else if !latency_mode && !power_mode && !has_telem {
            self.text(
                76,
                504,
                550,
                crate::locale::tr(
                    "Legacy 4-column CSV (no temperature or load telemetry)",
                    "Старый формат CSV (нет столбцов нагрева и загрузки)",
                ),
                colors.muted,
                6,
            );
        }

        // Shared X Time Axis
        self.text(
            68,
            598,
            90,
            crate::locale::tr("0.0s", "0.0с"),
            colors.muted,
            0,
        );
        self.text(
            291,
            598,
            120,
            &crate::local_format!("{:.1}s", "{:.1}с", s.duration_s * 0.5),
            colors.muted,
            6,
        );
        self.text(
            534,
            598,
            100,
            &crate::local_format!("{:.1}s", "{:.1}с", s.duration_s),
            colors.muted,
            3,
        );

        // Right Hero Summary Column
        self.round_box((656, 106, 300, 524), 14, colors.panel, colors.bg);
        self.text(
            670,
            116,
            196,
            crate::locale::tr("SESSION AVERAGE", "СРЕДНИЙ FPS"),
            colors.muted,
            0,
        );
        self.text(
            868,
            116,
            74,
            &crate::local_format!("{:.1}s", "{:.1}с", s.duration_s),
            colors.muted,
            3,
        );
        self.text(670, 136, 130, &format!("{:.1}", s.avg_fps), colors.gpu, 2);
        self.text(
            800,
            144,
            142,
            &state.other.as_ref().map_or_else(
                || crate::local_format!("{} frames", "{} кадров", s.count),
                |o| format!("A−B {:+.1} FPS", s.avg_fps - o.avg_fps),
            ),
            state.other.as_ref().map_or(colors.muted, |o| {
                if s.avg_fps >= o.avg_fps {
                    colors.gpu
                } else {
                    colors.danger
                }
            }),
            3,
        );

        // Stability Progress Bar + Verdict Pill
        self.rect(670, 174, 272, 7, colors.tile);
        let fill_w = ((s.stability_pct.clamp(0.0, 100.0) / 100.0) * 272.0).round() as i32;
        if fill_w > 0 {
            self.rect(670, 174, fill_w.max(2), 7, colors.gpu);
        }
        let (verdict, verdict_col) = if s.throttle_frames > 0 {
            (
                crate::local_format!(
                    "CPU thermal throttle ({})",
                    "Троттлинг CPU ({})",
                    s.throttle_frames
                ),
                colors.danger,
            )
        } else if s.stutters > 0 {
            (
                crate::local_format!(
                    "Spikes: {} · peak {:.1} ms",
                    "Фризы: {} · пик {:.1} мс",
                    s.stutters,
                    s.max_ms
                ),
                colors.warning,
            )
        } else {
            (
                crate::locale::tr(
                    "Smooth pacing · no throttle",
                    "Ровный темп · без троттлинга",
                )
                .to_owned(),
                colors.gpu,
            )
        };
        self.round_box((670, 190, 272, 28), 8, colors.bg, colors.panel);
        self.rect(670, 195, 4, 18, verdict_col);
        self.text(680, 193, 256, &verdict, colors.ink, 1);

        // 3 KPI Mini-Tiles
        let opt_fps = |v: Option<f64>| v.map_or("—".to_owned(), |x| format!("{x:.1}"));
        for (i, (lbl, val, col)) in [
            ("1% LOW", opt_fps(s.low_1), colors.ink),
            ("0.1% LOW", opt_fps(s.low_01), colors.ink),
            (
                crate::locale::tr("STABILITY", "СТАБИЛ."),
                format!("{:.0}%", s.stability_pct),
                colors.gpu,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let kx = 670 + i as i32 * 92;
            self.round_box((kx, 226, 88, 46), 8, colors.bg, colors.panel);
            self.text(kx + 5, 230, 78, lbl, colors.muted, 0);
            self.text(kx + 5, 248, 78, &val, col, 1);
        }

        // 2x2 Summary Cards
        let opt_c_peak = |v: Option<f64>| v.map_or("—".to_owned(), |x| format!("{x:.1} °C"));
        let opt_c_avg = |v: Option<f64>| {
            v.map_or("—".to_owned(), |x| {
                crate::local_format!("avg {x:.1} °C", "ср. {x:.1} °C")
            })
        };
        let hw_cards = [
            (
                crate::locale::tr("GPU TEMP", "GPU (ПИК)"),
                opt_c_peak(s.gpu_c_peak),
                opt_c_avg(s.gpu_c_avg),
                colors.danger,
                1,
            ),
            (
                crate::locale::tr("CPU TEMP", "CPU (ПИК)"),
                opt_c_peak(s.cpu_c_peak),
                opt_c_avg(s.cpu_c_avg),
                colors.warning,
                1,
            ),
            (
                crate::locale::tr("MAX FRAME", "МАКС. КАДР"),
                crate::local_format!("{:.1} ms", "{:.1} мс", s.max_ms),
                crate::local_format!("avg {:.1} ms", "ср. {:.1} мс", s.mean_ms),
                colors.ink,
                1,
            ),
            if s.power_is_battery || s.bat_end_pct.is_some() {
                let big = match (s.power_w_avg, s.est_battery_h) {
                    (Some(w), Some(h)) => {
                        crate::local_format!("{w:.1}W · ~{h:.1}h", "{w:.1}Вт · ~{h:.1}ч")
                    }
                    (Some(w), None) => crate::local_format!("{w:.1} W avg", "{w:.1} Вт ср."),
                    (None, Some(h)) => {
                        if let Some(p) = s.bat_end_pct {
                            crate::local_format!("{p}% · ~{h:.1}h", "{p}% · ~{h:.1}ч")
                        } else {
                            crate::local_format!("~{h:.1}h left", "~{h:.1}ч остат.")
                        }
                    }
                    (None, None) => s.bat_end_pct.map_or("—".to_owned(), |p| format!("{p}%")),
                };
                let sub = match (s.bat_start_pct, s.bat_end_pct, s.fps_per_watt) {
                    (Some(st), Some(en), Some(e)) if st != en => {
                        crate::local_format!("{st}->{en}% · {e:.1}/W", "{st}→{en}% · {e:.1}/Вт")
                    }
                    (Some(st), Some(en), None) if st != en => format!("{st}→{en}%"),
                    (_, Some(en), Some(e)) => {
                        crate::local_format!("{en}% · {e:.1}/W", "{en}% · {e:.1}/Вт")
                    }
                    (_, None, Some(e)) => s.power_w_peak.map_or_else(
                        || crate::local_format!("{e:.1} FPS/W", "{e:.1} FPS/Вт"),
                        |pk| {
                            crate::local_format!("pk {pk:.0}W · {e:.1}/W", "пик {pk:.0}Вт · {e:.1}")
                        },
                    ),
                    (_, Some(en), None) => {
                        crate::local_format!("charge {en}%", "заряд {en}%")
                    }
                    _ => "—".to_owned(),
                };
                (
                    crate::locale::tr("BATTERY", "БАТАРЕЯ"),
                    big,
                    sub,
                    colors.warning,
                    1,
                )
            } else if let (Some(w_avg), Some(w_pk)) = (s.power_w_avg, s.power_w_peak) {
                (
                    crate::locale::tr("POWER", "МОЩНОСТЬ"),
                    crate::local_format!(
                        "{w_avg:.0}W ({w_pk:.0} pk)",
                        "{w_avg:.0}Вт ({w_pk:.0} пик)"
                    ),
                    s.fps_per_watt.map_or_else(
                        || "—".to_owned(),
                        |e| crate::local_format!("{e:.2} FPS/W", "{e:.2} FPS/Вт"),
                    ),
                    colors.warning,
                    1,
                )
            } else {
                (
                    crate::locale::tr("MEMORY PEAK", "ПАМЯТЬ (ПИК)"),
                    s.vram_peak_mb.map_or("VRAM —".to_owned(), |v| {
                        crate::local_format!("VRAM {v} MB", "VRAM {v} МБ")
                    }),
                    if s.skipped_rows > 0 {
                        crate::local_format!("skip {} rows", "пропущено {}", s.skipped_rows)
                    } else {
                        s.ram_peak_mb.map_or("RAM —".to_owned(), |v| {
                            crate::local_format!("RAM {v} MB", "RAM {v} МБ")
                        })
                    },
                    colors.memory,
                    0,
                )
            },
        ];
        for (i, (lbl, big, sub, col, val_style)) in hw_cards.into_iter().enumerate() {
            let cx = 670 + (i % 2) as i32 * 140;
            let cy = 280 + (i / 2) as i32 * 56;
            self.round_box((cx, cy, 132, 50), 8, colors.bg, colors.panel);
            self.text(cx + 5, cy + 4, 122, lbl, colors.muted, 0);
            self.text(cx + 5, cy + 19, 122, &big, col, val_style);
            self.text(cx + 5, cy + 33, 122, &sub, colors.muted, 0);
        }

        // Bottom Selected Moment Inspector + Quick Event Jumpers
        self.round_box((670, 394, 272, 224), 10, colors.bg, colors.panel);
        let bin = &s.bins[cursor];
        self.text(
            680,
            400,
            146,
            &crate::local_format!("Moment @ {:.2}s", "Момент @ {:.2}с", bin.t_s),
            colors.ink,
            1,
        );
        self.text(
            828,
            400,
            104,
            if bin.source.is_empty() {
                "—"
            } else {
                &bin.source
            },
            colors.muted,
            3,
        );
        let (en, ru) = crate::analysis::diagnose_bin(bin);
        let diag_col = if bin.throttling
            || bin.stutter
            || bin.gpu_c.is_some_and(|v| v >= 88.0)
            || bin.cpu_c.is_some_and(|v| v >= 90.0)
        {
            colors.danger
        } else if bin.source_change || bin.background_sdk {
            colors.warning
        } else {
            colors.gpu
        };
        self.round_box((680, 424, 252, 24), 6, colors.tile, colors.bg);
        self.rect(680, 427, 3, 18, diag_col);
        self.text(688, 425, 238, crate::locale::tr(en, ru), colors.ink, 1);

        let opt_pct = |v: Option<f64>| v.map_or("—".to_owned(), |x| format!("{x:.0}%"));
        let opt_c = |v: Option<f64>| v.map_or("—".to_owned(), |x| format!("{x:.0}°C"));
        let opt_mhz = |v: Option<f64>| v.map_or("—".to_owned(), |x| format!("{x:.0}MHz"));
        let bin_fps = fps;
        let line0 = if bin.power_w.is_some() || bin.bat_pct.is_some() {
            let mut s0 = crate::local_format!(
                "{bin_fps:.0} FPS · {:.1}ms",
                "{bin_fps:.0} FPS · {:.1}мс",
                bin.avg_ms
            );
            if let Some(w) = bin.power_w {
                s0.push_str(&crate::local_format!(" · {w:.1}W", " · {w:.1}Вт"));
            }
            if let Some(bp) = bin.bat_pct {
                s0.push_str(&format!(" · {bp:.0}%"));
            }
            s0
        } else {
            crate::local_format!(
                "{bin_fps:.0} FPS · {:.1} ms (peak {:.1})",
                "{bin_fps:.0} FPS · {:.1} мс (пик {:.1})",
                bin.avg_ms,
                bin.max_ms
            )
        };
        for (i, (line, col)) in [
            (line0, colors.ink),
            (
                format!(
                    "GPU {} · {} · {}",
                    opt_pct(bin.gpu_load),
                    opt_c(bin.gpu_c),
                    opt_mhz(bin.gpu_mhz)
                ),
                colors.gpu,
            ),
            (
                format!(
                    "CPU {} · {} · {}",
                    opt_pct(bin.cpu_load),
                    opt_c(bin.cpu_c),
                    opt_mhz(bin.cpu_mhz.map(f64::from))
                ),
                accent,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            self.text(680, 454 + i as i32 * 22, 252, &line, col, 0);
        }

        if s.events.is_empty() {
            self.text(
                680,
                542,
                252,
                crate::locale::tr("No stutters or switches", "Фризов и смен источника нет"),
                colors.muted,
                6,
            );
        } else {
            for idx in 0..2 {
                let Some(ev) = s.events.get(idx) else {
                    break;
                };
                let ey = 528 + idx as i32 * 32;
                let active = cursor == ev.bin_index;
                let row_bg = if active {
                    crate::shape::mix(colors.tile, accent, 16)
                } else {
                    colors.tile
                };
                self.round_box((680, ey, 252, 28), 6, row_bg, colors.bg);
                let dot_col = if ev.kind == crate::analysis::EventKind::SourceSwitch {
                    colors.warning
                } else {
                    colors.danger
                };
                self.rect(680, ey + 5, 3, 18, dot_col);
                let (tag_en, tag_ru) = ev.short_label();
                let line = crate::local_format!(
                    "{:.1}s · {:.0}ms · {}",
                    "{:.1}с · {:.0}мс · {}",
                    ev.t_s,
                    ev.frame_ms,
                    crate::locale::tr(tag_en, tag_ru)
                );
                self.text(688, ey + 3, 238, &line, colors.ink, usize::from(active));
            }
        }
        self.text(
            680,
            595,
            252,
            if state.pinned {
                crate::locale::tr("Pinned · click to release", "Закреплено · клик для снятия")
            } else {
                crate::locale::tr("Click to pin  ·  ← / →", "Клик фиксирует точку  ·  ← / →")
            },
            if state.pinned { accent } else { colors.muted },
            6,
        );
        self.resize_grip()
    }
    pub fn overlay(
        &self,
        c: &Config,
        s: &Snapshot,
        pid: u32,
        source: &str,
        view: &FrameView,
        summary: &str,
    ) -> (i32, i32) {
        self.overlay_with_api(c, s, pid, ("", source), view, summary)
    }
    pub fn overlay_with_api(
        &self,
        c: &Config,
        s: &Snapshot,
        pid: u32,
        (api, source): (&str, &str),
        view: &FrameView,
        summary: &str,
    ) -> (i32, i32) {
        let p = &c.layouts[c.current];
        let mut colors = c.theme.palette(c.accent);
        colors.accent = section_color(c, p.extra.section_colors[0], colors.accent);
        colors.gpu = section_color(c, p.extra.section_colors[1], colors.gpu);
        colors.memory = section_color(c, p.extra.section_colors[3], colors.memory);
        self.palette.set(colors);
        self.select_font(c);
        let e = p.enabled;
        let full = c.current == 2;
        let wide = full
            || (e[5] && p.extra.shared == Some(true))
            || (e[13] && p.extra.commit == Some(true))
            || p.extra.core_clocks;
        let w = (if wide { 400 } else { 296 }).max(i32::from(p.extra.overlay_width));
        self.rect(0, 0, if c.current == 1 { 1024 } else { w }, 1400, colors.bg);
        let mut y = 8;
        let extras = |mut y: i32| {
            if p.extra.clock {
                let mut now = Default::default();
                unsafe {
                    windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut now);
                }
                self.text(
                    12,
                    y,
                    w - 24,
                    &format!("{:02}:{:02}:{:02}", now.wHour, now.wMinute, now.wSecond),
                    colors.muted,
                    0,
                );
                y += 22;
            }
            if p.extra.battery
                && let Some(line) = &s.battery
            {
                self.text(12, y, w - 24, line, colors.memory, 0);
                y += 22;
            }
            if p.extra.display_latency {
                let latency = sensor_value(view.latency.display_ms, 1);
                self.text(
                    12,
                    y,
                    w - 24,
                    &crate::local_format!(
                        "Frame → display  {latency} ms",
                        "Кадр → экран  {latency} мс"
                    ),
                    colors.muted,
                    0,
                );
                y += 20;
            }
            if p.extra.input_latency {
                let latency = sensor_value(view.latency.input_ms, 1);
                self.text(
                    12,
                    y,
                    w - 24,
                    &crate::local_format!(
                        "Input → display  {latency} ms",
                        "Ввод → экран  {latency} мс"
                    ),
                    colors.muted,
                    0,
                );
                y += 20;
            }
            for summary in summary.lines() {
                self.text(
                    12,
                    y,
                    w - 24,
                    summary,
                    if summary.starts_with("REC") {
                        colors.warning
                    } else {
                        colors.muted
                    },
                    0,
                );
                y += 24;
            }
            y
        };
        let avg = view.mean.unwrap_or(f64::NAN);
        let frames = &view.bars;
        let fg = view.app_fps.is_some() && e[0];
        let fps = if !avg.is_finite() {
            "— FPS".into()
        } else if let Some(base) = view.app_fps {
            format!(
                "{:.0} ({base:.0})",
                view.estimated_display.unwrap_or(1000. / avg)
            )
        } else {
            format!("{:.0} FPS", 1000. / avg)
        };
        let ms = if avg.is_finite() {
            crate::local_format!("{avg:.2} ms", "{avg:.2} мс")
        } else {
            crate::locale::tr("— ms", "— мс").into()
        };
        let cpu = pct(s.cpu);
        let gpu = pct(s.gpu_busy);
        let ram = memory(Some(s.used), Some(s.total));
        let video = memory(s.video, s.capacity);
        let mut clocks = vec![];
        for (name, value) in &s.clocks {
            if e[match name.as_str() {
                "E" => 8,
                "LPE" => 9,
                _ => 7,
            }] {
                clocks.push(format!("{name} {value}"));
            }
        }
        if c.current == 1 {
            y = extras(y);
            let mut items = vec![];
            for (i, v) in [
                (
                    0,
                    if fg {
                        format!("{fps} FPS · {}", view.fg_label)
                    } else {
                        fps
                    },
                ),
                (1, ms),
                (3, format!("GPU  {gpu}")),
                (
                    4,
                    if p.extra.gpu_memory_breakdown.unwrap_or(false) {
                        let (shared, total) = gpu_memory_labels(s);
                        format!("VRAM  {video}    {shared}    {total}")
                    } else {
                        format!("VRAM  {video}")
                    },
                ),
                (6, format!("CPU  {cpu}")),
                (12, format!("RAM  {ram}")),
            ] {
                if e[i] {
                    items.push((v, i));
                }
            }
            let mut widest = w;
            let mut x = 12;
            for (item, id) in items {
                let len = item.chars().count() as i32 * 9 + 16;
                if x + len > 1000 {
                    widest = widest.max(x);
                    x = 12;
                    y += 24;
                }
                self.text(
                    x,
                    y,
                    len,
                    &item,
                    if id <= 1 && view.waiting_ms > 0 {
                        colors.warning
                    } else {
                        match id {
                            0 if p.extra.section_colors[0] > 0 => colors.accent,
                            3 | 4 if p.extra.section_colors[1] > 0 => colors.gpu,
                            6 if p.extra.section_colors[2] > 0 => {
                                section_color(c, p.extra.section_colors[2], colors.ink)
                            }
                            12 if p.extra.section_colors[3] > 0 => colors.memory,
                            _ => colors.ink,
                        }
                    },
                    1,
                );
                x += len;
            }
            let width = x.max(widest);
            if x > 12 {
                y += 24;
            }
            if !p.sensors
                && !p.extra.ram_speed
                && !p.extra.cpu_sensors.unwrap_or(false)
                && !p.extra.core_clocks
                && x > 12
                && ![2, 5, 7, 8, 9, 10, 11, 13].iter().any(|i| e[*i])
            {
                return (width, y + 6);
            }
            return self.details(c, s, pid, frames, &clocks, true, (width, y));
        }
        if e[0] || e[1] || e[2] {
            if e[0] {
                self.text(
                    12,
                    y,
                    if fg { w - 148 } else { 150 },
                    &fps,
                    if !full && view.waiting_ms > 0 {
                        colors.warning
                    } else if p.extra.section_colors[0] > 0 {
                        colors.accent
                    } else {
                        colors.ink
                    },
                    2,
                );
            }
            if e[1] {
                self.text(w - 140, y + 5, 128, &ms, colors.memory, 4);
            }
            if e[0] || e[1] {
                y += 32;
            }
            let status = match source {
                "ETW access denied" => crate::locale::tr(
                    "FPS · access or PresentMon required",
                    "FPS · нужны права или PresentMon",
                ),
                "Waiting for PresentMon frames" => {
                    crate::locale::tr("Waiting for PresentMon", "Ожидание PresentMon")
                }
                "Waiting for frames" => crate::locale::tr("Waiting for frames", "Ожидание кадров"),
                _ => source,
            };
            let status_line = if !api.is_empty()
                && matches!(
                    source,
                    "DXGI ETW" | "DxgKrnl ETW" | "PresentMon SDK" | "PresentMon"
                ) {
                format!("{api} · {status}")
            } else if !api.is_empty() && source.is_empty() {
                api.to_owned()
            } else {
                status.to_owned()
            };
            let short = match source {
                "DXGI ETW" => "ETW",
                "DxgKrnl ETW" => "KMT",
                "PresentMon SDK" => "PM SDK",
                "PresentMon" => "PM",
                _ => "",
            };
            let badge = if !api.is_empty() && !short.is_empty() {
                format!("{api} · {short}")
            } else if !api.is_empty() {
                api.to_owned()
            } else {
                short.to_owned()
            };
            let status_line = if fg {
                format!("FPS · {}  ·  {badge}", view.fg_label)
            } else {
                status_line
            };
            let badge = if fg {
                format!("FPS {}", view.fg_label)
            } else {
                badge
            };
            if full || fg || view.mean.is_none() || !e[0] || !e[1] {
                if view.waiting_ms > 0 {
                    self.text(
                        12,
                        y,
                        w - 170,
                        if !badge.is_empty() {
                            &badge
                        } else {
                            &status_line
                        },
                        colors.muted,
                        0,
                    );
                    self.text(
                        w - 170,
                        y,
                        158,
                        &crate::local_format!("Data age {} ms", "Данным {} мс", view.waiting_ms),
                        colors.warning,
                        3,
                    );
                } else {
                    self.text(12, y, w - 24, &status_line, colors.muted, 0);
                }
                y += 22;
            } else {
                self.text(
                    122,
                    y - 27,
                    w - 216,
                    &if view.waiting_ms > 0 {
                        crate::local_format!(
                            "Age {:.1}s",
                            "Данным {:.1}с",
                            view.waiting_ms as f64 / 1000.
                        )
                    } else {
                        badge
                    },
                    if view.waiting_ms > 0 {
                        colors.warning
                    } else {
                        colors.muted
                    },
                    0,
                );
            }
        }
        y = extras(y);
        self.details(c, s, pid, frames, &clocks, false, (w, y))
    }
    fn sensor_row(&self, fields: &[(String, u32)], w: i32, mut y: i32) -> i32 {
        let mut x = 12;
        for (text, color) in fields {
            let wide = wide(text);
            let mut measured = SIZE::default();
            unsafe {
                let old = SelectObject(self.dc, self.active_font(0));
                GetTextExtentPoint32W(
                    self.dc,
                    wide.as_ptr(),
                    (wide.len() - 1) as i32,
                    &mut measured,
                );
                SelectObject(self.dc, old);
            }
            let width = (measured.cx + 4).max(12).min(w - 24);
            if x > 12 && x + width > w - 12 {
                x = 12;
                y += 20;
            }
            self.text(x, y, width, text, *color, 0);
            x += width + 10;
        }
        if !fields.is_empty() {
            y += 20;
        }
        y
    }
    #[allow(clippy::too_many_arguments)]
    fn details(
        &self,
        c: &Config,
        s: &Snapshot,
        pid: u32,
        frames: &[f64],
        clocks: &[String],
        strip: bool,
        (w, mut y): (i32, i32),
    ) -> (i32, i32) {
        let colors = self.palette.get();
        let p = &c.layouts[c.current];
        let full = c.current == 2;
        let e = p.enabled;
        let table = |video: bool, mut y: i32| {
            for (i, rows, label, extra, col) in [
                (
                    5,
                    &s.gpu_rows,
                    "VRAM · PDH",
                    crate::locale::tr("Shared", "Из ОЗУ"),
                    colors.gpu,
                ),
                (
                    13,
                    &s.ram_rows,
                    "RAM",
                    crate::locale::tr("Commit", "Коммит"),
                    colors.memory,
                ),
            ] {
                if !e[i] || (i == 5) != video {
                    continue;
                }
                y += 6;

                let (limit, column, percent) = if i == 5 {
                    (p.extra.gpu_rows, p.extra.shared, p.extra.gpu_percent)
                } else {
                    (p.extra.ram_rows, p.extra.commit, p.extra.ram_percent)
                };
                let column = column.unwrap_or(full);
                let percent = percent.unwrap_or(full);
                let right = w - if column { 108 } else { 12 };
                if full
                    || strip
                    || column
                    || !e[i - 1]
                    || p.extra.blocks.is_some()
                    || (i == 5 && p.extra.gpu_memory_breakdown.unwrap_or(true))
                {
                    self.rect(12, y, w - 24, 1, colors.tile);
                    self.text(
                        12,
                        y + 1,
                        146,
                        if full {
                            crate::locale::tr("Process / PID", "Процесс / PID")
                        } else {
                            crate::locale::tr("Process", "Процесс")
                        },
                        colors.muted,
                        0,
                    );
                    self.text(right - 124, y + 1, 124, label, col, 4);
                    if column {
                        self.text(right, y + 1, 96, extra, colors.muted, 3);
                    }
                    y += 24;
                }
                if rows.is_empty() {
                    self.text(
                        12,
                        y,
                        w - 24,
                        crate::locale::tr("No data", "Нет данных"),
                        colors.muted,
                        0,
                    );
                    y += if full { 22 } else { 19 };
                }
                let mut warning = false;
                for r in ranked(rows, pid, if limit == 0 { p.rows } else { limit }, i == 5) {
                    let invalid = i == 5 && r.exceeds(s.video);
                    warning |= invalid;
                    let active_row = pid != 0 && r.pid == pid;
                    if active_row {
                        let row_h = if full || percent { 36 } else { 20 };
                        self.pill(6, y - 2, w - 12, row_h, 6, colors.highlight);
                    }
                    let name = r.name.trim_end_matches(".exe");
                    self.text(
                        12,
                        y,
                        right - 106,
                        name,
                        if pid == r.pid { col } else { colors.ink },
                        0,
                    );
                    self.text(
                        right - 94,
                        y,
                        94,
                        &if invalid {
                            "— *".into()
                        } else {
                            r.bytes.map_or_else(|| "—".to_owned(), size)
                        },
                        colors.ink,
                        3,
                    );
                    if column {
                        self.text(
                            right,
                            y,
                            96,
                            &r.extra.map_or("—".into(), size),
                            colors.muted,
                            3,
                        );
                    }
                    if full || percent {
                        if full {
                            self.text(12, y + 18, 140, &format!("PID {}", r.pid), colors.muted, 0);
                        }
                        let capacity = if i == 5 { s.capacity } else { Some(s.total) };
                        if percent
                            && let Some((bytes, total)) = r
                                .bytes
                                .zip(capacity)
                                .filter(|&(bytes, t)| !invalid && t > 0 && bytes <= t)
                        {
                            let ratio = bytes as f64 / total as f64;
                            self.text(
                                w - 106,
                                y + 18,
                                94,
                                &format!("{:.1}%", ratio * 100.),
                                colors.muted,
                                3,
                            );
                            let start = if full { 144 } else { 12 };
                            let bar = w - 112 - start;
                            self.rect(start, y + 27, bar, 3, colors.tile);
                            if bytes > 0 {
                                self.rect(
                                    start,
                                    y + 27,
                                    ((ratio * bar as f64).round() as i32).max(1),
                                    3,
                                    col,
                                );
                            }
                        }
                        y += 18;
                    }
                    y += if full { 22 } else { 19 };
                }
                if i == 5 && p.extra.show_compositors {
                    for r in rows.iter().filter(|r| r.compositor()) {
                        let label = if r.name.eq_ignore_ascii_case("csrss.exe")
                            || r.name.eq_ignore_ascii_case("csrss")
                        {
                            crate::locale::tr("CSRSS · incl. shared", "CSRSS · вкл. общие")
                        } else {
                            crate::locale::tr("DWM · incl. shared", "DWM · вкл. общие")
                        };
                        self.text(12, y, right - 106, label, colors.muted, 0);
                        let invalid = r.exceeds(s.video);
                        warning |= invalid;
                        if invalid {
                            self.text(right - 94, y, 94, "— *", colors.warning, 3);
                        } else {
                            self.text(
                                right - 94,
                                y,
                                94,
                                &r.bytes.map_or_else(|| "—".to_owned(), size),
                                colors.muted,
                                3,
                            );
                        }
                        if column {
                            self.text(
                                right,
                                y,
                                96,
                                &r.extra.map_or("—".into(), size),
                                colors.muted,
                                3,
                            );
                        }
                        y += if full { 22 } else { 19 };
                        if full {
                            self.text(12, y, 140, &format!("PID {}", r.pid), colors.muted, 0);
                            y += 20;
                        }
                    }
                }
                if warning {
                    self.text(
                        12,
                        y,
                        w - 24,
                        crate::locale::tr(
                            "* Counter exceeds total VRAM usage",
                            "* Счётчик выше итога VRAM",
                        ),
                        colors.muted,
                        0,
                    );
                    y += if full { 22 } else { 19 };
                }
            }
            y
        };
        let meter = |used: Option<u64>, total: Option<u64>, y: i32, color| {
            if let (Some(n), Some(d)) = (used, total)
                && d > 0
            {
                self.rect(12, y, w - 24, 3, colors.tile);
                self.rect(
                    12,
                    y,
                    ((n.min(d) as f64 / d as f64) * (w - 24) as f64).round() as i32,
                    3,
                    color,
                );
            }
        };
        let accent = colors.accent;
        let cpu_color = section_color(
            c,
            p.extra.section_colors[2],
            c.theme.palette(c.accent).accent,
        );
        let warn = (c.temp_warn_c > 0).then_some(f64::from(c.temp_warn_c));
        let is_hot = |v: Option<f64>| warn.zip(v).is_some_and(|(limit, val)| val >= limit);
        let memory_color = |used: Option<u64>, total: Option<u64>, over: bool| {
            let pct = used
                .zip(total)
                .filter(|&(_, cap)| cap > 0)
                .map(|(u, cap)| u as f64 * 100. / cap as f64);
            if c.alerts.enabled
                && c.alerts.memory
                && (over || pct.is_some_and(|v| v >= f64::from(c.alerts.memory_pct)))
            {
                if over || pct.is_some_and(|v| v >= 98.) {
                    colors.danger
                } else {
                    colors.warning
                }
            } else {
                colors.ink
            }
        };
        let order = p.extra.block_layout(c.block_order);
        let mut drew_section = false;
        for block in order {
            match block {
                Block::Graph => {
                    if e[2] {
                        let height = if p.extra.graph_height == 0 {
                            if full { 44 } else { 34 }
                        } else {
                            p.extra.graph_height as i32
                        };
                        let max = if p.extra.graph_max == 0 {
                            frames.iter().copied().fold(16.67, f64::max)
                        } else {
                            p.extra.graph_max as f64
                        };
                        self.graph(12, y + 4, w - 24, height, frames, max, Graph::Time(accent));
                        y += height + 10;
                    }
                }
                Block::Gpu => {
                    if drew_section
                        && !strip
                        && (e[3] || (p.sensors && p.extra.sensor_fields.gpu_requested()))
                        && y > 8
                    {
                        self.rect(12, y + 4, w - 24, 1, colors.tile);
                        y += 7;
                    }
                    let before = y;
                    if !strip && e[3] {
                        y += 4;
                        self.text(12, y, 90, "GPU", colors.gpu, 1);
                        self.text(104, y, w - 116, &pct(s.gpu_busy), colors.ink, 4);
                        y += 23;
                    }
                    if p.sensors && p.extra.sensor_fields.gpu_requested() {
                        if full || !p.extra.gpu.is_empty() || (!strip && !e[3]) {
                            self.text(
                                12,
                                y,
                                w - 24,
                                if s.gpu.is_empty() {
                                    crate::locale::tr("GPU · no data", "GPU · нет данных")
                                } else {
                                    &s.gpu
                                },
                                colors.gpu,
                                0,
                            );
                            y += 22;
                        }
                        if s.telemetry.is_empty() && s.overlay_wddm.is_none() {
                            self.text(
                                12,
                                y,
                                w - 24,
                                crate::locale::tr(
                                    "GPU sensors unavailable",
                                    "Датчики GPU недоступны",
                                ),
                                colors.muted,
                                0,
                            );
                            y += 22;
                        } else {
                            let rows = gpu_sensor_rows(s, &p.extra.sensor_fields, warn, colors);
                            for row in &rows {
                                y = self.sensor_row(row, w, y);
                            }
                        }
                    }
                    drew_section |= y > before;
                }
                Block::Vram => {
                    let before = y;
                    if !strip && e[4] {
                        y += 4;
                        let vram_over = s.over_budget();
                        let label = match (s.video, s.capacity) {
                            (Some(v), Some(cap)) if cap > 0 && v <= cap => {
                                format!("VRAM  {:.0}%", v as f64 * 100. / cap as f64)
                            }
                            _ => "VRAM".to_owned(),
                        };
                        self.text(12, y, 104, &label, colors.gpu, 1);
                        self.text(
                            104,
                            y,
                            w - 116,
                            &memory(s.video, s.capacity),
                            memory_color(s.video, s.capacity, vram_over),
                            4,
                        );
                        y += 23;
                        meter(s.video, s.capacity, y, colors.gpu);
                        y += 2;
                        if p.extra.gpu_memory_breakdown.unwrap_or(true) {
                            let (shared, total) = gpu_memory_labels(s);
                            self.text(12, y, w / 2 - 12, &shared, colors.muted, 0);
                            self.text(w / 2, y, w / 2 - 12, &total, colors.gpu, 3);
                            y += 20;
                            let free = s.free_vram().map_or_else(|| "—".into(), size);
                            let delta = match s.eviction_delta {
                                None => "—".to_owned(),
                                Some(0) => "0".to_owned(),
                                Some(n) if n < 1 << 20 => {
                                    crate::locale::tr("<1 MiB", "<1 МиБ").to_owned()
                                }
                                Some(n) => size(n),
                            };
                            let pressure = s.budget_pressure();
                            self.text(
                                12,
                                y,
                                w / 2 - 12,
                                &crate::local_format!("Free {}", "Своб. {}", free),
                                colors.ink,
                                0,
                            );
                            self.text(
                                w / 2,
                                y,
                                w / 2 - 12,
                                &crate::local_format!("Evict Δ {}", "Вытесн. {}", delta),
                                if pressure {
                                    colors.warning
                                } else {
                                    colors.muted
                                },
                                3,
                            );
                            y += 20;
                            let game = s.game_memory;
                            let over = vram_over || pressure;
                            let usage = match (game.local_bytes, game.budget_bytes) {
                                (Some(used), Some(limit)) => crate::local_format!(
                                    "{:.2} / {:.2} GiB",
                                    "{:.2} / {:.2} ГиБ",
                                    used as f64 / 1073741824.,
                                    limit as f64 / 1073741824.
                                ),
                                _ => "—".to_owned(),
                            };
                            self.text(
                                12,
                                y,
                                115,
                                crate::locale::tr("App / budget", "Игра / бюджет"),
                                colors.muted,
                                0,
                            );
                            self.text(
                                128,
                                y,
                                w - 140,
                                &usage,
                                if over { colors.warning } else { colors.ink },
                                3,
                            );
                            y += 22;
                            if over {
                                self.text(
                                    12,
                                    y,
                                    w - 24,
                                    if vram_over {
                                        crate::locale::tr(
                                            "Game over VRAM budget",
                                            "Бюджет VRAM игры превышен",
                                        )
                                    } else {
                                        crate::locale::tr(
                                            "Near budget · evictions rising",
                                            "Мало запаса · растут вытеснения",
                                        )
                                    },
                                    colors.warning,
                                    0,
                                );
                                y += 20;
                            }
                        }
                    }
                    drew_section |= y > before;
                }
                Block::VideoApps => {
                    let before = y;
                    y = table(true, y);
                    if y > before {
                        drew_section = true;
                    }
                }
                Block::Cpu => {
                    if drew_section && !strip && e[6] && y > 8 {
                        self.rect(12, y + 4, w - 24, 1, colors.tile);
                        y += 7;
                    }
                    let before = y;
                    if !strip && e[6] {
                        y += 4;
                        self.text(12, y, 90, "CPU", cpu_color, 1);
                        self.text(104, y, w - 116, &pct(s.cpu), colors.ink, 4);
                        y += 23;
                    }
                    if e[6]
                        && p.extra.cpu_sensors.unwrap_or(c.current != 1)
                        && p.extra.sensor_fields.cpu_requested()
                    {
                        let fields = &p.extra.sensor_fields;
                        let mut cells: [Option<(String, u32)>; 3] = Default::default();
                        if fields.cpu_temp {
                            let hot = is_hot(s.package.celsius);
                            let name = if s.package.amd { "Tctl " } else { "" };
                            let temp = sensor_value(s.package.celsius, 0);
                            cells[0] = Some((
                                format!("{name}{temp} °C{}", if hot { " !" } else { "" }),
                                if hot { colors.danger } else { colors.muted },
                            ));
                        }
                        if fields.cpu_power {
                            let watts = sensor_value(s.package.watts, 1);
                            cells[1] = Some((
                                crate::local_format!("{watts} W", "{watts} Вт"),
                                colors.muted,
                            ));
                        }
                        if fields.cpu_throttle && s.package.throttling == Some(true) {
                            cells[2] = Some(("THROT".into(), colors.warning));
                        }
                        let row: SensorRow = fields.order[10..]
                            .iter()
                            .filter_map(|id| cells[id - 10].take())
                            .collect();
                        y = self.sensor_row(&row, w, y);
                    }
                    if !clocks.is_empty() {
                        self.text(
                            12,
                            y,
                            w - 24,
                            &crate::local_format!("{} MHz", "{} МГц", clocks.join("    ")),
                            colors.muted,
                            0,
                        );
                        y += 22;
                    }
                    if e[10] {
                        self.text(
                            12,
                            y,
                            w - 24,
                            &s.effective
                                .map_or(crate::locale::tr("Eff. —", "Эфф. —").into(), |v| {
                                    crate::local_format!("Eff. ≈ {v:.0} MHz", "Эфф. ≈ {v:.0} МГц")
                                }),
                            colors.muted,
                            0,
                        );
                        y += 22;
                    }
                    if e[11] {
                        self.graph(
                            12,
                            y + 3,
                            w - 24,
                            24,
                            &s.loads,
                            100.,
                            Graph::Utilization(if p.extra.section_colors[2] > 0 {
                                cpu_color
                            } else {
                                c.theme.palette(c.accent).gpu
                            }),
                        );
                        y += 32;
                        if p.extra.thread_labels && !s.loads.is_empty() {
                            let step = s.loads.len().div_ceil(((w - 24) / 34) as usize);
                            for n in (0..s.loads.len()).step_by(step) {
                                self.text(
                                    12 + n as i32 * (w - 24) / s.loads.len() as i32,
                                    y,
                                    36,
                                    &n.to_string(),
                                    colors.muted,
                                    0,
                                );
                            }
                            y += 20;
                        }
                    }
                    if p.extra.core_clocks {
                        self.text(
                            12,
                            y,
                            w - 24,
                            crate::locale::tr("Cores   ·   MHz", "Ядра   ·   МГц"),
                            cpu_color,
                            0,
                        );
                        y += 22;
                        let columns = ((w - 24) / 92) as usize;
                        for row in s.core_mhz.chunks(columns) {
                            for (col, (core, mhz)) in row.iter().enumerate() {
                                self.text(
                                    12 + 92 * col as i32,
                                    y,
                                    88,
                                    &format!("{core:02}  {mhz}"),
                                    colors.ink,
                                    0,
                                );
                            }
                            y += 20;
                        }
                        if s.core_mhz.is_empty() {
                            self.text(
                                12,
                                y,
                                w - 24,
                                crate::locale::tr("No data", "Нет данных"),
                                colors.muted,
                                0,
                            );
                            y += 22;
                        }
                    }
                    if y > before {
                        drew_section = true;
                    }
                }
                Block::Ram => {
                    if drew_section && !strip && e[12] && y > 8 {
                        self.rect(12, y + 4, w - 24, 1, colors.tile);
                        y += 7;
                    }
                    let before = y;
                    if !strip && e[12] {
                        y += 4;
                        self.text(12, y, 90, "RAM", colors.memory, 1);
                        self.text(
                            104,
                            y,
                            w - 116,
                            &memory(Some(s.used), Some(s.total)),
                            memory_color(Some(s.used), Some(s.total), false),
                            4,
                        );
                        y += 23;
                        meter(Some(s.used), Some(s.total), y, colors.memory);
                        y += 2;
                        if s.commit_total > 0 {
                            self.text(
                                12,
                                y + 4,
                                w - 24,
                                &format!(
                                    "Commit    {}",
                                    memory(Some(s.commit_used), Some(s.commit_total))
                                ),
                                colors.muted,
                                0,
                            );
                            y += 22;
                        }
                    }
                    if p.extra.ram_speed {
                        let rates = s
                            .ram_rates
                            .iter()
                            .map(u32::to_string)
                            .collect::<Vec<_>>()
                            .join(" / ");
                        self.text(
                            12,
                            y,
                            w - 24,
                            &if rates.is_empty() {
                                crate::locale::tr("RAM    — MT/s", "RAM    — МТ/с").to_string()
                            } else {
                                crate::local_format!("RAM    {rates} MT/s", "RAM    {rates} МТ/с")
                            },
                            colors.memory,
                            0,
                        );
                        y += 22;
                    }
                    drew_section |= y > before;
                }
                Block::RamApps => {
                    let before = y;
                    y = table(false, y);
                    if y > before {
                        drew_section = true;
                    }
                }
            }
        }
        if y == 8 {
            self.text(
                12,
                y,
                w - 24,
                crate::locale::tr("No metrics selected", "Нет выбранных показателей"),
                colors.muted,
                0,
            );
            y += 24;
        }
        (w, y + 8)
    }
}
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteObject(self.icons);
            for f in self.fonts.into_iter().flatten() {
                DeleteObject(f);
            }
            if let Some(custom) = self.custom_font.borrow_mut().1.take() {
                for f in custom {
                    DeleteObject(f);
                }
            }
            DeleteDC(self.dc);
        }
    }
}
fn sensor_value(value: Option<f64>, precision: usize) -> String {
    value.map_or("—".into(), |v| format!("{v:.precision$}"))
}
type SensorRow = Vec<(String, u32)>;
fn gpu_sensor_rows(
    s: &Snapshot,
    f: &SensorFields,
    warn: Option<f64>,
    colors: Palette,
) -> Vec<SensorRow> {
    let absent = crate::intel::Sensors::default();
    let source = |id: usize| {
        if f.wddm[id] && s.telemetry != "WDDM" {
            s.overlay_wddm.as_ref().unwrap_or(&absent)
        } else {
            &s.sensors
        }
    };
    let hot = |v: Option<f64>| warn.zip(v).is_some_and(|(limit, val)| val >= limit);
    let mut cells: [Option<(String, u32)>; 10] = Default::default();
    let wddm = s.telemetry == "WDDM";
    let t = source(0);
    if f.gpu_temp {
        cells[0] = Some((
            format!(
                "{} °C{}",
                sensor_value(t.core_c, 0),
                if hot(t.core_c) { " !" } else { "" }
            ),
            if hot(t.core_c) {
                colors.danger
            } else {
                colors.muted
            },
        ));
    }
    let t = source(2);
    if f.gpu_clock {
        let clock = sensor_value(t.core_mhz, 0);
        cells[2] = Some((
            if wddm || f.wddm[2] {
                crate::local_format!("Node 0 {clock} MHz", "Узел 0 {clock} МГц")
            } else {
                crate::local_format!("{clock} MHz", "{clock} МГц")
            },
            colors.muted,
        ));
    }
    let t = source(3);
    if f.gpu_power {
        let watts = sensor_value(t.gpu_watts, 0);
        let power = if wddm || f.wddm[3] {
            crate::local_format!(
                "Power {}%",
                "Мощность {}%",
                sensor_value(t.power_percent, 1)
            )
        } else {
            crate::local_format!("{watts} W", "{watts} Вт")
        };
        cells[3] = Some((power, colors.muted));
    }
    let t = source(9);
    if f.gpu_throttle && !t.throttle.is_empty() {
        cells[9] = Some((t.throttle.into(), colors.warning));
    }
    let t = source(4);
    if f.memory_temp {
        cells[4] = Some((
            format!(
                "VRAM {} °C{}",
                sensor_value(t.memory_c, 0),
                if hot(t.memory_c) { " !" } else { "" }
            ),
            if hot(t.memory_c) {
                colors.danger
            } else {
                colors.muted
            },
        ));
    }
    let t = source(5);
    if f.memory_clock {
        let clock = sensor_value(t.memory_mhz, 0);
        cells[5] = Some((
            if f.memory_temp && f.order.windows(2).any(|pair| pair == [4, 5]) {
                crate::local_format!("{clock} MHz", "{clock} МГц")
            } else {
                crate::local_format!("VRAM {clock} MHz", "VRAM {clock} МГц")
            },
            colors.muted,
        ));
    }
    let t = source(1);
    if f.gpu_hotspot {
        cells[1] = Some((
            format!(
                "Hotspot {} °C{}",
                sensor_value(t.hotspot_c, 0),
                if hot(t.hotspot_c) { " !" } else { "" }
            ),
            if hot(t.hotspot_c) {
                colors.danger
            } else {
                colors.muted
            },
        ));
    }
    let t = source(8);
    if f.voltage {
        let voltage = t.voltage_mv.map_or("—".into(), |v| v.to_string());
        cells[8] = Some((
            if wddm || f.wddm[8] {
                crate::local_format!("Node 0 {voltage} mV", "Узел 0 {voltage} мВ")
            } else {
                crate::local_format!("{voltage} mV", "{voltage} мВ")
            },
            colors.muted,
        ));
    }
    let t = source(6);
    if f.fan_rpm && (f.wddm[6] || !t.fans.is_empty() || !f.fan_percent || t.fan_percent.is_none()) {
        let rpm = if t.fans.is_empty() {
            "—".into()
        } else {
            t.fans
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(" / ")
        };
        cells[6] = Some((
            crate::local_format!("{rpm} RPM", "{rpm} об/мин"),
            colors.muted,
        ));
    }
    let t = source(7);
    if f.fan_percent && (f.wddm[6] || t.fan_percent.is_some() || !f.fan_rpm) {
        let percent = t.fan_percent.map_or("—".into(), |v| v.to_string());
        cells[7] = Some((
            crate::local_format!("Fan {percent}%", "Вент. {percent}%"),
            colors.muted,
        ));
    }
    // Only adjacent values of the same kind share a line.
    let groups = [0, 2, 0, 0, 1, 1, 3, 3, 2, 0];
    let mut rows: Vec<SensorRow> = Vec::new();
    let mut previous = None;
    for &id in &f.order[..10] {
        if let Some(cell) = cells[id].take() {
            if previous == Some(groups[id])
                && let Some(row) = rows.last_mut()
            {
                row.push(cell);
            } else {
                rows.push(vec![cell]);
            }
            previous = Some(groups[id]);
        }
    }
    rows
}

// Compare like units. The combined value can legitimately exceed the
// dedicated capacity; only dedicated usage belongs on the VRAM meter.
fn gpu_memory_labels(s: &Snapshot) -> (String, String) {
    let amount = |bytes: Option<u64>| {
        bytes.map_or_else(
            || "—".into(),
            |n| {
                if n > 0 && n < 1073741824 {
                    size(n)
                } else {
                    crate::local_format!("{:.1} GiB", "{:.1} ГиБ", n as f64 / 1073741824.)
                }
            },
        )
    };
    (
        crate::local_format!("Shared {}", "Из ОЗУ {}", amount(s.gpu_shared)),
        crate::local_format!("Total {}", "Всего {}", amount(s.gpu_memory_total())),
    )
}
fn size(b: u64) -> String {
    if b >= 1 << 30 {
        crate::local_format!("{:.2} GiB", "{:.2} ГиБ", b as f64 / 1073741824.)
    } else {
        crate::local_format!("{:.1} MiB", "{:.1} МиБ", b as f64 / 1048576.)
    }
}
fn pct(v: Option<f64>) -> String {
    v.map_or("—".into(), |v| format!("{v:.0}%"))
}
fn memory(v: Option<u64>, cap: Option<u64>) -> String {
    match (v, cap) {
        (Some(v), Some(c)) if c > 0 => crate::local_format!(
            "{:.1} / {:.1} GiB",
            "{:.1} / {:.1} ГиБ",
            v as f64 / 1073741824.,
            c as f64 / 1073741824.
        ),
        (Some(v), _) if v > 0 => size(v),
        _ => "—".into(),
    }
}
// CSV bins contain equal frame counts, not equal elapsed durations.
// Use the same time coordinate for curves, markers, comparison and hit testing.
fn time_fraction(s: &crate::analysis::SessionData, idx: usize) -> f64 {
    if s.bins.len() <= 1 || s.duration_s <= 0. {
        return 0.5;
    }
    (s.bins[idx].t_s / s.duration_s).clamp(0., 1.)
}
fn plot_x(idx: usize, session: &crate::analysis::SessionData, left: i32, width: i32) -> i32 {
    left + (time_fraction(session, idx) * f64::from(width - 1)).round() as i32
}
fn plot_y(value: f64, vmax: f64, top: i32, height: i32) -> i32 {
    if vmax <= 0.0 || height <= 1 {
        return top + height - 1;
    }
    top + height - 1 - ((value / vmax).clamp(0.0, 1.0) * (height - 1) as f64).round() as i32
}
unsafe fn fill_rect_px(dc: HDC, r: RECT, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(rgb(color));
        FillRect(dc, &r, brush);
        DeleteObject(brush);
    }
}
unsafe fn fill_area(
    dc: HDC,
    area: RECT,
    session: &crate::analysis::SessionData,
    vmax: f64,
    color: u32,
    values: &[Option<f64>],
) {
    let width = area.right - area.left;
    let height = area.bottom - area.top;
    if vmax <= 0.0 || values.is_empty() || width <= 0 || height <= 0 {
        return;
    }
    unsafe {
        let brush = CreateSolidBrush(rgb(color));
        if values.len() == 1 {
            if let Some(v) = values[0].filter(|v| v.is_finite()) {
                let py = plot_y(v, vmax, area.top, height);
                FillRect(
                    dc,
                    &RECT {
                        left: area.left,
                        top: py,
                        right: area.right,
                        bottom: area.bottom,
                    },
                    brush,
                );
            }
            DeleteObject(brush);
            return;
        }
        for i in 0..values.len() - 1 {
            let (Some(v0), Some(v1)) = (
                values[i].filter(|v| v.is_finite()),
                values[i + 1].filter(|v| v.is_finite()),
            ) else {
                continue;
            };
            let x0 = plot_x(i, session, area.left, width);
            let x1 = plot_x(i + 1, session, area.left, width).min(area.right);
            let y0 = plot_y(v0, vmax, area.top, height);
            let y1 = plot_y(v1, vmax, area.top, height);
            let span = (x1 - x0).max(1) as f64;
            for px in x0..=x1.min(area.right - 1) {
                let t = (px - x0) as f64 / span;
                let py = ((y0 as f64) + ((y1 - y0) as f64) * t).round() as i32;
                FillRect(
                    dc,
                    &RECT {
                        left: px,
                        top: py.clamp(area.top, area.bottom),
                        right: px + 1,
                        bottom: area.bottom,
                    },
                    brush,
                );
            }
        }
        DeleteObject(brush);
    }
}
unsafe fn stroke_series(
    dc: HDC,
    area: RECT,
    session: &crate::analysis::SessionData,
    vmax: f64,
    stroke: i32,
    color: u32,
    values: &[Option<f64>],
) {
    let width = area.right - area.left;
    let height = area.bottom - area.top;
    if vmax <= 0.0 || values.is_empty() || width <= 0 || height <= 0 {
        return;
    }
    unsafe {
        let pen = CreatePen(PS_SOLID, stroke.max(1), rgb(color));
        let old = SelectObject(dc, pen);
        let mut pts = Vec::with_capacity(values.len());
        let flush = |pts: &mut Vec<POINT>| {
            if pts.len() >= 2 {
                Polyline(dc, pts.as_ptr(), pts.len() as i32);
            } else if let Some(&p) = pts.first() {
                fill_rect_px(
                    dc,
                    RECT {
                        left: p.x - 1,
                        top: p.y - 1,
                        right: p.x + 2,
                        bottom: p.y + 2,
                    },
                    color,
                );
            }
            pts.clear();
        };
        for (i, item) in values.iter().enumerate() {
            if let Some(v) = item.filter(|v| v.is_finite()) {
                pts.push(POINT {
                    x: plot_x(i, session, area.left, width),
                    y: plot_y(v, vmax, area.top, height),
                });
            } else {
                flush(&mut pts);
            }
        }
        flush(&mut pts);
        SelectObject(dc, old);
        DeleteObject(pen);
    }
}
pub enum Action {
    Update,
    SensorPage,
    Diagnostic,
    Benchmarks,
    OpenBenchmarks,
    Apply,
    Cancel,
    SaveAndClose,
    None,
}
pub fn benchmark_drag(x: i32, y: i32) -> bool {
    (0..48).contains(&y)
        && !((12..42).contains(&y)
            && ((20..150).contains(&x)
                || (160..200).contains(&x)
                || (406..446).contains(&x)
                || (458..578).contains(&x)
                || (588..710).contains(&x)
                || (720..858).contains(&x)))
}

fn footer(x: i32, y: i32) -> Action {
    match (x, y) {
        (20..212, 590..626) => Action::SaveAndClose,
        (224..416, 590..626) => Action::Cancel,
        (428..620, 590..626) => Action::Apply,
        _ => Action::None,
    }
}
fn nearest_bin(s: &crate::analysis::SessionData, fraction: f64) -> usize {
    let t = s.duration_s * fraction.clamp(0., 1.);
    let i = s.bins.partition_point(|b| b.t_s < t);
    if i == 0 {
        0
    } else if i == s.bins.len() || t - s.bins[i - 1].t_s <= s.bins[i].t_s - t {
        i - 1
    } else {
        i
    }
}

pub fn benchmarks_hover(state: &mut crate::analysis::AnalyzerState, x: i32, y: i32) -> bool {
    if state.pinned {
        return false;
    }
    chart_position(state, x, y)
}
fn chart_position(state: &mut crate::analysis::AnalyzerState, x: i32, y: i32) -> bool {
    if (68..634).contains(&x) && ((140..380).contains(&y) || (438..592).contains(&y)) {
        let Some(session) = state.session.as_ref().filter(|s| !s.bins.is_empty()) else {
            return false;
        };
        state.set_cursor(nearest_bin(session, f64::from(x - 68) / 565.));
        return true;
    }
    false
}

pub fn benchmarks_click(state: &mut crate::analysis::AnalyzerState, x: i32, y: i32) -> Action {
    if (12..42).contains(&y) {
        return match x {
            20..150 => {
                state.active = false;
                state.revision = state.revision.wrapping_add(1);
                Action::None
            }
            160..200 => {
                state.step_session(-1);
                Action::None
            }
            406..446 => {
                state.step_session(1);
                Action::None
            }
            458..578 => {
                state.toggle_compare();
                Action::None
            }
            588..710 => Action::Benchmarks,
            720..858 => Action::OpenBenchmarks,
            _ => Action::None,
        };
    }
    if (522..634).contains(&x) && (403..427).contains(&y) {
        state.toggle_chart_mode();
        return Action::None;
    }
    if (32..196).contains(&x) && (112..136).contains(&y) {
        state.metric = state.metric.next();
        state.revision = state.revision.wrapping_add(1);
        return Action::None;
    }
    if chart_position(state, x, y) {
        state.toggle_pin();
        return Action::None;
    }
    if (680..932).contains(&x) && (528..590).contains(&y) && (y - 528) % 32 < 28 {
        let row = ((y - 528) / 32) as usize;
        if let Some(bin_idx) = state
            .session
            .as_ref()
            .and_then(|s| s.events.get(row))
            .map(|e| e.bin_index)
        {
            state.set_cursor(bin_idx);
            if !state.pinned {
                state.toggle_pin();
            }
        }
    }
    Action::None
}
pub const MENU: (i32, i32) = (976, 646);
// The same logical positions drive painting, pointer hit-testing and tests.
// Indices 0..14 retain the on-disk order of older profiles.
const CONTROLS: [(i32, i32); 16] = [
    (20, 130),
    (20, 158),
    (20, 186),
    (20, 273),
    (20, 301),
    (20, 329),
    (330, 130),
    (330, 158),
    (330, 186),
    (330, 214),
    (330, 242),
    (330, 270),
    (330, 329),
    (330, 357),
    (20, 214),
    (20, 357),
];
fn sensor_position(index: usize) -> (i32, i32) {
    if index < 10 {
        (20, 154 + index as i32 * 32)
    } else {
        (330, 154 + (index - 10) as i32 * 32)
    }
}
fn sensor_options(f: &SensorFields) -> [(&'static str, bool); 13] {
    [
        (
            crate::locale::tr("Core temperature", "Температура ядра"),
            f.gpu_temp,
        ),
        ("Hotspot", f.gpu_hotspot),
        (crate::locale::tr("Core clock", "Частота ядра"), f.gpu_clock),
        (crate::locale::tr("Power", "Потребление"), f.gpu_power),
        (
            crate::locale::tr("VRAM temperature", "Температура VRAM"),
            f.memory_temp,
        ),
        (
            crate::locale::tr("VRAM clock", "Частота VRAM"),
            f.memory_clock,
        ),
        (crate::locale::tr("Fan RPM", "Вентиляторы · RPM"), f.fan_rpm),
        (
            crate::locale::tr("Fan speed %", "Вентиляторы · %"),
            f.fan_percent,
        ),
        (crate::locale::tr("Voltage", "Напряжение"), f.voltage),
        (
            crate::locale::tr("Throttling reason", "Причина троттлинга"),
            f.gpu_throttle,
        ),
        (crate::locale::tr("Temperature", "Температура"), f.cpu_temp),
        (crate::locale::tr("Power", "Потребление"), f.cpu_power),
        (
            crate::locale::tr("Thermal throttling", "Тепловой троттлинг"),
            f.cpu_throttle,
        ),
    ]
}
fn toggle_sensor(f: &mut SensorFields, index: usize) {
    let flag = match index {
        0 => &mut f.gpu_temp,
        1 => &mut f.gpu_hotspot,
        2 => &mut f.gpu_clock,
        3 => &mut f.gpu_power,
        4 => &mut f.memory_temp,
        5 => &mut f.memory_clock,
        6 => &mut f.fan_rpm,
        7 => &mut f.fan_percent,
        8 => &mut f.voltage,
        9 => &mut f.gpu_throttle,
        10 => &mut f.cpu_temp,
        11 => &mut f.cpu_power,
        12 => &mut f.cpu_throttle,
        _ => return,
    };
    *flag = !*flag;
}
fn section_color(c: &Config, choice: u8, inherit: u32) -> u32 {
    if choice == 0 {
        inherit
    } else {
        c.theme.palette(choice - 1).accent
    }
}
fn next_value<T: Copy + PartialEq>(options: &[T], current: T) -> T {
    let i = options.iter().position(|v| *v == current).unwrap_or(0);
    options[(i + 1) % options.len()]
}
fn options(p: &Layout, full: bool) -> [(&'static str, String); 16] {
    let e = &p.extra;
    let flag = |on: bool| {
        if on {
            crate::locale::tr("On", "Вкл").to_owned()
        } else {
            crate::locale::tr("Off", "Выкл").to_owned()
        }
    };
    let ms = |x: u16, default: &str| {
        if x == 0 {
            default.to_owned()
        } else {
            crate::local_format!("{x} ms", "{x} мс")
        }
    };
    let rows = |n: usize| {
        if n == 0 {
            crate::local_format!("Default {}", "Общ. {}", p.rows)
        } else {
            n.to_string()
        }
    };
    [
        (crate::locale::tr("Clock", "Часы"), flag(e.clock)),
        (crate::locale::tr("Battery", "Батарея"), flag(e.battery)),
        (
            crate::locale::tr("Thread labels", "Подписи потоков"),
            flag(e.thread_labels),
        ),
        (
            crate::locale::tr("Core clocks", "Частоты ядер"),
            flag(e.core_clocks),
        ),
        (
            crate::locale::tr("Stutter threshold", "Порог статтера"),
            ms(e.stutter_ms, crate::locale::tr("Off", "Выкл")),
        ),
        (
            crate::locale::tr("Graph range", "Шкала графика"),
            ms(e.graph_max, crate::locale::tr("Auto", "Авто")),
        ),
        (
            crate::locale::tr("Graph height", "Высота графика"),
            format!(
                "{} px",
                if e.graph_height == 0 {
                    44
                } else {
                    e.graph_height
                }
            ),
        ),
        (
            crate::locale::tr("FPS statistics", "Статистика FPS"),
            flag(p.lows),
        ),
        (
            crate::locale::tr("VRAM rows", "Строк VRAM"),
            rows(e.gpu_rows),
        ),
        (
            crate::locale::tr("Shared GPU memory", "Общая GPU"),
            flag(e.shared.unwrap_or(full)),
        ),
        (
            crate::locale::tr("VRAM share", "Доля VRAM"),
            flag(e.gpu_percent.unwrap_or(full)),
        ),
        (crate::locale::tr("RAM rows", "Строк RAM"), rows(e.ram_rows)),
        (
            crate::locale::tr("RAM commit", "Коммит RAM"),
            flag(e.commit.unwrap_or(full)),
        ),
        (
            crate::locale::tr("RAM share", "Доля RAM"),
            flag(e.ram_percent.unwrap_or(full)),
        ),
        ("AVG FPS", flag(p.lows && !e.hide_avg)),
        (
            crate::locale::tr("FPS lows", "Низкие FPS"),
            match (!p.lows || e.hide_one, !p.lows || e.hide_tenth) {
                (false, false) => crate::locale::tr("Both", "Оба"),
                (true, false) => crate::locale::tr("0.1%", "0,1%"),
                (false, true) => "1%",
                (true, true) => crate::locale::tr("Off", "Выкл"),
            }
            .into(),
        ),
    ]
}
enum StatField {
    Avg,
    One,
    Tenth,
    CycleLows,
}

fn stat_field(p: &mut Layout, field: StatField) {
    // Older profiles have a master switch. Enabling one field starts from
    // the visible selection, including when that switch masked all three.
    let e = &mut p.extra;
    if !p.lows {
        (e.hide_avg, e.hide_one, e.hide_tenth) = (true, true, true);
    }
    match field {
        StatField::Avg => e.hide_avg = !e.hide_avg,
        StatField::One => e.hide_one = !e.hide_one,
        StatField::Tenth => e.hide_tenth = !e.hide_tenth,
        StatField::CycleLows => {
            (e.hide_one, e.hide_tenth) = next_value(
                &[(false, false), (false, true), (true, false), (true, true)],
                (e.hide_one, e.hide_tenth),
            )
        }
    }
    p.lows = !(e.hide_one && e.hide_tenth && e.hide_avg);
}
fn adjust(p: &mut Layout, id: usize, full: bool) {
    let e = &mut p.extra;
    let flip = |v: &mut Option<bool>| *v = Some(!v.unwrap_or(full));
    match id {
        0 => e.clock = !e.clock,
        1 => e.battery = !e.battery,
        2 => {
            e.thread_labels = !e.thread_labels;
            if e.thread_labels {
                p.enabled[11] = true;
            }
        }
        3 => e.core_clocks = !e.core_clocks,
        4 => e.stutter_ms = next_value(&THRESHOLDS, e.stutter_ms),
        5 => e.graph_max = next_value(&LIMITS, e.graph_max),
        6 => e.graph_height = next_value(&HEIGHTS, e.graph_height),
        7 => {
            p.lows = !p.lows;
            if p.lows && e.hide_avg && e.hide_one && e.hide_tenth {
                (e.hide_avg, e.hide_one, e.hide_tenth) = (false, false, false);
            }
        }
        8 => e.gpu_rows = (e.gpu_rows + 1) % 11,
        9 => flip(&mut e.shared),
        10 => flip(&mut e.gpu_percent),
        11 => e.ram_rows = (e.ram_rows + 1) % 11,
        12 => flip(&mut e.commit),
        13 => flip(&mut e.ram_percent),
        14 => stat_field(p, StatField::Avg),
        15 => stat_field(p, StatField::CycleLows),
        _ => {}
    }
}
#[cfg(test)]
fn click(c: &mut Config, x: i32, y: i32) -> Action {
    menu_click(c, x, y, false)
}
const BLOCK_TOP: i32 = 140;
const BLOCK_STEP: i32 = 53;
fn block_at(y: i32) -> Option<usize> {
    let offset = y - BLOCK_TOP;
    ((0..7 * BLOCK_STEP).contains(&offset) && offset % BLOCK_STEP < 45)
        .then_some((offset / BLOCK_STEP) as usize)
}
fn move_block(c: &mut Config, from: usize, to: usize) {
    if from == to {
        return;
    }
    let extra = &mut c.layouts[c.current].extra;
    let mut order = extra.block_layout(c.block_order);
    if from < to {
        order[from..=to].rotate_left(1);
    } else {
        order[to..=from].rotate_right(1);
    }
    extra.blocks = Some(order);
}
pub fn drag_block(c: &mut Config, y: i32) {
    if let Some(from) = c.dragging
        && let Some(to) = block_at(y)
    {
        move_block(c, from, to);
        c.dragging = Some(to);
    }
}
pub fn menu_click(c: &mut Config, x: i32, y: i32, advanced: bool) -> Action {
    c.listening = None;
    if y >= 590 {
        return footer(x, y);
    }
    if !(0..640).contains(&x) {
        return Action::None;
    }
    if !advanced
        && !c.general
        && !c.sensor_page
        && (436..620).contains(&x)
        && (550..581).contains(&y)
    {
        c.sensor_page = true;
        c.edit_blocks = true;
        c.edit_rows = false;
        return Action::SensorPage;
    }
    if c.general && c.alerts_page && y < 590 {
        if (58..90).contains(&y) {
            match x {
                20..122 => c.alerts_page = false,
                380..492 => c.alerts.enabled = !c.alerts.enabled,
                500..620 => c.alerts.repeat_min = next_value(&REPEAT_MINUTES, c.alerts.repeat_min),
                _ => {}
            }
        }
        if (20..620).contains(&x) && (104..500).contains(&y) && (y - 104) % 102 < 90 {
            let card = (y - 104) / 102;
            let local_y = (y - 104) % 102;
            match card {
                0 => {
                    if (10..40).contains(&local_y) && (294..418).contains(&x) {
                        c.alerts.gpu_temp_c = next_value(&GPU_TEMP_ALERTS, c.alerts.gpu_temp_c);
                    } else if (10..40).contains(&local_y) && (426..550).contains(&x) {
                        c.alerts.cpu_temp_c = next_value(&CPU_TEMP_ALERTS, c.alerts.cpu_temp_c);
                    } else {
                        c.alerts.overheat = !c.alerts.overheat;
                    }
                }
                1 => c.alerts.throttling = !c.alerts.throttling,
                2 => {
                    if (10..40).contains(&local_y) && (382..550).contains(&x) {
                        c.alerts.memory_pct = next_value(&MEMORY_ALERTS, c.alerts.memory_pct);
                    } else {
                        c.alerts.memory = !c.alerts.memory;
                    }
                }
                _ => {
                    if (10..40).contains(&local_y) && (382..550).contains(&x) {
                        c.alerts.battery_pct = next_value(&BATTERY_ALERTS, c.alerts.battery_pct);
                    } else {
                        c.alerts.battery = !c.alerts.battery;
                    }
                }
            }
        }
        return Action::None;
    }
    if c.general && y < 590 {
        if (59..93).contains(&y) {
            match x {
                20..206 => c.language = c.language.next(),
                214..394 => c.theme = c.theme.next(),
                402..620 => match (c.font_family.as_str(), c.system_font) {
                    ("", false) => c.system_font = true,
                    ("", true) => c.font_family = "Consolas".to_owned(),
                    ("Consolas", _) => {
                        c.font_family = "Bahnschrift".to_owned();
                        c.system_font = true;
                    }
                    _ => {
                        c.font_family.clear();
                        c.system_font = false;
                    }
                },
                _ => {}
            }
        }
        if (20..620).contains(&x) && (100..492).contains(&y) && (y - 100) % 98 < 88 {
            match (y - 100) / 98 {
                0 => c.everywhere = !c.everywhere,
                1 => {
                    c.bindings[1] = None;
                    c.hide_key = (c.hide_key + 1) % 3;
                }
                2 => c.startup = !c.startup,
                _ => c.elevate = !c.elevate,
            }
        }
        if (494..526).contains(&y) {
            match x {
                20..214 => c.accent = (c.accent + 1) % 5,
                223..417 => c.temp_warn_c = next_value(&TEMP_WARNS, c.temp_warn_c),
                426..620 => c.block_order = (c.block_order + 1) % 6,
                _ => {}
            }
        }
        if (531..559).contains(&y) {
            match x {
                223..417 => c.alerts_page = true,
                426..620 => c.fps_limit = next_value(&FPS_LIMITS, c.fps_limit),
                _ => {}
            }
        }
        return Action::None;
    }
    if !advanced && !c.sensor_page && (478..530).contains(&y) {
        let p = &mut c.layouts[c.current];
        match x {
            20..212 => stat_field(p, StatField::One),
            224..416 => stat_field(p, StatField::Tenth),
            428..620 => {
                p.extra.frame_generation = next_value(
                    &[0, 1, 2, 3, 4, 5, 6, -2, -3, -4, -5, -6],
                    p.extra.frame_generation,
                )
            }
            _ => {}
        }
        return Action::None;
    }
    if c.sensor_page && y < 590 {
        if (58..94).contains(&y) && (20..620).contains(&x) && (x - 20) % 204 < 192 {
            c.current = ((x - 20) / 204) as usize;
            return Action::None;
        }
        if c.edit_blocks {
            if let Some(pos) = block_at(y) {
                match x {
                    20..496 => c.dragging = Some(pos),
                    502..548 if pos > 0 => move_block(c, pos, pos - 1),
                    558..604 if pos < 6 => move_block(c, pos, pos + 1),
                    _ => {}
                }
            } else if (516..552).contains(&y) {
                match x {
                    20..208 => c.edit_blocks = false,
                    354..620 => c.layouts[c.current].extra.blocks = None,
                    _ => {}
                }
            }
            return Action::None;
        }
        if !c.edit_rows && (330..610).contains(&x) && (554..584).contains(&y) {
            c.edit_blocks = true;
            return Action::None;
        }
        let current = c.current;
        let p = &mut c.layouts[current];
        if c.edit_rows {
            let f = &mut p.extra.sensor_fields;
            if (108..524).contains(&y) && (y - 108) % 32 < 26 {
                let pos = ((y - 108) / 32) as usize;
                let id = f.order[pos];
                match x {
                    294..408 if SensorFields::WDDM_IDS.contains(&id) && p.extra.driver != 1 => {
                        f.wddm[id] = !f.wddm[id]
                    }
                    422..462 if pos != 0 && pos != 10 => f.order.swap(pos, pos - 1),
                    470..510 if pos != 9 && pos != 12 => f.order.swap(pos, pos + 1),
                    564..608 => toggle_sensor(f, id),
                    _ => {}
                }
            } else if (525..559).contains(&y) {
                match x {
                    20..202 => c.edit_rows = false,
                    430..612 => f.order = SensorFields::ORDER,
                    _ => {}
                }
            }
            return Action::None;
        }
        if (330..610).contains(&x) && (516..548).contains(&y) {
            c.edit_rows = true;
            return Action::None;
        }
        if (106..146).contains(&y) {
            if (20..310).contains(&x) {
                p.sensors = !p.sensors;
            }
            if (330..620).contains(&x) {
                let enabled = p.enabled[6] && p.extra.cpu_sensors.unwrap_or(current != 1);
                p.enabled[6] |= !enabled;
                p.extra.cpu_sensors = Some(!enabled);
            }
        }
        for index in 0..13 {
            let (left, top) = sensor_position(index);
            if (left..left + 290).contains(&x) && (top..top + 24).contains(&y) {
                toggle_sensor(&mut p.extra.sensor_fields, index);
                return Action::None;
            }
        }
        if (20..310).contains(&x) {
            if (500..524).contains(&y) {
                p.extra.display_latency = !p.extra.display_latency;
            }
            if (527..551).contains(&y) {
                p.extra.input_latency = !p.extra.input_latency;
            }
        }
        if (496..608).contains(&x) && (310..340).contains(&y) {
            p.extra.overlay_width = next_value(&[0, 340, 400, 480], p.extra.overlay_width);
        }
        for (index, shade) in p.extra.section_colors.iter_mut().enumerate() {
            let top = 350 + index as i32 * 42;
            if (430..608).contains(&x) && (top..top + 32).contains(&y) {
                *shade = (*shade + 1) % 6;
            }
        }
        return Action::None;
    }
    if advanced && (548..580).contains(&y) && (20..414).contains(&x) {
        let layout = &mut c.layouts[c.current];
        let enable = !layout.enabled[6] || !layout.extra.cpu_sensors.unwrap_or(c.current != 1);
        layout.extra.cpu_sensors = Some(enable);
        if enable {
            layout.enabled[6] = true;
        }
        return Action::None;
    }
    if advanced && (548..580).contains(&y) && (426..620).contains(&x) {
        let e = &mut c.layouts[c.current].extra;
        e.ram_speed = !e.ram_speed;
        return Action::None;
    }
    if advanced && (463..495).contains(&y) && (184..456).contains(&x) {
        let mut choices = adapters().into_values().map(|d| d.0).collect::<Vec<_>>();
        choices.sort();
        choices.insert(0, String::new());
        let p = &mut c.layouts[c.current].extra;
        let i = choices
            .iter()
            .position(|v| *v == p.gpu)
            .map_or(0, |n| (n + 1) % choices.len());
        p.gpu = choices[i].clone();
        return Action::None;
    }
    if advanced && (463..495).contains(&y) && (464..620).contains(&x) {
        let count = crate::viewport::monitor_count().clamp(1, 8);
        let m = &mut c.layouts[c.current].extra.monitor;
        *m = (*m + 1) % (count + 1);
        return Action::None;
    }
    if advanced && (505..537).contains(&y) && (184..620).contains(&x) && (x - 184) % 88 < 84 {
        c.layouts[c.current].extra.driver = ((x - 184) / 88) as u8;
        return Action::None;
    }
    if advanced && (100..470).contains(&y) {
        if (20..620).contains(&x) && (x - 20) % 310 < 290 && y >= 110 && (y - 110) % 44 < 32 {
            let id = ((x - 20) / 310 * 8 + (y - 110) / 44) as usize;
            if (y - 110) / 44 < 8 {
                adjust(&mut c.layouts[c.current], id, c.current == 2);
            }
        }
        return Action::None;
    }
    let p = &mut c.layouts[c.current];
    if let Some(id) = CONTROLS
        .iter()
        .position(|&(a, b)| (a..a + 290).contains(&x) && (b..b + 24).contains(&y))
    {
        match id {
            0 if (170..262).contains(&x) => p.readout_ms = next_value(&READOUT_MS, p.readout_ms),
            2 if (170..262).contains(&x) => {
                p.graph_seconds = next_value(&GRAPH_SECONDS, p.graph_seconds)
            }
            4 if (170..262).contains(&x) => {
                p.extra.gpu_memory_breakdown =
                    Some(!p.extra.gpu_memory_breakdown.unwrap_or(c.current != 1));
            }
            5 if (170..262).contains(&x) => p.extra.show_compositors = !p.extra.show_compositors,
            14 => adjust(p, 14, c.current == 2),
            15 => p.sensors = !p.sensors,
            _ => p.enabled[id] = !p.enabled[id],
        }
        return Action::None;
    }
    let x = x - 20;
    if !(0..600).contains(&x) {
        return Action::None;
    }
    match y {
        58..94 if x % 204 < 192 => c.current = (x / 204) as usize,
        430..462 if x % 152 < 144 => {
            let d = if x % 152 < 72 { -1 } else { 1 };
            match x / 152 {
                0 => p.rows = (p.rows as i32 + d).clamp(1, 10) as usize,
                1 => p.scale = (p.scale as i32 + d * 10).clamp(70, 160) as u32,
                2 => p.opacity = (p.opacity as i32 + d * 5).clamp(30, 100) as u8,
                _ => (p.right, p.bottom) = (!p.bottom, p.right),
            }
        }
        _ => {}
    }
    Action::None
}
#[test]
fn generation_button_cycles_only_the_selected_profile() {
    let mut c = Config::default();
    let initial = c.clone();
    for mode in [1, 2, 3, 4, 5, 6, -2, -3, -4, -5, -6, 0] {
        click(&mut c, 510, 504);
        assert_eq!(c.layouts[0].extra.frame_generation, mode);
        assert_eq!(c.layouts[0].lows, initial.layouts[0].lows);
    }
    assert_eq!(c.layouts, initial.layouts);
}

#[test]
fn profile_speed_buttons_are_independent_from_switches() {
    let mut c = Config::default();
    let old = c.clone();
    click(&mut c, 204, 138);
    click(&mut c, 204, 193);
    assert_eq!(c.layouts[0].readout_ms, 500);
    assert_eq!(c.layouts[0].graph_seconds, 6);
    assert_eq!(c.layouts[0].enabled, old.layouts[0].enabled);
    assert_eq!(c.layouts[1..], old.layouts[1..]);
    for _ in 0..3 {
        click(&mut c, 204, 138);
    }
    for _ in 0..2 {
        click(&mut c, 204, 193);
    }
    assert_eq!(c, old);
}
#[test]
fn average_fps_is_independent_of_lows_and_profile() {
    let mut c = Config::default();
    let mut stats = crate::benchmark::Statistics::default();
    stats.update(&[5., 15.], true);
    for i in 0..3 {
        c.current = i;
        let originally_on = c.layouts[i].lows;
        click(&mut c, 290, 224);
        let p = &c.layouts[i];
        assert!(p.lows);
        let label = stats.selected(&p.extra);
        if originally_on {
            assert!(label.starts_with("1%") && !label.contains("AVG"));
        } else {
            assert_eq!(label, "AVG 100");
        }
        menu_click(&mut c, 380, 385, true);
        assert_eq!(c.layouts[i].lows, originally_on);
        if !originally_on {
            menu_click(&mut c, 380, 428, true);
            assert!(c.layouts[i].lows);
            assert!(!stats.selected(&c.layouts[i].extra).contains("AVG"));
        }
    }
}

#[test]
fn click_targets_match_every_profile() {
    let mut c = Config::default();
    for i in 0..3 {
        click(&mut c, 35 + 204 * i, 70);
        assert_eq!(c.current, i as usize);
        for (id, (x, y)) in CONTROLS.iter().copied().enumerate() {
            let mut expected = c.clone();
            let p = &mut expected.layouts[i as usize];
            match id {
                14 if p.lows => p.extra.hide_avg = true,
                14 => {
                    p.lows = true;
                    p.extra.hide_one = true;
                    p.extra.hide_tenth = true;
                }
                15 => p.sensors = !p.sensors,
                _ => p.enabled[id] = !p.enabled[id],
            }
            click(&mut c, x + 271, y + 8);
            assert_eq!(c, expected);
        }
    }
    assert!(matches!(click(&mut c, 100, 610), Action::SaveAndClose));
    assert!(matches!(click(&mut c, 500, 610), Action::Apply));
    assert!(matches!(click(&mut c, 301, 610), Action::Cancel));
    for expected in [(true, false), (true, true), (false, true), (false, false)] {
        click(&mut c, 520, 440);
        assert_eq!((c.layouts[2].right, c.layouts[2].bottom), expected);
    }
    for _ in 0..20 {
        click(&mut c, 332, 440);
    }
    assert_eq!(c.layouts[2].opacity, 30);
}
#[test]
fn monitor_scale_reuses_buffer_and_maps_device_pixels() {
    let mut panel = Canvas::new(null_mut()).unwrap();
    let logical = MENU;
    for size in [(960, 969), (1600, 1615), (640, 646), (800, 808)] {
        assert!(panel.prepare(logical, size).unwrap());
        assert!(!panel.prepare(logical, size).unwrap());
        let mut end = POINT {
            x: logical.0,
            y: logical.1,
        };
        panel.graph(
            10,
            12,
            300,
            40,
            &[6.25, 16.67, 10.],
            20.,
            Graph::Time(Theme::default().palette(0).accent),
        );
        assert_ne!(unsafe { LPtoDP(panel.dc, &mut end, 1) }, 0);
        assert_eq!((end.x, end.y), size);
        assert!(panel.extent.0 >= size.0 && panel.extent.1 >= size.1);
        assert_eq!(
            panel.settings(&Config::default(), false, "", &[], false, ""),
            logical
        );
    }
}

#[test]
fn global_controls_preserve_layout_and_do_not_serialize_ui_state() {
    let mut c = Config::default();
    let original = c.layouts.clone();
    editor::select(&mut c, editor::Page::General);
    assert!(c.general && !c.system_font);
    click(&mut c, 520, 73);
    assert!(c.system_font);
    click(&mut c, 320, 120);
    assert!(c.everywhere);
    for k in [1, 2, 0] {
        click(&mut c, 420, 210);
        assert_eq!(c.hide_key, k);
    }
    click(&mut c, 460, 310);
    click(&mut c, 460, 410);
    assert!(c.startup && c.elevate);
    assert_eq!(c.layouts, original);
    let loaded: Config = serde_json::from_value(serde_json::to_value(&c).unwrap()).unwrap();
    assert!(
        loaded.system_font
            && loaded.elevate
            && loaded.everywhere
            && !loaded.general
            && !loaded.startup
    );
    assert!(matches!(click(&mut c, 540, 610), Action::Apply));
}
// Only the settings preview and rendering tests use illustrative data.
fn example_data() -> Snapshot {
    let data = Snapshot {
        package: crate::pawn::Reading {
            celsius: Some(48.),
            watts: Some(92.5),
            ..Default::default()
        },
        battery: Some(crate::locale::tr("Battery   72%", "Батарея   72%").into()),
        battery_state: None,
        core_mhz: (0..18).map(|i| (i, 4200)).collect(),
        cpu: Some(27.),
        gpu_busy: Some(93.),
        video: Some(3 << 30),
        gpu_shared: Some(512 << 20),
        eviction_delta: Some(0),
        game_memory: crate::wddm::ProcessMemory {
            local_bytes: Some(2 << 30),
            budget_bytes: Some(10 << 30),
            ..Default::default()
        },
        capacity: Some(12 << 30),
        used: 16 << 30,
        total: 64 << 30,
        commit_used: 34 << 30,
        commit_total: 68 << 30,
        clocks: vec![("P".into(), 5200), ("E".into(), 4000), ("LPE".into(), 1800)],
        effective: Some(1570.),
        loads: (0..24).map(|i| ((i * 31) % 100) as f64).collect(),
        ram_rows: vec![],
        gpu_rows: vec![],
        gpu: "Intel Arc B580".into(),
        intel_key: None,
        nvidia: false,
        amd: false,
        ram_rates: vec![6400],
        adapter_key: None,
        overlay_wddm: Some(crate::intel::Sensors {
            core_c: Some(65.),
            core_mhz: Some(2750.),
            power_percent: Some(72.),
            fans: vec![1600],
            voltage_mv: Some(945),
            ..Default::default()
        }),
        telemetry: "IGCL",
        sensors: crate::intel::Sensors {
            core_c: Some(64.),
            hotspot_c: Some(76.),
            memory_c: Some(68.),
            core_mhz: Some(2770.),
            memory_mhz: Some(2406.),
            gpu_watts: Some(151.),
            fans: vec![1600, 1614, 1593],
            fan_percent: Some(48),
            power_percent: None,
            voltage_mv: Some(945),
            throttle: "",
        },
    };
    let mut data = data;
    for (i, name) in ["Game", "Browser", "Chat", "Music", "dwm"]
        .iter()
        .enumerate()
    {
        let r = Row {
            name: name.to_string(),
            pid: i as u32 + 1,
            bytes: Some((1200 >> i) << 20),
            extra: Some(108 << 20),
        };
        data.ram_rows.push(r.clone());
        data.gpu_rows.push(r);
    }
    data
}
#[test]
fn vram_panel_respects_compositor_filter_and_pressure_in_both_languages() {
    let canvas = Canvas::new(null_mut()).unwrap();
    let mut c = Config::default();
    c.layouts[0].enabled[5] = true;
    c.layouts[0].enabled[4] = true;
    let mut s = example_data();
    s.video = Some(11136 << 20);
    s.capacity = Some(12096 << 20);
    s.gpu_shared = Some(788 << 20);
    s.game_memory.local_bytes = Some(5386 << 20);
    s.game_memory.budget_bytes = Some(11346 << 20);
    s.eviction_delta = Some(0);
    let mut view = FrameView::new();
    let frames: Vec<_> = (0..150).map(|k| 8.0 + (k % 7) as f64 / 10.).collect();
    view.update(1, 0, &frames, &frames, true);
    for (i, lang) in [
        crate::locale::Language::Russian,
        crate::locale::Language::English,
    ]
    .into_iter()
    .enumerate()
    {
        c.language = lang;
        lang.activate();
        c.layouts[0].extra.show_compositors = false;
        s.gpu_rows[0].bytes = Some(8612 << 20);
        s.game_memory.local_bytes = Some(5386 << 20);
        s.eviction_delta = Some(0);
        let (w, h) = canvas.overlay(&c, &s, 1, "DXGI ETW", &view, "");
        save_preview(&canvas, 600 + i, w, h);
        let (sw, sh) = canvas.settings(&c, false, "", &[], false, "");
        save_preview(&canvas, 620 + i, sw, sh);
        c.layouts[0].extra.show_compositors = true;
        let (_, with_dwm) = canvas.overlay(&c, &s, 1, "DXGI ETW", &view, "");
        assert_eq!(with_dwm, h + 19);
        s.gpu_rows[0].bytes = Some(11000 << 20);
        s.eviction_delta = Some(987 << 20);
        s.game_memory.local_bytes = Some(11000 << 20);
        let (w, h2) = canvas.overlay(&c, &s, 1, "DXGI ETW", &view, "");
        assert_eq!(h2, with_dwm + 20);
        save_preview(&canvas, 610 + i, w, h2);
    }
}

#[test]
fn render_profiles() {
    let mut canvas = Canvas::new(null_mut()).unwrap();
    let mut c = Config::default();
    let data = example_data();
    let frames = (0..150)
        .map(|i| 8. + (i % 7) as f64 / 10. + if i % 39 == 0 { 6. } else { 0. })
        .collect::<Vec<_>>();
    let mut view = FrameView::new();
    view.update(1, 0, &frames, &frames, true);
    c.layouts[0].extra.ram_speed = true;
    for i in 0..3 {
        c.current = i;
        let mut fg = view.clone();
        fg.mean = Some(1000. / 240.);
        fg.app_fps = Some(120.);
        fg.fg_label = "XeFG";
        let (w, h) = canvas.overlay(&c, &data, 1, "DXGI ETW", &fg, "");
        assert!(w <= 1024 && h <= 1400);
        save_preview(&canvas, 90 + i, w, h);
    }
    c.current = 0;
    for i in [0, 1, 2, 3, 5, 4] {
        c.general = i == 5;
        let (w, h) = if i == 5 {
            canvas.settings(&c, false, "ok", &[], false, "")
        } else if i == 4 {
            c.current = 0;
            view.update(1, 750, &frames, &[], false);
            let logical = canvas.overlay(&c, &data, 1, "PresentMon SDK", &view, "");
            let physical = (logical.0 * 3 / 2, logical.1 * 3 / 2);
            assert!(canvas.prepare(logical, physical).unwrap());
            assert!(!canvas.prepare(logical, physical).unwrap());
            assert_eq!(
                canvas.overlay(&c, &data, 1, "PresentMon SDK", &view, ""),
                logical
            );
            physical
        } else if i == 3 {
            c.current = 0;
            canvas.settings(&c, false, "", &[], false, "")
        } else {
            c.current = i;
            canvas.overlay(
                &c,
                &data,
                1,
                "DXGI ETW",
                &view,
                if c.layouts[i].lows {
                    crate::locale::tr("AVG 121    1% 82    0.1% 70", "AVG 121    1% 82    0,1% 70")
                } else {
                    ""
                },
            )
        };
        assert!(w <= 1024 && h <= 1400 && h > 24);
        save_preview(&canvas, i, w, h);
    }
}

#[cfg(test)]
fn save_preview(canvas: &Canvas, i: usize, w: i32, h: i32) {
    if let Some(dir) = std::env::var_os("FASTESTMON_PREVIEW") {
        let (stride, rows) = canvas.extent;
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: stride,
                biHeight: -rows,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (stride * rows * 4) as usize];
        unsafe {
            SelectObject(canvas.dc, canvas.old);
            let copied = GetDIBits(
                canvas.dc,
                canvas.bitmap,
                0,
                rows as u32,
                pixels.as_mut_ptr().cast(),
                &mut info,
                DIB_RGB_COLORS,
            );
            SelectObject(canvas.dc, canvas.bitmap);
            assert_eq!(copied, rows);
        }
        let path = std::path::PathBuf::from(dir).join(format!("panel{i}-{w}-{h}.raw"));
        let mut clipped = Vec::with_capacity((w * h * 4) as usize);
        for row in pixels.chunks_exact(stride as usize * 4).take(h as usize) {
            clipped.extend_from_slice(&row[..w as usize * 4]);
        }
        std::fs::write(path, clipped).unwrap();
    }
}

#[test]
fn switches_and_themed_frame_graph_at_display_dpi() {
    let mut canvas = Canvas::new(null_mut()).unwrap();
    let mut cfg = Config::default();
    for (i, percent) in [100, 125, 150, 200].into_iter().enumerate() {
        let scaled = |v| (v * percent + 50) / 100;
        let (w, h) = (scaled(MENU.0), scaled(MENU.1));
        canvas.prepare(MENU, (w, h)).unwrap();
        for accent in 0..=4 {
            cfg.accent = accent;
            let colors = cfg.theme.palette(accent);
            let color = colors.accent;
            canvas.settings(&cfg, false, "ok", &[], false, "");
            if accent == 0 {
                save_preview(&canvas, 10 + i, w, h);
            }
            // Read the actual device bitmap, including the offset of the thumb.
            unsafe {
                assert_eq!(GetPixel(canvas.dc, 282, 141), rgb(color));
                assert_eq!(GetPixel(canvas.dc, 299, 141), rgb(colors.bg));
                assert_eq!(GetPixel(canvas.dc, 282, 225), rgb(colors.ink));
                assert_eq!(GetPixel(canvas.dc, 299, 225), rgb(colors.off));
            }
            canvas.graph(10, 10, 100, 40, &[10., 10.], 20., Graph::Time(color));
            unsafe {
                assert_eq!(
                    GetPixel(canvas.dc, 30, 40),
                    rgb(crate::shape::mix(colors.tile, color, 12))
                );
            }
        }
        cfg.accent = 0;
        canvas.settings(&cfg, true, "ok", &[], false, "");
        save_preview(&canvas, 20 + i, w, h);
        cfg.general = true;
        canvas.settings(&cfg, false, "ok", &[], false, "");
        save_preview(&canvas, 30 + i, w, h);
        cfg.general = false;
    }
}

#[test]
fn themes_and_languages_cover_profiles_and_general_settings() {
    let mut canvas = Canvas::new(null_mut()).unwrap();
    canvas.prepare(MENU, MENU).unwrap();
    let mut cfg = Config::default();
    for i in 0..5 {
        let palette = cfg.theme.palette(0);
        for (j, lang) in [
            crate::locale::Language::English,
            crate::locale::Language::Russian,
        ]
        .into_iter()
        .enumerate()
        {
            cfg.language = lang;
            lang.activate();
            for (page, general) in [false, true].into_iter().enumerate() {
                cfg.general = general;
                let (w, h) = canvas.settings(&cfg, false, "ok", &[], false, "");
                assert_eq!(unsafe { GetPixel(canvas.dc, 1, 1) }, rgb(palette.bg));
                assert_eq!(unsafe { GetPixel(canvas.dc, 650, 5) }, rgb(palette.panel));
                save_preview(&canvas, 40 + i * 4 + j * 2 + page, w, h);
            }
        }
        click(&mut cfg, 250, 70);
    }
    assert_eq!(cfg.theme, Theme::default());
    click(&mut cfg, 100, 70);
    assert_eq!(cfg.language, crate::locale::Language::Auto);
}

#[test]
fn sensor_editor_preserves_identity_and_source_across_reordering() {
    let mut c = Config {
        sensor_page: true,
        ..Default::default()
    };
    let original = c.clone();
    let click = |c: &mut Config, x, y| {
        menu_click(c, x, y, false);
    };
    click(&mut c, 390, 530);
    assert!(c.edit_rows);
    click(&mut c, 310, 115);
    click(&mut c, 490, 115);
    click(&mut c, 490, 115 + 9 * 32);
    click(&mut c, 440, 115 + 10 * 32);
    click(&mut c, 490, 115 + 10 * 32);
    let f = &c.layouts[0].extra.sensor_fields;
    assert_eq!(f.order, [2, 0, 3, 9, 4, 5, 1, 8, 6, 7, 11, 10, 12]);
    assert!(f.wddm[0]);
    assert_eq!(c.layouts[1..], original.layouts[1..]);
    let restored: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
    assert_eq!(c.layouts, restored.layouts);
    assert!(!restored.edit_rows);
    let palette = c.theme.palette(0);
    let mut data = example_data();
    let rows = gpu_sensor_rows(&data, f, None, palette);
    assert!(rows[0][0].0.contains("2770"));
    assert_eq!(rows[0][1].0, "65 °C");
    data.overlay_wddm = None;
    assert_eq!(gpu_sensor_rows(&data, f, None, palette)[0][1].0, "— °C");
    let canvas = Canvas::new(null_mut()).unwrap();
    for (i, lang) in [
        crate::locale::Language::Russian,
        crate::locale::Language::English,
    ]
    .into_iter()
    .enumerate()
    {
        lang.activate();
        canvas.settings(&c, false, "ok", &[], false, "");
        save_preview(&canvas, 130 + i, MENU.0, MENU.1);
        c.theme = Theme::Plum;
    }
    click(&mut c, 500, 540);
    assert_eq!(c.layouts[0].extra.sensor_fields.order, SensorFields::ORDER);
    click(&mut c, 50, 540);
    assert!(!c.edit_rows);
}

#[test]
fn hardware_options_are_profile_specific_and_render_selected_metrics() {
    let mut c = Config::default();
    let original = c.clone();
    assert!(matches!(
        editor::select(&mut c, editor::Page::Sensors),
        Action::None
    ));
    assert!(c.sensor_page);
    assert!(matches!(menu_click(&mut c, 40, 160, false), Action::None));
    assert!(!c.layouts[0].extra.sensor_fields.gpu_temp);
    assert!(matches!(menu_click(&mut c, 550, 320, false), Action::None));
    assert_eq!(c.layouts[0].extra.overlay_width, 340);
    menu_click(&mut c, 510, 400, false);
    assert_eq!(c.layouts[0].extra.section_colors[1], 1);
    menu_click(&mut c, 40, 192, false);
    assert!(c.layouts[0].extra.sensor_fields.gpu_hotspot);
    menu_click(&mut c, 270, 510, false);
    menu_click(&mut c, 270, 535, false);
    assert!(c.layouts[0].extra.display_latency && c.layouts[0].extra.input_latency);
    assert_eq!(c.layouts[1..], original.layouts[1..]);
    let data = example_data();
    let palette = c.theme.palette(c.accent);
    let rows = gpu_sensor_rows(&data, &c.layouts[0].extra.sensor_fields, Some(70.), palette);
    let cells: Vec<_> = rows.iter().flatten().collect();
    assert!(!cells.iter().any(|(label, _)| label == "64 °C"));
    assert!(
        cells
            .iter()
            .any(|(label, color)| label.contains("Hotspot 76 °C") && *color == palette.danger)
    );
    let canvas = Canvas::new(null_mut()).unwrap();
    for (index, lang) in [
        crate::locale::Language::Russian,
        crate::locale::Language::English,
    ]
    .into_iter()
    .enumerate()
    {
        lang.activate();
        assert_eq!(canvas.settings(&c, false, "ok", &[], false, ""), MENU);
        save_preview(&canvas, 100 + index, MENU.0, MENU.1);
    }
    let restored: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
    assert!(!restored.sensor_page);
    assert_eq!(restored.layouts, c.layouts);
    let previous: Extra = serde_json::from_str("{}").unwrap();
    assert_eq!(previous.sensor_fields, SensorFields::default());
}

#[test]
fn advanced_controls_are_local_to_current_profile() {
    let mut c = Config::default();
    let original = c.clone();
    menu_click(&mut c, 310, 521, true);
    assert_eq!(c.layouts[0].extra.driver, 1);
    menu_click(&mut c, 400, 521, true);
    assert_eq!(c.layouts[0].extra.driver, 2);
    menu_click(&mut c, 245, 521, true);
    assert!(matches!(
        editor::select(&mut c, editor::Page::Diagnostic),
        Action::Diagnostic
    ));
    assert!(matches!(
        editor::select(&mut c, editor::Page::Details),
        Action::None
    ));
    assert_eq!(c, original);
    for i in 0..16 {
        let before = options(&c.layouts[0], false);
        menu_click(&mut c, 60 + (i / 8) * 310, 120 + (i % 8) * 44, true);
        assert_ne!(
            before[i as usize],
            options(&c.layouts[0], false)[i as usize]
        );
    }
    assert_eq!(c.layouts[1..], original.layouts[1..]);
    let restored: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
    assert_eq!(restored, c);
    let canvas = Canvas::new(null_mut()).unwrap();
    assert_eq!(canvas.settings(&restored, true, "ok", &[], false, ""), MENU);
    if let Some(dir) = std::env::var_os("FASTESTMON_PREVIEW") {
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 1024,
                biHeight: -1400,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; 1024 * 1400 * 4];
        unsafe {
            SelectObject(canvas.dc, canvas.old);
            let rows = GetDIBits(
                canvas.dc,
                canvas.bitmap,
                0,
                1400,
                pixels.as_mut_ptr().cast(),
                &mut info,
                DIB_RGB_COLORS,
            );
            SelectObject(canvas.dc, canvas.bitmap);
            assert_eq!(rows, 1400);
        }
        let path = std::path::PathBuf::from(dir).join("panel-advanced-640-646.raw");
        std::fs::write(path, pixels).unwrap();
    }
    assert!(matches!(menu_click(&mut c, 540, 605, true), Action::Apply));
}

#[test]
fn package_sensor_control_is_profile_specific() {
    let mut c = Config::default();
    menu_click(&mut c, 80, 566, true);
    assert_eq!(c.layouts[0].extra.cpu_sensors, Some(false));
    c.current = 1;
    menu_click(&mut c, 80, 566, true);
    assert_eq!(c.layouts[1].extra.cpu_sensors, Some(true));
    assert_eq!(c.layouts[2].extra.cpu_sensors, None);
}

#[test]
fn monitor_preference_cycles_and_persists() {
    let mut c = Config::default();
    assert_eq!(c.layouts[0].extra.monitor, 0);
    menu_click(&mut c, 540, 478, true);
    assert_eq!(c.layouts[0].extra.monitor, 1);
    assert_eq!(c.layouts[1].extra.monitor, 0);
    let roundtrip: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
    assert_eq!(roundtrip.layouts[0].extra.monitor, 1);
    let legacy: Config = serde_json::from_str("{}").unwrap();
    assert_eq!(legacy.layouts[0].extra.monitor, 0);
}

#[test]
fn appearance_thermal_and_order_controls_cycle_and_persist() {
    let mut c = Config {
        general: true,
        ..Default::default()
    };
    menu_click(&mut c, 100, 510, false);
    menu_click(&mut c, 320, 510, false);
    menu_click(&mut c, 520, 510, false);
    menu_click(&mut c, 520, 545, false);
    assert_eq!(
        (c.accent, c.temp_warn_c, c.block_order, c.fps_limit),
        (1, 75, 1, 30)
    );
    let mut data = example_data();
    data.sensors.core_c = Some(82.);
    data.package.celsius = Some(86.);
    let canvas = Canvas::new(null_mut()).unwrap();
    let (_, h1) = canvas.overlay(&c, &data, 1, "DXGI ETW", &FrameView::new(), "");
    c.block_order = 2;
    let (_, h2) = canvas.overlay(&c, &data, 1, "DXGI ETW", &FrameView::new(), "");
    assert!(h1 > 200 && h2 > 200);
    let saved = serde_json::to_string(&c).unwrap();
    let loaded: Config = serde_json::from_str(&saved).unwrap();
    assert_eq!(
        (
            loaded.accent,
            loaded.temp_warn_c,
            loaded.block_order,
            loaded.fps_limit
        ),
        (1, 75, 2, 30)
    );
}

#[test]
fn embedded_digits_are_tabular_at_common_scales() {
    let mut canvas = Canvas::new(null_mut()).unwrap();
    assert!(canvas.registration.available());
    for scale in [100, 125, 150, 200] {
        canvas.prepare((100, 100), (scale, scale)).unwrap();
        for &font in &canvas.fonts[0] {
            unsafe {
                let old = SelectObject(canvas.dc, font);
                let mut name = [0u16; 64];
                let n = GetTextFaceW(canvas.dc, 64, name.as_mut_ptr());
                assert!(
                    n > 0
                        && String::from_utf16_lossy(&name[..n as usize])
                            .starts_with("IBM Plex Sans")
                );
                let mut first = None;
                for digit in '0'..='9' {
                    let mut size = SIZE::default();
                    let ch = digit as u16;
                    assert_ne!(GetTextExtentPoint32W(canvas.dc, &ch, 1, &mut size), 0);
                    let width = *first.get_or_insert(size.cx);
                    assert_eq!(width, size.cx, "digit {digit} at {scale}%");
                }
                SelectObject(canvas.dc, old);
            }
        }
    }
}

#[test]
fn tray_previews_follow_the_active_profile_and_theme() {
    let canvas = Canvas::new(null_mut()).unwrap();
    let mut cfg = Config::default();
    let mut focus = crate::visibility::Focus::default();
    focus.recent = r"c:\games\example.exe".to_owned();
    focus.history = vec![focus.recent.clone(), "editor.exe".to_owned()];
    cfg.app_profiles.insert(focus.recent.clone(), 2);
    for (i, dpi) in [96, 144, 192, 120].into_iter().enumerate() {
        if i % 2 == 0 {
            crate::locale::Language::Russian
        } else {
            crate::locale::Language::English
        }
        .activate();
        let rows = crate::tray::Menu {
            visible: true,
            editing: false,
            recording: i == 2,
            admin: i % 2 == 1,
            focus: &focus,
            cfg: &cfg,
            shortcuts: std::array::from_fn(|j| crate::hotkeys::requested(&cfg, j).label()),
        }
        .rows();
        assert_eq!(rows.iter().any(|r| r.id == crate::tray::ADMIN), i % 2 == 0);
        let (w, h) = crate::popup::preview(&rows, canvas.dc, cfg.theme.palette(0), dpi);
        assert!(w > 300 && h > 400 && h <= 1400);
        save_preview(&canvas, 60 + i, w, h);
        cfg.theme = cfg.theme.next();
    }
}

#[test]
fn header_drag_excludes_buttons_and_benchmarks_renders_all_states() {
    let shell = editor::Shell::new(1168);
    assert!(shell.draggable(80, 26));
    assert!(!shell.draggable(1050, 26));
    assert!(benchmark_drag(300, 26));
    assert!(!benchmark_drag(80, 26));
    assert!(!benchmark_drag(780, 26));

    let mut cfg = Config::default();
    assert!(matches!(
        editor::select(&mut cfg, editor::Page::Records),
        Action::Benchmarks
    ));
    assert!(matches!(click(&mut cfg, 700, 200), Action::None));

    let canvas = Canvas::new(null_mut()).unwrap();
    let mut state = crate::analysis::AnalyzerState {
        active: true,
        ..Default::default()
    };
    for lang in [
        crate::locale::Language::English,
        crate::locale::Language::Russian,
    ] {
        lang.activate();
        assert_eq!(canvas.benchmarks(&cfg, &state), MENU);
    }

    let make_session = |name: &str, telemetry: bool| crate::analysis::SessionData {
        name: name.into(),
        count: 1200,
        duration_s: 15.0,
        avg_fps: if name == "B" { 74.2 } else { 86.4 },
        low_1: Some(if name == "B" { 54.0 } else { 61.5 }),
        low_01: Some(if name == "B" { 31.0 } else { 38.2 }),
        mean_ms: if name == "B" { 13.48 } else { 11.57 },
        max_ms: 48.0,
        stability_pct: 84.0,
        gpu_c_avg: telemetry.then_some(69.2),
        gpu_c_peak: telemetry.then_some(73.4),
        cpu_c_avg: telemetry.then_some(66.5),
        cpu_c_peak: telemetry.then_some(74.0),
        gpu_load_avg: telemetry.then_some(91.0),
        cpu_load_avg: telemetry.then_some(58.0),
        vram_peak_mb: telemetry.then_some(7840),
        ram_peak_mb: telemetry.then_some(14200),
        power_is_battery: false,
        power_w_avg: None,
        power_w_peak: None,
        fps_per_watt: None,
        bat_start_pct: None,
        bat_end_pct: None,
        bat_drain_pct_hr: None,
        est_battery_h: None,
        stutters: 2,
        skipped_rows: 0,
        source_changes: 1,
        throttle_frames: telemetry as usize,
        bins: (0..40)
            .map(|i| crate::analysis::Bin {
                t_s: i as f64 * 0.375,
                avg_ms: if i == 10 {
                    18.5
                } else if i == 25 {
                    20.2
                } else {
                    10.2 + (i as f64 * 0.35).sin() * 1.1 + if name == "B" { 1.6 } else { 0.0 }
                },
                max_ms: if i == 10 {
                    39.5
                } else if i == 25 {
                    48.0
                } else {
                    12.0
                },
                cpu_load: telemetry.then_some(44.0 + (i as f64 * 0.35).cos().abs() * 34.0),
                gpu_load: telemetry.then_some(if i == 10 {
                    99.0
                } else {
                    84.0 + (i % 7) as f64 * 2.0
                }),
                cpu_c: telemetry
                    .then_some(60.0 + (i as f64 * 0.35) + if i == 25 { 8.0 } else { 0.0 }),
                gpu_c: telemetry.then_some(62.0 + (i as f64 * 0.25)),
                cpu_mhz: telemetry.then_some(4850),
                gpu_mhz: telemetry.then_some(2520.0),
                ram_mb: telemetry.then_some(14200),
                vram_mb: telemetry.then_some(7840),
                power_w: None,
                bat_w: None,
                bat_pct: None,
                display_latency_ms: telemetry.then_some(15. + i as f64 * 0.2),
                input_latency_ms: telemetry.then_some(30. + i as f64 * 0.3),
                stutter: i == 10 || i == 25,
                source_change: i == 20,
                background_sdk: false,
                throttling: telemetry && i == 25,
                source: if i >= 20 { "PresentMon" } else { "DXGI ETW" }.into(),
            })
            .collect(),
        events: vec![
            crate::analysis::Event {
                bin_index: 10,
                t_s: 3.75,
                frame_ms: 39.5,
                kind: crate::analysis::EventKind::Stutter,
                cause_en: "GPU-bound (>= 95%)",
                cause_ru: "Упор в GPU (>= 95%)",
            },
            crate::analysis::Event {
                bin_index: 25,
                t_s: 9.38,
                frame_ms: 48.0,
                kind: crate::analysis::EventKind::Throttle,
                cause_en: "CPU thermal throttling",
                cause_ru: "Тепловой троттлинг CPU",
            },
        ],
    };

    state.files = vec![
        std::path::PathBuf::from("frames-1000-10.csv"),
        std::path::PathBuf::from("frames-2000-10.csv"),
    ];
    let mut uneven = make_session("A", false);
    uneven.bins.truncate(3);
    uneven.duration_s = 10.;
    for (bin, t) in uneven.bins.iter_mut().zip([0.25, 1., 10.]) {
        bin.t_s = t;
    }
    assert_eq!(plot_x(1, &uneven, 10, 501), 60);
    assert_eq!(nearest_bin(&uneven, 0.1), 1);
    assert_eq!(nearest_bin(&uneven, 0.6), 2);
    assert_eq!(nearest_bin(&uneven, 1.), 2);
    assert_eq!(nearest_bin(&uneven, 0.), 0);
    state.session = Some(make_session("A", false));
    assert_eq!(canvas.benchmarks(&cfg, &state), MENU);

    let mut empty_bins = make_session("Empty", false);
    empty_bins.bins.clear();
    state.session = Some(empty_bins);
    assert_eq!(canvas.benchmarks(&cfg, &state), MENU);

    state.session = Some(make_session("A", true));
    state.other = Some(make_session("B", true));
    state.compare = Some(1);
    state.cursor = 25;
    for (idx, (lang, theme)) in [
        (crate::locale::Language::Russian, Theme::Midnight),
        (crate::locale::Language::English, Theme::Paper),
    ]
    .into_iter()
    .enumerate()
    {
        lang.activate();
        cfg.theme = theme;
        assert_eq!(canvas.benchmarks(&cfg, &state), MENU);
        save_preview(&canvas, 70 + idx, MENU.0, MENU.1);
    }

    assert!(matches!(
        benchmarks_click(&mut state, 640, 26),
        Action::Benchmarks
    ));
    assert!(matches!(
        benchmarks_click(&mut state, 780, 26),
        Action::OpenBenchmarks
    ));
    assert!(benchmarks_hover(&mut state, 320, 210));
    assert!(state.cursor > 0 && state.cursor != 10);
    let rev = state.revision;
    assert!(benchmarks_hover(&mut state, 320, 460));
    assert_eq!(state.revision, rev);
    benchmarks_click(&mut state, 740, 540);
    assert_eq!(state.cursor, 10);
    assert!(state.pinned);
    assert!(!benchmarks_hover(&mut state, 510, 210));
    assert_eq!(state.cursor, 10);
    benchmarks_click(&mut state, 510, 210);
    assert!(!state.pinned);
    for (i, metric) in [
        crate::analysis::FrameMetric::Mean,
        crate::analysis::FrameMetric::Peak,
        crate::analysis::FrameMetric::Fps,
    ]
    .into_iter()
    .enumerate()
    {
        benchmarks_click(&mut state, 80, 120);
        assert_eq!(state.metric, metric);
        let bin = &state.session.as_ref().unwrap().bins[25];
        assert_eq!(
            metric.value(bin),
            [bin.avg_ms, bin.max_ms, 1000. / bin.avg_ms][i]
        );
        canvas.benchmarks(&cfg, &state);
        save_preview(&canvas, 150 + i, MENU.0, MENU.1);
    }

    // Battery & Power mode preview + toggle hit-test
    let mut bat_session = make_session("A", true);
    bat_session.power_is_battery = true;
    bat_session.power_w_avg = Some(18.4);
    bat_session.power_w_peak = Some(26.2);
    bat_session.fps_per_watt = Some(4.7);
    bat_session.bat_start_pct = Some(80);
    bat_session.bat_end_pct = Some(73);
    bat_session.bat_drain_pct_hr = Some(24.0);
    bat_session.est_battery_h = Some(2.4);
    for (i, bin) in bat_session.bins.iter_mut().enumerate() {
        let pw = 17.0 + (i as f64 * 0.3).sin().abs() * 7.5 + if i == 25 { 1.7 } else { 0.0 };
        bin.power_w = Some(pw);
        bin.bat_w = Some(pw);
        bin.bat_pct = Some(80.0 - (i as f64 / 39.0) * 7.0);
    }
    state.session = Some(bat_session);
    state.other = None;
    state.compare = None;
    state.cursor = 25;
    benchmarks_click(&mut state, 560, 415);
    assert_eq!(state.chart_mode, crate::analysis::ChartMode::Power);
    crate::locale::Language::Russian.activate();
    cfg.theme = Theme::Midnight;
    assert_eq!(canvas.benchmarks(&cfg, &state), MENU);
    save_preview(&canvas, 72, MENU.0, MENU.1);

    benchmarks_click(&mut state, 560, 415);
    assert_eq!(state.chart_mode, crate::analysis::ChartMode::Latency);
    assert_eq!(canvas.benchmarks(&cfg, &state), MENU);
    save_preview(&canvas, 73, MENU.0, MENU.1);
    benchmarks_click(&mut state, 560, 415);
    assert_eq!(state.chart_mode, crate::analysis::ChartMode::Thermal);
    benchmarks_click(&mut state, 70, 26);
    assert!(!state.active);
    crate::locale::Language::Auto.activate();
}

#[test]
fn overlay_waiting_warning_keeps_stable_height() {
    let canvas = Canvas::new(null_mut()).unwrap();
    let mut cfg = Config::default();
    let snap = Snapshot::default();
    let mut view_ok = crate::frame_view::FrameView::new();
    view_ok.mean = Some(4.37);
    let mut view_wait = view_ok.clone();
    view_wait.waiting_ms = 1000;
    for current in [0, 1, 2] {
        cfg.current = current;
        let ok = canvas.overlay_with_api(&cfg, &snap, 1, ("DX12", "PresentMon SDK"), &view_ok, "");
        let wait =
            canvas.overlay_with_api(&cfg, &snap, 1, ("DX12", "PresentMon SDK"), &view_wait, "");
        assert_eq!(wait, ok);
        assert!(ok.1 > 0);
    }
}

#[test]
fn compositor_toggle_is_persistent_and_per_profile() {
    let mut cfg = Config::default();
    let original = cfg.clone();
    assert!(!cfg.layouts[0].extra.show_compositors);
    click(&mut cfg, 205, 338);
    let copy: Config = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
    assert!(copy.layouts[0].extra.show_compositors);
    assert_eq!(copy.layouts[0].enabled, original.layouts[0].enabled);
    assert!(!copy.layouts[2].extra.show_compositors);
    click(&mut cfg, 205, 338);
    assert_eq!(cfg, original);
}

#[test]
fn gpu_breakdown_rounds_after_addition_and_has_a_separate_switch() {
    let mut cfg = Config::default();
    let data = Snapshot {
        video: Some(12348030976),
        gpu_shared: Some(1717986918),
        ..Snapshot::default()
    };
    crate::locale::Language::English.activate();
    assert_eq!(
        gpu_memory_labels(&data),
        ("Shared 1.6 GiB".into(), "Total 13.1 GiB".into())
    );
    let original = cfg.clone();
    click(&mut cfg, 205, 309);
    assert_eq!(cfg.layouts[0].extra.gpu_memory_breakdown, Some(false));
    assert_eq!(cfg.layouts[0].enabled, original.layouts[0].enabled);
    assert_eq!(cfg.layouts[1..], original.layouts[1..]);
    assert_eq!(cfg.layouts[0].extra.shared, None);
    let saved: Config = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
    assert_eq!(cfg, saved);
    assert_eq!(
        gpu_memory_labels(&Snapshot::default()),
        ("Shared —".into(), "Total —".into())
    );
}

#[test]
fn alerts_page_controls_and_font_order_persist() {
    let mut c = Config::default();
    let canvas = Canvas::new(null_mut()).unwrap();

    // Font cycling on General tab preserves first step to Segoe UI, then installed fonts.
    editor::select(&mut c, editor::Page::General);
    assert!(c.general && !c.alerts_page);
    menu_click(&mut c, 500, 72, false);
    assert!(c.system_font && c.font_family.is_empty());
    menu_click(&mut c, 500, 72, false);
    assert_eq!(c.font_family, "Consolas");
    menu_click(&mut c, 500, 72, false);
    assert_eq!(c.font_family, "Bahnschrift");
    menu_click(&mut c, 500, 72, false);
    assert!(!c.system_font && c.font_family.is_empty());

    // All 6 block orders render cleanly.
    let data = example_data();
    for expected in 1..=5 {
        menu_click(&mut c, 520, 510, false);
        assert_eq!(c.block_order, expected);
        let (_, h) = canvas.overlay(&c, &data, 1, "DXGI ETW", &FrameView::new(), "");
        assert!(h > 200);
    }
    menu_click(&mut c, 520, 510, false);
    assert_eq!(c.block_order, 0);

    // Open Alerts sub-page and toggle settings & thresholds.
    menu_click(&mut c, 320, 545, false);
    assert!(c.alerts_page);
    menu_click(&mut c, 440, 72, false);
    assert!(!c.alerts.enabled);
    menu_click(&mut c, 440, 72, false);
    assert!(c.alerts.enabled);
    menu_click(&mut c, 560, 72, false);
    assert_eq!(c.alerts.repeat_min, 30);
    menu_click(&mut c, 350, 128, false);
    assert_eq!(c.alerts.gpu_temp_c, 90);
    menu_click(&mut c, 480, 128, false);
    assert_eq!(c.alerts.cpu_temp_c, 100);
    menu_click(&mut c, 120, 240, false);
    assert!(!c.alerts.throttling);
    menu_click(&mut c, 450, 330, false);
    assert_eq!(c.alerts.memory_pct, 80);
    menu_click(&mut c, 450, 432, false);
    assert_eq!(c.alerts.battery_pct, 25);

    for (idx, (lang, theme)) in [
        (crate::locale::Language::Russian, Theme::Midnight),
        (crate::locale::Language::English, Theme::Paper),
    ]
    .into_iter()
    .enumerate()
    {
        lang.activate();
        c.theme = theme;
        assert_eq!(canvas.settings(&c, false, "ok", &[], false, ""), MENU);
        save_preview(&canvas, 103 + idx, MENU.0, MENU.1);
    }

    // Exercise custom font rendering cleanly in preview/overlay.
    c.font_family = "Consolas".to_owned();
    assert_eq!(canvas.settings(&c, false, "ok", &[], false, ""), MENU);

    // Navigate back cleanly.
    menu_click(&mut c, 60, 72, false);
    assert!(!c.alerts_page && c.general);

    let saved = serde_json::to_string(&c).unwrap();
    let loaded: Config = serde_json::from_str(&saved).unwrap();
    assert_eq!(loaded.alerts, c.alerts);
    assert_eq!(loaded.font_family, "Consolas");
    assert!(!loaded.alerts_page);

    let legacy: Config = serde_json::from_str("{}").unwrap();
    assert_eq!(legacy.alerts, AlertConfig::default());
    assert!(legacy.font_family.is_empty());
    crate::locale::Language::Auto.activate();
}

#[test]
fn layout_editor_drag_arrows_and_inheritance() {
    use Block::*;
    let mut c = Config {
        sensor_page: true,
        block_order: 1,
        ..Default::default()
    };
    let old = c.clone();
    click(&mut c, 400, 566);
    assert!(c.edit_blocks);
    click(&mut c, 80, 155);
    drag_block(&mut c, 155 + BLOCK_STEP * 6);
    assert_eq!(
        c.layouts[0].extra.blocks,
        Some([Cpu, Gpu, Vram, VideoApps, Ram, RamApps, Graph])
    );
    drag_block(&mut c, -20);
    assert_eq!(c.dragging, Some(6));
    c.dragging = None;
    click(&mut c, 520, 155 + BLOCK_STEP * 6);
    assert_eq!(c.layouts[0].extra.blocks.unwrap()[5], Graph);
    assert_eq!(c.layouts[1..], old.layouts[1..]);
    let saved = c.applied(&old);
    assert!(!saved.edit_blocks);
    assert_eq!(saved.layouts, c.layouts);
    let canvas = Canvas::new(null_mut()).unwrap();
    crate::locale::Language::Russian.activate();
    canvas.settings(&c, false, "ok", &[], false, "");
    save_preview(&canvas, 140, MENU.0, MENU.1);
    click(&mut c, 440, 531);
    assert_eq!(c.layouts, old.layouts);
    click(&mut c, 60, 533);
    assert!(!c.edit_blocks);
}

#[test]
fn editor_shortcut_keeps_the_active_profile() {
    let mut cfg = Config {
        current: 2,
        ..Default::default()
    };
    let saved = cfg.clone();
    assert!(matches!(click(&mut cfg, 520, 564), Action::SensorPage));
    assert!(cfg.edit_blocks && cfg.sensor_page);
    assert_eq!(cfg.applied(&saved), saved);
}
