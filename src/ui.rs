use crate::{config::*, metrics::*};
use std::ptr::null_mut;
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*};
const BG: u32 = 0x10111b;
const BOX: u32 = 0x222437;
const INK: u32 = 0xf0f4fb;
const DIM: u32 = 0xaab7c9;
const ACCENT: u32 = 0xbb9aff;
const BLUE: u32 = 0x81baff;
const LILAC: u32 = 0x7ee5c7;
fn rgb(v: u32) -> u32 {
    v.swap_bytes() >> 8
}
// Divide the selected time span into equal bins. Retain the slowest frame
// touching that column so brief stalls stay visible even at high FPS.
const COLUMNS: usize = 150;
const WAIT_COLOR: u32 = 0xffc47e;
const WARN_COLOR: u32 = 0xff6b6b;
fn accent_color(id: u8) -> u32 {
    match id {
        1 => 0x5eead4,
        2 => 0xfbbf24,
        3 => 0x4ade80,
        4 => 0xf0f4fb,
        _ => ACCENT,
    }
}
fn accent_name(id: u8) -> &'static str {
    match id {
        1 => "Бирюза",
        2 => "Янтарь",
        3 => "Зелёный",
        4 => "Белый",
        _ => "Фиолет",
    }
}
fn block_order_name(id: u8) -> &'static str {
    match id {
        1 => "CPU·GPU",
        2 => "RAM·CPU",
        _ => "GPU·CPU",
    }
}
#[derive(Clone, PartialEq)]
pub struct FrameView {
    pub bars: [f64; COLUMNS],
    pub mean: Option<f64>,
    pid: u32,
    offset: f64,
    last_text: u128,
    last_data: u128,
    readout_ms: u16,
    graph_seconds: u8,
    pub waiting_ms: u16,
}
impl FrameView {
    pub fn new() -> Self {
        Self {
            bars: [0.; COLUMNS],
            mean: None,
            pid: 0,
            offset: 0.,
            last_text: 0,
            last_data: 0,
            readout_ms: default_readout(),
            graph_seconds: default_graph(),
            waiting_ms: 0,
        }
    }
    pub fn configure(&mut self, p: &Layout) {
        if self.graph_seconds != p.graph_seconds {
            // Old columns use another time base. Do not relabel those samples.
            self.bars.fill(0.);
            self.offset = 0.;
            self.graph_seconds = p.graph_seconds;
        }
        self.readout_ms = p.readout_ms;
    }
    fn advance(&mut self, ms: f64, value: f64) {
        let bin_ms = self.graph_seconds as f64 * 1000. / COLUMNS as f64;
        let mut left = ms.min(COLUMNS as f64 * bin_ms);
        while left > 0. {
            if self.offset >= bin_ms {
                self.bars.rotate_left(1);
                self.bars[COLUMNS - 1] = 0.;
                self.offset = 0.;
            }
            let part = left.min(bin_ms - self.offset);
            self.bars[COLUMNS - 1] = self.bars[COLUMNS - 1].max(value);
            self.offset += part;
            left -= part;
        }
    }
    pub fn update(&mut self, pid: u32, at: u128, history: &[f64], fresh: &[f64], changed: bool) {
        if self.pid != pid || history.is_empty() {
            *self = Self {
                readout_ms: self.readout_ms,
                graph_seconds: self.graph_seconds,
                ..Self::new()
            };
            self.pid = pid;
        }
        // Age of the last packet, not latency or frame time. Quantize the
        // warning separately so an idle stream cannot redraw on every tick.
        self.waiting_ms = if self.mean.is_some() && fresh.is_empty() {
            let gap = at.saturating_sub(self.last_data).min(60000) as u16;
            if u128::from(gap) >= crate::benchmark::LATE_MS {
                gap / 250 * 250
            } else {
                0
            }
        } else {
            0
        };
        if history.is_empty() || fresh.is_empty() {
            return;
        }
        if changed && self.mean.is_some() {
            let gap = at.saturating_sub(self.last_data) as f64 - fresh.iter().sum::<f64>();
            if gap > 0. {
                self.advance(gap, 0.);
            }
        }
        for &ms in fresh {
            self.advance(ms, ms);
        }
        self.last_data = at;
        if changed
            || self.mean.is_none()
            || at.saturating_sub(self.last_text) >= u128::from(self.readout_ms)
        {
            let (mut sum, mut n) = (0., 0);
            for ms in history.iter().rev() {
                sum += ms;
                n += 1;
                if sum >= 500. {
                    break;
                }
            }
            self.mean = Some(sum / n as f64);
            self.last_text = at;
        }
    }
}
#[test]
fn graph_preserves_peaks_and_text_uses_a_slower_clock() {
    let mut view = FrameView::new();
    view.update(1, 100, &[5.; 20], &[5.; 20], true);
    assert_eq!(view.bars.iter().filter(|v| **v > 0.).count(), 5);
    view.update(1, 200, &[10.; 10], &[10.; 10], false);
    assert_eq!(view.mean, Some(5.));
    assert_eq!(view.bars.iter().filter(|v| **v > 0.).count(), 10);
    view.update(1, 400, &[10.; 50], &[40., 5.], false);
    assert_eq!(view.mean, Some(10.));
    assert!(view.bars.contains(&40.));
    view.update(1, 700, &[8.], &[8.], true);
    assert!(view.bars.contains(&40.));
    assert_eq!(view.mean, Some(8.));
    view.update(2, 710, &[], &[], true);
    assert_eq!(view.mean, None);
    assert!(view.bars.iter().all(|v| *v == 0.));
}

pub struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    fonts: [[HFONT; 3]; 2],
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
                old,
                fonts,
                registration,
                system_font: std::cell::Cell::new(false),
                extent: (1024, 1400),
                mapping: ((1, 1), (1, 1)),
            };
            (!old.is_null() && fonts.iter().flatten().all(|f| !f.is_null())).then_some(c)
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
                    return Err("Недостаточно памяти для панели".into());
                }
                if SelectObject(self.dc, next).is_null() {
                    DeleteObject(next);
                    return Err("Не удалось выбрать буфер панели".into());
                }
                DeleteObject(self.bitmap);
                self.bitmap = next;
                self.extent = extent;
            }
            if SetMapMode(self.dc, MM_ANISOTROPIC) == 0
                || SetWindowExtEx(self.dc, logical.0, logical.1, null_mut()) == 0
                || SetViewportExtEx(self.dc, physical.0, physical.1, null_mut()) == 0
            {
                return Err("Не удалось установить масштаб панели".into());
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
            let b = CreateSolidBrush(rgb(color));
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
            DeleteObject(b);
        }
    }
    fn text(&self, x: i32, y: i32, width: i32, s: &str, c: u32, style: usize) {
        unsafe {
            let old = SelectObject(
                self.dc,
                self.fonts[self.system_font.get() as usize][style % 3],
            );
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
                    | if style >= 3 { DT_RIGHT } else { 0 },
            );
            SelectObject(self.dc, old);
        }
    }
    fn pill(&self, x: i32, y: i32, w: i32, h: i32, r: i32, color: u32) {
        unsafe {
            let brush = CreateSolidBrush(rgb(color));
            let old = SelectObject(self.dc, brush);
            let pen = SelectObject(self.dc, GetStockObject(NULL_PEN));
            RoundRect(self.dc, x, y, x + w + 1, y + h + 1, r, r);
            SelectObject(self.dc, pen);
            SelectObject(self.dc, old);
            DeleteObject(brush);
        }
    }
    pub fn settings(
        &self,
        c: &Config,
        advanced: bool,
        package_status: &str,
        keys: &str,
        error: &str,
    ) -> (i32, i32) {
        self.system_font.set(c.system_font);
        self.rect(0, 0, MENU.0, MENU.1, BG);
        self.text(20, 12, 144, "Настройки", INK, 2);
        self.pill(164, 12, 144, 32, 9, if c.general { ACCENT } else { BOX });
        self.text(
            176,
            17,
            120,
            if c.general {
                "‹ Профили"
            } else {
                "Общие"
            },
            if c.general { BG } else { ACCENT },
            1,
        );
        for (x, label) in [
            (
                320,
                if advanced && !c.general {
                    "‹ Основные"
                } else {
                    "Подробнее ›"
                },
            ),
            (476, "Диагностика"),
        ] {
            self.pill(x, 12, 144, 32, 9, BOX);
            self.text(x + 12, 17, 126, label, ACCENT, 1);
        }
        if c.general {
            self.text(20, 65, 262, "Для всех профилей", INK, 1);
            self.pill(302, 59, 318, 34, 9, BOX);
            self.text(316, 65, 82, "Шрифт", DIM, 0);
            let face = if !self.registration.available() {
                "Segoe UI"
            } else if c.system_font {
                "Segoe UI   ›"
            } else {
                "IBM Plex Sans   ›"
            };
            self.text(404, 65, 200, face, ACCENT, 4);
            let toggle = |on| {
                if on {
                    "Включено"
                } else {
                    "Выключено"
                }
            };
            for (i, (title, value, note)) in [
                (
                    "Показывать оверлей",
                    if c.everywhere {
                        "Во всех окнах"
                    } else {
                        "Только в играх"
                    },
                    "Для отдельной программы откройте её и нажмите ПКМ по значку в трее.",
                ),
                (
                    "Скрыть или вернуть",
                    crate::hide_key(c.hide_key).1,
                    "Выбранная клавиша будет действовать во всех приложениях.",
                ),
                (
                    "Запускать при входе в Windows",
                    toggle(c.startup),
                    "Ярлык ведёт к этой копии FastestMon. Не перемещайте её после настройки.",
                ),
                (
                    "Запрашивать права администратора",
                    toggle(c.elevate),
                    "При обычном запуске появится UAC. При отказе часть датчиков недоступна.",
                ),
            ]
            .iter()
            .enumerate()
            {
                let y = 100 + 98 * i as i32;
                self.pill(20, y, 600, 88, 12, BOX);
                self.text(36, y + 14, 368, title, INK, 1);
                self.pill(414, y + 8, 192, 34, 9, BG);
                self.text(428, y + 14, 160, value, ACCENT, 1);
                self.text(36, y + 51, 568, note, DIM, 0);
            }
            let warn = if c.temp_warn_c == 0 {
                "Порог: Выкл".into()
            } else {
                format!("Порог: ≥ {} °C", c.temp_warn_c)
            };
            let accent = accent_color(c.accent);
            for (x, title, col) in [
                (20, format!("Акцент: {}", accent_name(c.accent)), accent),
                (223, warn, if c.temp_warn_c > 0 { WARN_COLOR } else { INK }),
                (
                    426,
                    format!("Блоки: {}", block_order_name(c.block_order)),
                    INK,
                ),
            ] {
                self.pill(x, 494, 194, 32, 8, BOX);
                self.text(x + 10, 499, 160, &title, col, 0);
                self.text(x + 174, 499, 14, "›", ACCENT, 1);
            }
            self.text(
                20,
                536,
                600,
                &format!(
                    "Правил приложений — {}     ·     CPU — {}",
                    c.rules.len(),
                    match package_status {
                        "ok" => "PawnIO работает",
                        "missing" => "нет PawnIO",
                        "access_denied" => "нужны права",
                        "unsupported" => "нет поддержки",
                        "disabled" => "отключён",
                        _ => "нет данных",
                    }
                ),
                DIM,
                0,
            );
            self.text(
                20,
                560,
                600,
                if error.is_empty() {
                    "Нажмите на строку для выбора. Сохраните изменения кнопкой «Применить»."
                } else {
                    error
                },
                if error.is_empty() { DIM } else { WAIT_COLOR },
                0,
            );
        } else {
            for (i, name) in MODES.iter().enumerate() {
                let x = 20 + i as i32 * 204;
                let selected = c.current == i;
                self.pill(x, 58, 192, 36, 10, if selected { ACCENT } else { BOX });
                self.text(x + 14, 65, 164, name, if selected { BG } else { INK }, 1);
            }
            let p = &c.layouts[c.current];
            if advanced {
                for (i, (label, value)) in options(p, c.current == 2).into_iter().enumerate() {
                    let x = 20 + (i / 8) as i32 * 310;
                    let y = 110 + (i % 8) as i32 * 44;
                    self.text(x, y + 5, 184, label, INK, 0);
                    self.pill(x + 184, y, 106, 32, 8, BOX);
                    self.text(
                        x + 193,
                        y + 5,
                        84,
                        &value,
                        if value == "Выкл" { DIM } else { ACCENT },
                        0,
                    );
                    self.text(x + 274, y + 5, 14, "›", ACCENT, 1);
                }
            } else {
                for (x, y, title, col) in [
                    (20, 104, "КАДРЫ", ACCENT),
                    (20, 247, "ВИДЕОКАРТА", BLUE),
                    (330, 104, "ПРОЦЕССОР", ACCENT),
                    (330, 303, "ПАМЯТЬ", LILAC),
                ] {
                    self.text(x, y, 144, title, col, 1);
                    self.rect(x + 140, y + 11, 149, 1, BOX);
                }
                for (id, (x, y)) in CONTROLS.iter().copied().enumerate() {
                    let (name, active) = match id {
                        14 => ("Статистика FPS", p.lows),
                        15 => ("Датчики GPU", p.sensors),
                        _ => (FEATURES[id], p.enabled[id]),
                    };
                    self.text(
                        x,
                        y,
                        if id == 0 || id == 2 { 145 } else { 244 },
                        name,
                        if active { INK } else { DIM },
                        0,
                    );
                    if id == 0 || id == 2 {
                        let value = if id == 0 {
                            format!("{} мс", p.readout_ms)
                        } else {
                            format!("{} с", p.graph_seconds)
                        };
                        self.pill(x + 150, y, 92, 22, 8, BOX);
                        self.text(x + 158, y, 64, &value, ACCENT, 0);
                        self.text(x + 224, y, 14, "›", ACCENT, 1);
                    }
                    self.pill(
                        x + 254,
                        y + 3,
                        34,
                        16,
                        16,
                        if active { ACCENT } else { 0x394352 },
                    );
                    self.pill(
                        x + if active { 274 } else { 256 },
                        y + 5,
                        12,
                        12,
                        12,
                        if active { BG } else { INK },
                    );
                }
                self.rect(20, 394, 600, 1, BOX);
                let position = match (p.right, p.bottom) {
                    (false, false) => "Сверху слева",
                    (true, false) => "Сверху справа",
                    (true, true) => "Снизу справа",
                    (false, true) => "Снизу слева",
                };
                for (i, (name, value)) in [
                    ("Строк в списке", format!("{}", p.rows)),
                    ("Масштаб", format!("{}%", p.scale)),
                    ("Непрозрачность", format!("{}%", p.opacity)),
                    ("Положение", position.to_string()),
                ]
                .iter()
                .enumerate()
                {
                    let x = 20 + i as i32 * 152;
                    self.text(x, 403, 144, name, DIM, 0);
                    self.pill(x, 430, 144, 32, 8, BOX);
                    if i < 3 {
                        self.text(x + 12, 435, 18, "−", ACCENT, 1);
                        self.text(x + 119, 435, 18, "+", ACCENT, 1);
                        self.text(x + 53, 435, 58, value, INK, 1);
                    } else {
                        self.text(x + 10, 435, 123, value, INK, 1);
                    }
                }
            }
            if advanced {
                let gpu = if p.extra.gpu.is_empty() {
                    "Авто"
                } else {
                    &p.extra.gpu
                };
                let mon = if p.extra.monitor == 0 {
                    "Монитор: Авто".into()
                } else {
                    format!("Монитор: #{}", p.extra.monitor)
                };
                self.text(20, 468, 160, "Видеокарта", BLUE, 0);
                self.pill(184, 463, 272, 32, 8, BOX);
                self.text(196, 468, 238, gpu, INK, 0);
                self.text(436, 468, 16, "›", ACCENT, 1);
                self.pill(464, 463, 156, 32, 8, BOX);
                self.text(
                    474,
                    468,
                    124,
                    &mon,
                    if p.extra.monitor > 0 { ACCENT } else { INK },
                    0,
                );
                self.text(600, 468, 16, "›", ACCENT, 1);
                self.text(20, 510, 160, "Источник GPU", BLUE, 0);
                for (i, title) in ["Авто", "WDDM", "Intel IGCL", "NVML"].iter().enumerate() {
                    let x = 184 + 110 * i as i32;
                    let selected = p.extra.driver as usize == i;
                    self.pill(x, 505, 106, 32, 8, if selected { ACCENT } else { BOX });
                    self.text(x + 12, 510, 94, title, if selected { BG } else { INK }, 0);
                }
            }
            for (i, key) in keys
                .split("    ")
                .take(if advanced { 0 } else { 6 })
                .enumerate()
            {
                let x = 20 + 310 * (i % 2) as i32;
                let y = 474 + 24 * (i / 2) as i32;
                if let Some((title, shortcut)) = key
                    .rsplit_once(' ')
                    .map(|parts| key.strip_prefix("Вид ").map_or(parts, |v| ("Вид", v)))
                {
                    self.text(x, y, 168, title, DIM, 0);
                    self.text(
                        x + 168,
                        y,
                        120,
                        shortcut,
                        if shortcut == "занято" {
                            0xffaf89
                        } else {
                            INK
                        },
                        4,
                    );
                }
            }
            if advanced {
                self.pill(426, 548, 194, 32, 8, BOX);
                self.text(
                    438,
                    553,
                    176,
                    if p.extra.ram_speed {
                        "Скорость RAM    Вкл"
                    } else {
                        "Скорость RAM    Выкл"
                    },
                    if p.extra.ram_speed { ACCENT } else { DIM },
                    0,
                );
            }
            if advanced && error.is_empty() {
                let active = p.extra.cpu_sensors.unwrap_or(c.current != 1);
                let status = if !p.enabled[6] {
                    "блок CPU выключен"
                } else if !active {
                    "выкл"
                } else {
                    match package_status {
                        "ok" => "работает",
                        "missing" => "не установлен",
                        "disabled" => "отключено при запуске",
                        "access_denied" => "нужны права администратора",
                        "unsupported" => "нет поддержки CPU",
                        "partial" => "не все данные",
                        "no_data" => "нет данных",
                        "" => "проверка после применения",
                        _ => "ошибка драйвера",
                    }
                };
                self.pill(20, 548, 394, 32, 8, BOX);
                self.text(
                    32,
                    553,
                    370,
                    &format!("CPU   ·   PawnIO   ·   {status}"),
                    if active && p.enabled[6] { ACCENT } else { DIM },
                    0,
                );
            } else {
                self.text(
                    20,
                    554,
                    if advanced { 400 } else { 600 },
                    if error.is_empty() {
                        "Нажмите на время у FPS или графика, чтобы изменить интервал."
                    } else {
                        error
                    },
                    if error.is_empty() { DIM } else { 0xffaf89 },
                    0,
                );
            }
        }
        for (i, label) in ["Выход", "Отмена", "Применить"].iter().enumerate() {
            let x = 20 + i as i32 * 204;
            self.pill(x, 590, 192, 36, 10, if i == 2 { ACCENT } else { BOX });
            self.text(x + 14, 597, 164, label, if i == 2 { BG } else { INK }, 1);
        }
        self.preview(c);
        MENU
    }

    fn preview(&self, c: &Config) {
        self.rect(640, 0, 336, 646, 0x191b2a);
        self.text(660, 16, 200, "Предпросмотр", INK, 1);
        self.text(828, 16, 128, "Пример данных", DIM, 3);
        let layout = &c.layouts[c.current];
        let data = example_data();
        let mut view = FrameView::new();
        view.mean = Some(8.33);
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
            summary.push_str(&format!("\n≥ {} мс    0 / 1 000", layout.extra.stutter_ms));
        }
        let render = || self.overlay(c, &data, 1, "DXGI ETW", &view, &summary);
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
                .min(304. / w as f64)
                .min(542. / h as f64);
            let (pw, ph) = ((w as f64 * scale) as i32, (h as f64 * scale) as i32);
            let x = if layout.right { 960 - pw } else { 656 };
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
            SetViewportOrgEx(self.dc, pts[0].x, pts[0].y, null_mut());
            render();
            RestoreDC(self.dc, saved);
        }
        self.text(
            656,
            608,
            300,
            &format!(
                "{}  ·  {}%  ·  Непрозрачность {}%",
                MODES[c.current], layout.scale, layout.opacity
            ),
            DIM,
            0,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn graph(&self, x: i32, y: i32, w: i32, h: i32, values: &[f64], max: f64, c: u32) {
        self.rect(x, y, w, h, BOX);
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
            let area = CreateSolidBrush(rgb(0x44375e));
            let trace = c == ACCENT;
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
    pub fn overlay(
        &self,
        c: &Config,
        s: &Snapshot,
        pid: u32,
        source: &str,
        view: &FrameView,
        summary: &str,
    ) -> (i32, i32) {
        self.system_font.set(c.system_font);
        let p = &c.layouts[c.current];
        let e = p.enabled;
        let full = c.current == 2;
        let wide = full
            || (e[5] && p.extra.shared == Some(true))
            || (e[13] && p.extra.commit == Some(true))
            || p.extra.core_clocks;
        let w = if wide { 400 } else { 296 };
        self.rect(0, 0, if c.current == 1 { 1024 } else { w }, 1400, BG);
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
                    DIM,
                    0,
                );
                y += 22;
            }
            if p.extra.battery
                && let Some(line) = &s.battery
            {
                self.text(12, y, w - 24, line, LILAC, 0);
                y += 22;
            }
            for summary in summary.lines() {
                self.text(
                    12,
                    y,
                    w - 24,
                    summary,
                    if summary.starts_with("REC") {
                        0xffaf89
                    } else {
                        DIM
                    },
                    0,
                );
                y += 24;
            }
            y
        };
        let avg = view.mean.unwrap_or(f64::NAN);
        let frames = &view.bars;
        let fps = if avg.is_finite() {
            format!("{:.0} FPS", 1000. / avg)
        } else {
            "— FPS".into()
        };
        let ms = if avg.is_finite() {
            format!("{avg:.2} мс")
        } else {
            "— мс".into()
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
                (0, fps),
                (1, ms),
                (3, format!("GPU  {gpu}")),
                (4, format!("VRAM  {video}")),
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
                        WAIT_COLOR
                    } else {
                        INK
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
                self.text(12, y, 150, &fps, INK, 2);
            }
            if e[1] {
                self.text(w - 140, y + 5, 128, &ms, LILAC, 4);
            }
            if e[0] || e[1] {
                y += 32;
            }
            let status = match source {
                "ETW access denied" => "FPS · нужны права или PresentMon",
                "Waiting for PresentMon frames" => "Ожидание PresentMon",
                "Waiting for frames" => "Ожидание кадров",
                _ => source,
            };
            if view.waiting_ms > 0 {
                self.text(12, y, w - 170, status, DIM, 0);
                self.text(
                    w - 170,
                    y,
                    158,
                    &format!("Нет пакета {} мс", view.waiting_ms),
                    WAIT_COLOR,
                    3,
                );
                y += 22;
            } else if full || view.mean.is_none() || !e[0] || !e[1] {
                self.text(12, y, w - 24, status, DIM, 0);
                y += 22;
            } else {
                let short = match source {
                    "DXGI ETW" => "ETW",
                    "DxgKrnl ETW" => "KMT",
                    "PresentMon SDK" => "PM SDK",
                    "PresentMon" => "PM",
                    _ => "",
                };
                self.text(134, y - 27, w - 236, short, DIM, 0);
            }
        }
        y = extras(y);
        self.details(c, s, pid, frames, &clocks, false, (w, y))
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
        let p = &c.layouts[c.current];
        let full = c.current == 2;
        let e = p.enabled;
        let table = |video: bool, mut y: i32| {
            for (i, rows, label, extra, col) in [
                (5, &s.gpu_rows, "VRAM", "Из ОЗУ", BLUE),
                (13, &s.ram_rows, "RAM", "Коммит", LILAC),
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
                if full || strip || column || !e[i - 1] {
                    self.rect(12, y, w - 24, 1, BOX);
                    self.text(
                        12,
                        y + 1,
                        146,
                        if full {
                            "Процесс / PID"
                        } else {
                            "Процесс"
                        },
                        DIM,
                        0,
                    );
                    self.text(right - 90, y + 1, 90, label, col, 4);
                    if column {
                        self.text(right, y + 1, 96, extra, DIM, 3);
                    }
                    y += 24;
                }
                if rows.is_empty() {
                    self.text(12, y, w - 24, "Нет данных", DIM, 0);
                    y += if full { 22 } else { 19 };
                }
                let mut warning = false;
                for r in ranked(rows, pid, if limit == 0 { p.rows } else { limit }, i == 5) {
                    let invalid = i == 5 && s.video.is_some_and(|used| r.bytes > used);
                    warning |= invalid;
                    let active_row = pid != 0 && r.pid == pid;
                    if active_row {
                        let row_h = if full || percent { 36 } else { 20 };
                        self.pill(6, y - 2, w - 12, row_h, 6, 0x1d2338);
                    }
                    let name = r.name.trim_end_matches(".exe");
                    self.text(
                        12,
                        y,
                        right - 106,
                        name,
                        if pid == r.pid { col } else { INK },
                        0,
                    );
                    self.text(
                        right - 94,
                        y,
                        94,
                        &if invalid {
                            "— *".into()
                        } else {
                            size(r.bytes)
                        },
                        INK,
                        3,
                    );
                    if column {
                        self.text(right, y, 96, &r.extra.map_or("—".into(), size), DIM, 3);
                    }
                    if full || percent {
                        if full {
                            self.text(12, y + 18, 140, &format!("PID {}", r.pid), DIM, 0);
                        }
                        let capacity = if i == 5 { s.capacity } else { Some(s.total) };
                        if percent
                            && let Some(total) =
                                capacity.filter(|&t| !invalid && t > 0 && r.bytes <= t)
                        {
                            let ratio = r.bytes as f64 / total as f64;
                            self.text(
                                w - 106,
                                y + 18,
                                94,
                                &format!("{:.1}%", ratio * 100.),
                                DIM,
                                3,
                            );
                            let start = if full { 144 } else { 12 };
                            let bar = w - 112 - start;
                            self.rect(start, y + 27, bar, 3, BOX);
                            if r.bytes > 0 {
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
                if i == 5 {
                    for r in rows.iter().filter(|r| r.compositor()) {
                        let label = if r.name.eq_ignore_ascii_case("csrss.exe")
                            || r.name.eq_ignore_ascii_case("csrss")
                        {
                            "CSRSS · вкл. общие"
                        } else {
                            "DWM · вкл. общие"
                        };
                        self.text(12, y, right - 106, label, DIM, 0);
                        let invalid = s.video.is_some_and(|used| r.bytes > used);
                        warning |= invalid;
                        if invalid {
                            self.text(right - 94, y, 94, "— *", WAIT_COLOR, 3);
                        } else {
                            self.text(right - 94, y, 94, &size(r.bytes), DIM, 3);
                        }
                        if column {
                            self.text(right, y, 96, &r.extra.map_or("—".into(), size), DIM, 3);
                        }
                        y += if full { 22 } else { 19 };
                        if full {
                            self.text(12, y, 140, &format!("PID {}", r.pid), DIM, 0);
                            y += 20;
                        }
                    }
                }
                if warning {
                    self.text(12, y, w - 24, "* Счётчик выше итога VRAM", DIM, 0);
                    y += if full { 22 } else { 19 };
                }
            }
            y
        };
        let meter = |used: Option<u64>, total: Option<u64>, y: i32, color| {
            if let (Some(n), Some(d)) = (used, total)
                && d > 0
            {
                self.rect(12, y, w - 24, 3, BOX);
                self.rect(
                    12,
                    y,
                    ((n.min(d) as f64 / d as f64) * (w - 24) as f64).round() as i32,
                    3,
                    color,
                );
            }
        };
        let accent = accent_color(c.accent);
        let warn = (c.temp_warn_c > 0).then_some(f64::from(c.temp_warn_c));
        let is_hot = |v: Option<f64>| warn.zip(v).is_some_and(|(limit, val)| val >= limit);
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
            self.graph(12, y + 4, w - 24, height, frames, max, accent);
            y += height + 10;
        }
        let order = match c.block_order {
            1 => [1usize, 0, 2],
            2 => [2, 1, 0],
            _ => [0, 1, 2],
        };
        let mut drew_section = false;
        for block in order {
            match block {
                0 => {
                    if drew_section && !strip && (e[3] || p.sensors || e[4]) && y > 8 {
                        self.rect(12, y + 4, w - 24, 1, BOX);
                        y += 7;
                    }
                    let before = y;
                    if !strip && e[3] {
                        y += 4;
                        self.text(12, y, 90, "GPU", BLUE, 1);
                        self.text(104, y, w - 116, &pct(s.gpu_busy), INK, 4);
                        y += 23;
                    }
                    if p.sensors {
                        let t = &s.sensors;
                        let value = |v: Option<f64>| v.map_or("—".into(), |x| format!("{x:.0}"));
                        if full || !p.extra.gpu.is_empty() {
                            self.text(
                                12,
                                y,
                                w - 24,
                                if s.gpu.is_empty() {
                                    "GPU · нет данных"
                                } else {
                                    &s.gpu
                                },
                                BLUE,
                                0,
                            );
                            y += 22;
                        }
                        if s.telemetry == "WDDM" {
                            let mut lines: Vec<(String, u32)> = Vec::new();
                            if let Some(temp) = t.core_c {
                                let hot = is_hot(Some(temp));
                                lines.push((
                                    format!("GPU    {temp:.1} °C{}", if hot { "  !" } else { "" }),
                                    if hot { WARN_COLOR } else { DIM },
                                ));
                            }
                            if let Some(f) = t.memory_mhz {
                                lines.push((format!("VRAM    {f:.0} МГц"), DIM));
                            }
                            if t.core_mhz.is_some() || t.voltage_mv.is_some() {
                                let v = t.voltage_mv.map_or("—".into(), |v| format!("{v}"));
                                lines.push((
                                    format!("Узел 0    {} МГц    {v} мВ", value(t.core_mhz)),
                                    DIM,
                                ));
                            }
                            if let Some(rpm) = t.fans.first() {
                                lines.push((format!("Вентилятор    {rpm} об/мин"), DIM));
                            } else if let Some(pct) = t.fan_percent {
                                lines.push((format!("Вентилятор    {pct}%"), DIM));
                            }
                            if let Some(power) = t.power_percent {
                                lines.push((format!("Мощность    {power:.1}%"), DIM));
                            }
                            if lines.is_empty() {
                                lines.push(("WDDM    нет показаний".into(), DIM));
                            }
                            for (line, col) in lines {
                                self.text(12, y, w - 24, &line, col, 0);
                                y += 19;
                            }
                        } else if s.telemetry.is_empty() {
                            self.text(12, y, w - 24, "Датчики GPU недоступны", DIM, 0);
                            y += 22;
                        } else {
                            let hot_gpu = is_hot(t.core_c);
                            let hot_vram = is_hot(t.memory_c);
                            let lines = [
                                (
                                    format!(
                                        "{} °C    {} МГц    {} Вт{}",
                                        value(t.core_c),
                                        value(t.core_mhz),
                                        value(t.gpu_watts),
                                        if hot_gpu { "  !" } else { "" }
                                    ),
                                    if hot_gpu { WARN_COLOR } else { DIM },
                                ),
                                (
                                    format!(
                                        "VRAM    {} °C    {} МГц{}",
                                        value(t.memory_c),
                                        value(t.memory_mhz),
                                        if hot_vram { "  !" } else { "" }
                                    ),
                                    if hot_vram { WARN_COLOR } else { DIM },
                                ),
                                (
                                    if !t.fans.is_empty() {
                                        format!(
                                            "{} об/мин",
                                            t.fans
                                                .iter()
                                                .map(u32::to_string)
                                                .collect::<Vec<_>>()
                                                .join("  /  ")
                                        )
                                    } else if let Some(pct) = t.fan_percent {
                                        format!("Вентилятор    {pct}%")
                                    } else {
                                        "Вентиляторы    —".into()
                                    },
                                    DIM,
                                ),
                            ];
                            for (line, col) in lines {
                                self.text(12, y, w - 24, &line, col, 0);
                                y += 19;
                            }
                        }
                    }
                    if !strip && e[4] {
                        y += 4;
                        self.text(12, y, 90, "VRAM", BLUE, 1);
                        self.text(104, y, w - 116, &memory(s.video, s.capacity), INK, 4);
                        y += 23;
                        meter(s.video, s.capacity, y, BLUE);
                        y += 2;
                    }
                    y = table(true, y);
                    if y > before {
                        drew_section = true;
                    }
                }
                1 => {
                    if drew_section && !strip && e[6] && y > 8 {
                        self.rect(12, y + 4, w - 24, 1, BOX);
                        y += 7;
                    }
                    let before = y;
                    if !strip && e[6] {
                        y += 4;
                        self.text(12, y, 90, "CPU", accent, 1);
                        self.text(104, y, w - 116, &pct(s.cpu), INK, 4);
                        y += 23;
                    }
                    if e[6]
                        && p.extra.cpu_sensors.unwrap_or(c.current != 1)
                        && (s.package.celsius.is_some()
                            || s.package.watts.is_some()
                            || s.package.throttling)
                    {
                        let name = if s.package.amd { "Tctl   " } else { "" };
                        let temp = s.package.celsius.map_or("—".into(), |t| format!("{t:.0}"));
                        let watts = s.package.watts.map_or("—".into(), |w| format!("{w:.1}"));
                        let hot_cpu = is_hot(s.package.celsius);
                        let tag = match (s.package.throttling, hot_cpu) {
                            (true, true) => "  ·  THROT !",
                            (true, false) => "  ·  THROT",
                            (false, true) => "  !",
                            (false, false) => "",
                        };
                        let col = if hot_cpu {
                            WARN_COLOR
                        } else if s.package.throttling {
                            0xffaf89
                        } else {
                            DIM
                        };
                        self.text(
                            12,
                            y,
                            w - 24,
                            &format!("{name}{temp} °C    {watts} Вт{tag}"),
                            col,
                            0,
                        );
                        y += 19;
                    }
                    if !clocks.is_empty() {
                        self.text(
                            12,
                            y,
                            w - 24,
                            &format!("{} МГц", clocks.join("    ")),
                            DIM,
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
                                .map_or("Эфф. —".into(), |v| format!("Эфф. ≈ {v:.0} МГц")),
                            DIM,
                            0,
                        );
                        y += 22;
                    }
                    if e[11] {
                        self.graph(12, y + 3, w - 24, 24, &s.loads, 100., BLUE);
                        y += 32;
                        if p.extra.thread_labels && !s.loads.is_empty() {
                            let step = s.loads.len().div_ceil(((w - 24) / 34) as usize);
                            for n in (0..s.loads.len()).step_by(step) {
                                self.text(
                                    12 + n as i32 * (w - 24) / s.loads.len() as i32,
                                    y,
                                    36,
                                    &n.to_string(),
                                    DIM,
                                    0,
                                );
                            }
                            y += 20;
                        }
                    }
                    if p.extra.core_clocks {
                        self.text(12, y, w - 24, "Ядра   ·   МГц", accent, 0);
                        y += 22;
                        let columns = ((w - 24) / 92) as usize;
                        for row in s.core_mhz.chunks(columns) {
                            for (col, (core, mhz)) in row.iter().enumerate() {
                                self.text(
                                    12 + 92 * col as i32,
                                    y,
                                    88,
                                    &format!("{core:02}  {mhz}"),
                                    INK,
                                    0,
                                );
                            }
                            y += 20;
                        }
                        if s.core_mhz.is_empty() {
                            self.text(12, y, w - 24, "Нет данных", DIM, 0);
                            y += 22;
                        }
                    }
                    if y > before {
                        drew_section = true;
                    }
                }
                _ => {
                    if drew_section && !strip && e[12] && y > 8 {
                        self.rect(12, y + 4, w - 24, 1, BOX);
                        y += 7;
                    }
                    let before = y;
                    if !strip && e[12] {
                        y += 4;
                        self.text(12, y, 90, "RAM", LILAC, 1);
                        self.text(
                            104,
                            y,
                            w - 116,
                            &memory(Some(s.used), Some(s.total)),
                            INK,
                            4,
                        );
                        y += 23;
                        meter(Some(s.used), Some(s.total), y, LILAC);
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
                                DIM,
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
                                "RAM    — МТ/с".to_string()
                            } else {
                                format!("RAM    {rates} МТ/с")
                            },
                            LILAC,
                            0,
                        );
                        y += 22;
                    }
                    y = table(false, y);
                    if y > before {
                        drew_section = true;
                    }
                }
            }
        }
        if y == 8 {
            self.text(12, y, w - 24, "Нет выбранных показателей", DIM, 0);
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
            for f in self.fonts.into_iter().flatten() {
                DeleteObject(f);
            }
            DeleteDC(self.dc);
        }
    }
}
fn size(b: u64) -> String {
    if b >= 1 << 30 {
        format!("{:.2} ГиБ", b as f64 / 1073741824.)
    } else {
        format!("{:.1} МиБ", b as f64 / 1048576.)
    }
}
fn pct(v: Option<f64>) -> String {
    v.map_or("—".into(), |v| format!("{v:.0}%"))
}
fn memory(v: Option<u64>, cap: Option<u64>) -> String {
    match (v, cap) {
        (Some(v), Some(c)) if c > 0 => format!(
            "{:.1} / {:.1} ГиБ",
            v as f64 / 1073741824.,
            c as f64 / 1073741824.
        ),
        (Some(v), _) if v > 0 => size(v),
        _ => "—".into(),
    }
}
pub enum Action {
    Page,
    Diagnostic,
    Apply,
    Cancel,
    Exit,
    None,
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
fn next_value<T: Copy + PartialEq>(options: &[T], current: T) -> T {
    let i = options.iter().position(|v| *v == current).unwrap_or(0);
    options[(i + 1) % options.len()]
}
fn options(p: &Layout, full: bool) -> [(&'static str, String); 16] {
    let e = &p.extra;
    let flag = |on: bool| {
        if on {
            "Вкл".to_owned()
        } else {
            "Выкл".to_owned()
        }
    };
    let ms = |x: u16, default: &str| {
        if x == 0 {
            default.to_owned()
        } else {
            format!("{x} мс")
        }
    };
    let rows = |n: usize| {
        if n == 0 {
            format!("Общ. {}", p.rows)
        } else {
            n.to_string()
        }
    };
    [
        ("Часы", flag(e.clock)),
        ("Батарея", flag(e.battery)),
        ("Подписи потоков", flag(e.thread_labels)),
        ("Частоты ядер", flag(e.core_clocks)),
        ("Порог статтера", ms(e.stutter_ms, "Выкл")),
        ("Шкала графика", ms(e.graph_max, "Авто")),
        (
            "Высота графика",
            format!(
                "{} px",
                if e.graph_height == 0 {
                    44
                } else {
                    e.graph_height
                }
            ),
        ),
        ("Статистика FPS", flag(p.lows)),
        ("Строк VRAM", rows(e.gpu_rows)),
        ("Общая GPU", flag(e.shared.unwrap_or(full))),
        ("Доля VRAM", flag(e.gpu_percent.unwrap_or(full))),
        ("Строк RAM", rows(e.ram_rows)),
        ("Коммит RAM", flag(e.commit.unwrap_or(full))),
        ("Доля RAM", flag(e.ram_percent.unwrap_or(full))),
        ("Средний FPS", flag(!e.hide_avg)),
        (
            "Низкие FPS",
            match (e.hide_one, e.hide_tenth) {
                (false, false) => "Оба",
                (true, false) => "0,1%",
                (false, true) => "1%",
                (true, true) => "Выкл",
            }
            .into(),
        ),
    ]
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
        7 => p.lows = !p.lows,
        8 => e.gpu_rows = (e.gpu_rows + 1) % 11,
        9 => flip(&mut e.shared),
        10 => flip(&mut e.gpu_percent),
        11 => e.ram_rows = (e.ram_rows + 1) % 11,
        12 => flip(&mut e.commit),
        13 => flip(&mut e.ram_percent),
        14 => {
            e.hide_avg = !e.hide_avg;
            p.lows = true;
        }
        15 => {
            (e.hide_one, e.hide_tenth) = next_value(
                &[(false, false), (false, true), (true, false), (true, true)],
                (e.hide_one, e.hide_tenth),
            );
            p.lows = true;
        }
        _ => {}
    }
}
#[cfg(test)]
fn click(c: &mut Config, x: i32, y: i32) -> Action {
    menu_click(c, x, y, false)
}
pub fn menu_click(c: &mut Config, x: i32, y: i32, advanced: bool) -> Action {
    if x >= 640 {
        return Action::None;
    }
    if (12..44).contains(&y) {
        return match x {
            164..308 => {
                c.general = !c.general;
                Action::None
            }
            320..464 => {
                c.general = false;
                Action::Page
            }
            476..620 => Action::Diagnostic,
            _ => Action::None,
        };
    }
    if c.general && y < 590 {
        if (302..620).contains(&x) && (59..93).contains(&y) {
            c.system_font = !c.system_font;
        }
        if (20..620).contains(&x) && (100..492).contains(&y) && (y - 100) % 98 < 88 {
            match (y - 100) / 98 {
                0 => c.everywhere = !c.everywhere,
                1 => c.hide_key = (c.hide_key + 1) % 3,
                2 => c.startup = !c.startup,
                _ => c.elevate = !c.elevate,
            }
        }
        if (494..526).contains(&y) {
            match x {
                20..214 => c.accent = (c.accent + 1) % 5,
                223..417 => c.temp_warn_c = next_value(&TEMP_WARNS, c.temp_warn_c),
                426..620 => c.block_order = (c.block_order + 1) % 3,
                _ => {}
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
    if advanced && (505..537).contains(&y) && (184..620).contains(&x) && (x - 184) % 110 < 106 {
        c.layouts[c.current].extra.driver = ((x - 184) / 110) as u8;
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
            14 => p.lows = !p.lows,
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
        590..626 if x % 204 < 192 => {
            return match x / 204 {
                0 => Action::Exit,
                1 => Action::Cancel,
                _ => Action::Apply,
            };
        }
        _ => {}
    }
    Action::None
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
fn packet_wait_is_not_a_frame_and_speed_survives_reset() {
    let mut view = FrameView::new();
    let mut layout = Config::default().layouts[0].clone();
    layout.graph_seconds = 6;
    layout.readout_ms = 1000;
    view.configure(&layout);
    view.update(7, 0, &[5.; 40], &[5.; 40], true);
    assert_eq!(view.bars.iter().filter(|v| **v > 0.).count(), 5);
    let bars = view.bars;
    view.update(7, 499, &[5.], &[], false);
    assert_eq!(view.waiting_ms, 0);
    view.update(7, 897, &[5.], &[], false);
    assert_eq!(view.waiting_ms, 750);
    assert_eq!(bars, view.bars);
    view.update(7, 900, &[10.], &[10.; 90], false);
    assert_eq!(view.waiting_ms, 0);
    assert_eq!(view.mean, Some(5.));
    view.update(7, 1001, &[10.], &[10.; 10], false);
    assert_eq!(view.mean, Some(10.));
    view.update(8, 2000, &[], &[], true);
    assert_eq!(view.waiting_ms, 0);
    assert_eq!(view.graph_seconds, 6);
    assert_eq!(view.mean, None);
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
                14 => p.lows = !p.lows,
                15 => p.sensors = !p.sensors,
                _ => p.enabled[id] = !p.enabled[id],
            }
            click(&mut c, x + 271, y + 8);
            assert_eq!(c, expected);
        }
    }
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
        panel.graph(10, 12, 300, 40, &[6.25, 16.67, 10.], 20., ACCENT);
        assert_ne!(unsafe { LPtoDP(panel.dc, &mut end, 1) }, 0);
        assert_eq!((end.x, end.y), size);
        assert!(panel.extent.0 >= size.0 && panel.extent.1 >= size.1);
        assert_eq!(
            panel.settings(&Config::default(), false, "", "", ""),
            logical
        );
    }
}

#[test]
fn global_controls_preserve_layout_and_do_not_serialize_ui_state() {
    let mut c = Config::default();
    let original = c.layouts.clone();
    click(&mut c, 180, 20);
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
        battery: Some("Батарея   72%".into()),
        core_mhz: (0..18).map(|i| (i, 4200)).collect(),
        cpu: Some(27.),
        gpu_busy: Some(93.),
        video: Some(3 << 30),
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
        ram_rates: vec![6400],
        adapter_key: None,
        telemetry: "IGCL",
        sensors: crate::intel::Sensors {
            core_c: Some(64.),
            memory_c: Some(68.),
            core_mhz: Some(2770.),
            memory_mhz: Some(2406.),
            gpu_watts: Some(151.),
            fans: vec![1600, 1614, 1593],
            fan_percent: None,
            power_percent: None,
            voltage_mv: None,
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
            bytes: (1200 >> i) << 20,
            extra: Some(108 << 20),
        };
        data.ram_rows.push(r.clone());
        data.gpu_rows.push(r);
    }
    data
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
    for i in [0, 1, 2, 3, 5, 4] {
        c.general = i == 5;
        let (w, h) = if i == 5 {
            canvas.settings(&c, false, "ok", "", "")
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
            canvas.settings(
                &c,false,"",
                "Профиль Ctrl+Alt+F7    Вид Ctrl+Alt+F8    Меню Ctrl+Alt+F10    Выход Alt+F12    Запись CSV Alt+F11    Сброс статистики Alt+F5",
                "",
            )
        } else {
            c.current = i;
            canvas.overlay(
                &c,
                &data,
                1,
                "DXGI ETW",
                &view,
                if c.layouts[i].lows {
                    "AVG 121    1% 82    0,1% 70"
                } else {
                    ""
                },
            )
        };
        assert!(w <= 1024 && h <= 1400 && h > 24);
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
            let path = std::path::PathBuf::from(dir).join(format!("panel{i}-{w}-{h}.raw"));
            std::fs::write(path, pixels).unwrap();
        }
    }
}

#[test]
fn advanced_controls_are_local_to_current_profile() {
    let mut c = Config::default();
    let original = c.clone();
    menu_click(&mut c, 396, 521, true);
    assert_eq!(c.layouts[0].extra.driver, 1);
    menu_click(&mut c, 480, 521, true);
    assert_eq!(c.layouts[0].extra.driver, 2);
    menu_click(&mut c, 245, 521, true);
    assert!(matches!(
        menu_click(&mut c, 500, 30, false),
        Action::Diagnostic
    ));
    assert!(matches!(menu_click(&mut c, 400, 30, true), Action::Page));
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
    assert_eq!(canvas.settings(&restored, true, "ok", "", ""), MENU);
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
    assert_eq!((c.accent, c.temp_warn_c, c.block_order), (1, 75, 1));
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
        (loaded.accent, loaded.temp_warn_c, loaded.block_order),
        (1, 75, 2)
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
