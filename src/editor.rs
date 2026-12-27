//! Settings navigation and hit testing use the same logical coordinates.
//! No window or navigation state is serialized with the monitoring profiles.
use super::*;
use crate::{locale::tr, visibility};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    Overview,
    #[default]
    Overlay,
    Details,
    Sensors,
    Blocks,
    Games,
    Keys,
    Alerts,
    Records,
    Diagnostic,
    General,
    About,
}

use Page::*;
const PAGES: [Page; 12] = [
    Overview, Overlay, Details, Sensors, Blocks, Games, Keys, Alerts, Records, Diagnostic, General,
    About,
];
const PAGE_SIZE: usize = 7;

impl Page {
    fn label(self) -> &'static str {
        match self {
            Overview => tr("Overview", "Обзор"),
            Overlay => tr("Overlay", "Оверлей"),
            Details => tr("Details", "Подробнее"),
            Sensors => tr("Sensors", "Датчики"),
            Blocks => tr("Layout", "Конструктор"),
            Games => tr("App profiles", "Профили игр"),
            Keys => tr("Shortcuts", "Горячие клавиши"),
            Alerts => tr("Alerts", "Уведомления"),
            Records => tr("Benchmarks", "Замеры"),
            Diagnostic => tr("Diagnostics", "Диагностика"),
            General => tr("General", "Общие"),
            About => tr("About", "О программе"),
        }
    }

    fn icon(self) -> char {
        match self {
            Overview => '\u{e80f}',
            Overlay => '\u{e7f4}',
            Details => '\u{e9e9}',
            Sensors => '\u{e9d2}',
            Blocks => '\u{e8a9}',
            Games => '\u{e7fc}',
            Keys => '\u{e765}',
            Alerts => '\u{ea8f}',
            Records => '\u{e9d9}',
            Diagnostic => '\u{e90f}',
            General => '\u{e713}',
            About => '\u{e946}',
        }
    }
}

fn nav_y(i: usize) -> i32 {
    60 + (i as i32) * 41 + (i >= 5) as i32 * 14 + (i >= 10) as i32 * 14
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shell {
    pub width: i32,
    pub nav: i32,
    pub left: i32,
    pub preview: i32,
}

impl Shell {
    pub fn new(width: i32) -> Self {
        let nav = if width >= 1120 || (832..976).contains(&width) {
            192
        } else {
            64
        };
        let preview = if width >= 976 { width - nav - 640 } else { 0 };
        Self {
            width,
            nav,
            left: (width + nav - preview - 640) / 2,
            preview,
        }
    }

    fn item(self, x: i32, y: i32) -> Option<Page> {
        if !(8..self.nav - 8).contains(&x) {
            return None;
        }
        PAGES
            .iter()
            .copied()
            .enumerate()
            .find(|(i, _)| (nav_y(*i)..nav_y(*i) + 37).contains(&y))
            .map(|(_, p)| p)
    }

    pub fn draggable(self, x: i32, y: i32) -> bool {
        (0..48).contains(&y) && x < self.left + if self.preview == 0 { 460 } else { 640 }
    }
}

#[derive(Default, PartialEq, Clone, Debug)]
pub struct Editor {
    pub advanced: bool,
    special: Option<Page>,
    pub live: bool,
    enlarged: bool,
    pub hovered: Option<Page>,
    help: Option<usize>,
    pub apps: Vec<String>,
    first: usize,
}

impl Editor {
    pub fn page(&self, c: &Config) -> Page {
        if let Some(page) = self.special {
            page
        } else if c.general {
            if c.alerts_page { Alerts } else { General }
        } else if c.sensor_page {
            if c.edit_blocks { Blocks } else { Sensors }
        } else if self.advanced {
            Details
        } else {
            Overlay
        }
    }

    pub fn showing_live(&self, shell: Shell) -> bool {
        self.live && (shell.preview > 0 || self.enlarged)
    }

    pub fn sampling(&self, shell: Shell) -> bool {
        self.showing_live(shell) || self.special == Some(Overview)
    }

    pub fn hover(&mut self, shell: Shell, x: i32, y: i32) {
        self.hovered = shell.item(x, y);
        let x = x - shell.left;
        self.help = if (478..530).contains(&y) {
            match x {
                20..212 => Some(16),
                224..416 => Some(17),
                428..620 => Some(18),
                _ => None,
            }
        } else {
            CONTROLS
                .iter()
                .position(|&(a, b)| (a..a + 290).contains(&x) && (b..b + 24).contains(&y))
        };
    }

    pub fn full_preview(&self) -> bool {
        self.enlarged
    }
    pub fn leave_preview(&mut self) -> bool {
        std::mem::take(&mut self.enlarged)
    }

    fn navigate(&mut self, c: &mut Config, page: Page, history: &[String]) -> Action {
        c.listening = None;
        self.enlarged = false;
        self.hovered = None;
        self.help = None;
        match page {
            Records => return Action::Benchmarks,
            Diagnostic => return Action::Diagnostic,
            _ => {}
        }
        c.general = matches!(page, General | Alerts);
        c.alerts_page = page == Alerts;
        c.sensor_page = matches!(page, Sensors | Blocks);
        c.edit_blocks = page == Blocks;
        c.edit_rows = false;
        self.advanced = page == Details;
        self.special = matches!(page, Overview | Games | Keys | About).then_some(page);
        if page == Overview {
            // Start the dashboard and preview on the same hardware snapshot.
            self.live = true;
        }
        self.apps.clear();
        if page == Games {
            self.first = 0;
            self.apps = history.to_vec();
            for app in c.rules.keys().chain(c.app_profiles.keys()) {
                if !self.apps.contains(app) {
                    self.apps.push(app.clone())
                }
            }
        }
        Action::None
    }

    pub fn click(
        &mut self,
        shell: Shell,
        c: &mut Config,
        history: &[String],
        x: i32,
        y: i32,
    ) -> Action {
        if let Some(page) = shell.item(x, y) {
            return self.navigate(c, page, history);
        }
        let x = x - shell.left;
        if x < 0 {
            return Action::None;
        }
        if shell.preview == 0 && (460..620).contains(&x) && (10..46).contains(&y) {
            self.enlarged = !self.enlarged;
            c.listening = None;
            return Action::None;
        }
        if shell.preview == 0 && self.enlarged {
            if (20..440).contains(&x) && (10..46).contains(&y) {
                self.live = !self.live;
            }
            return Action::None;
        }
        if x >= 640 {
            if shell.preview > 0
                && (12..46).contains(&y)
                && x >= 640 + shell.preview - 130
                && x < 640 + shell.preview - 12
            {
                self.live = !self.live;
            }
            return Action::None;
        }
        c.listening = None;
        if y >= 590 {
            return footer(x, y);
        }
        if y < 50 {
            return Action::None;
        }
        match self.special {
            Some(Keys) => {
                if (20..620).contains(&x) && (98..518).contains(&y) && (y - 98) % 70 < 60 {
                    c.listening = Some(((y - 98) / 70) as usize);
                }
            }
            Some(Games) => {
                if (522..562).contains(&y) {
                    if (20..122).contains(&x) {
                        self.first = self.first.saturating_sub(PAGE_SIZE)
                    }
                    if (518..620).contains(&x) && self.first + PAGE_SIZE < self.apps.len() {
                        self.first += PAGE_SIZE
                    }
                }
                if (99..505).contains(&y)
                    && (y - 99) % 58 < 50
                    && let Some(app) = self.apps.get(self.first + ((y - 99) / 58) as usize)
                {
                    if (310..450).contains(&x) {
                        match c.rules.get(app) {
                            None => {
                                c.rules.insert(app.clone(), true);
                            }
                            Some(true) => {
                                c.rules.insert(app.clone(), false);
                            }
                            Some(false) => {
                                c.rules.remove(app);
                            }
                        }
                    } else if (460..612).contains(&x) {
                        let active = c.editing_app.as_ref() == Some(app);
                        let old = if active && c.app_profiles.contains_key(app) {
                            Some(c.current)
                        } else {
                            c.app_profiles.get(app).copied()
                        };
                        let next = old.map_or(0, |v| v + 1);
                        if next < c.layouts.len() {
                            c.app_profiles.insert(app.clone(), next);
                            if active {
                                c.current = next;
                            }
                        } else {
                            c.app_profiles.remove(app);
                        }
                    }
                }
            }
            Some(Overview) => {
                if (424..464).contains(&y) && (426..620).contains(&x) {
                    return Action::Diagnostic;
                }
            }
            Some(About) => {
                if (20..310).contains(&x) && (272..312).contains(&y) {
                    return Action::Update;
                }
                if (330..620).contains(&x) && (272..312).contains(&y) {
                    return Action::OpenBenchmarks;
                }
            }
            _ => return menu_click(c, x, y, self.advanced),
        }
        Action::None
    }
}

pub struct Feed<'a> {
    pub data: &'a Snapshot,
    pub target: u32,
    pub source: &'a str,
    pub view: &'a FrameView,
    pub summary: &'a str,
}

pub struct Panel<'a> {
    pub shell: Shell,
    pub editor: &'a Editor,
    pub package: &'a str,
    pub keys: &'a [String],
    pub applied: bool,
    pub dirty: bool,
    pub error: &'a str,
    pub feed: Option<Feed<'a>>,
    pub updating: bool,
}

impl Canvas {
    fn sidebar(&self, p: &Panel, active: Page) {
        let col = self.palette.get();
        let nav = p.shell.nav;
        let expanded = nav >= 180;
        self.rect(0, 0, nav, 646, col.panel);
        self.rect(nav - 1, 0, 1, 646, col.tile);
        if expanded {
            self.text(20, 14, 164, tr("Settings", "Настройки"), col.ink, 2);
        } else {
            self.glyph(32, 28, '\u{e713}', col.muted);
        }
        for (i, page) in PAGES.into_iter().enumerate() {
            let y = nav_y(i);
            let selected = active == page;
            let hover = p.editor.hovered == Some(page);
            if i == 5 || i == 10 {
                self.rect(16, y - 10, nav - 32, 1, col.tile);
            }
            if selected || hover {
                self.round_box(
                    (8, y, nav - 16, 37),
                    12,
                    if selected {
                        crate::shape::mix(col.panel, col.accent, 11)
                    } else {
                        col.tile
                    },
                    col.panel,
                );
                if selected {
                    self.rect(8, y + 9, 3, 19, col.accent);
                }
            }
            let ink = if selected {
                col.accent
            } else if hover {
                col.ink
            } else {
                col.muted
            };
            self.glyph(32, y + 18, page.icon(), ink);
            if expanded {
                self.text(
                    52,
                    y + 7,
                    nav - 64,
                    page.label(),
                    ink,
                    usize::from(selected),
                );
            }
        }
        self.rect(16, 578, nav - 32, 1, col.tile);
        if expanded {
            self.text(
                20,
                598,
                155,
                concat!("FastestMon  ", env!("CARGO_PKG_VERSION")),
                col.muted,
                0,
            );
        } else {
            self.text(2, 598, 60, env!("CARGO_PKG_VERSION"), col.muted, 6);
        }
    }

    fn glyph(&self, x: i32, y: i32, icon: char, color: u32) {
        unsafe {
            let old = SelectObject(self.dc, self.icons);
            SetTextColor(self.dc, rgb(color));
            let mut r = RECT {
                left: x - 13,
                right: x + 13,
                top: y - 13,
                bottom: y + 13,
            };
            DrawTextW(
                self.dc,
                &(icon as u16),
                1,
                &mut r,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            SelectObject(self.dc, old);
        }
    }

    pub fn panel(&self, c: &Config, p: &Panel) -> (i32, i32) {
        let col = c.theme.palette(c.accent);
        self.palette.set(col);
        self.select_font(c);
        let page = p.editor.page(c);
        let shell = p.shell;
        self.rect(0, 0, shell.width, 646, col.bg);
        if shell.nav > 0 {
            self.sidebar(p, page);
        }
        let saved = unsafe { SaveDC(self.dc) };
        if saved == 0 {
            return (shell.width, 646);
        }
        unsafe {
            OffsetWindowOrgEx(self.dc, -shell.left, 0, null_mut());
        }
        let full = shell.preview == 0 && p.editor.enlarged;
        if !full {
            self.text(20, 12, 430, page.label(), col.ink, 2);
            if p.editor.special.is_some() {
                self.extra_page(c, p, page);
                if !p.error.is_empty() {
                    self.rect(20, 556, 600, 26, col.bg);
                    self.text(20, 558, 600, p.error, col.warning, 0);
                }
            } else {
                self.controls(c, p.editor.advanced, p.package, p.error);
                if page == Overlay
                    && p.error.is_empty()
                    && let Some(id) = p.editor.help
                {
                    self.rect(20, 550, 408, 31, col.bg);
                    self.text(20, 554, 408, help(id), col.muted, 0);
                }
            }
            self.footer(p.applied, p.dirty);
        }
        if shell.preview == 0 {
            self.pill(460, 10, 160, 36, 12, col.tile);
            self.text(
                460,
                17,
                160,
                if full {
                    tr("Back", "Назад")
                } else {
                    tr("Preview", "Предпросмотр")
                },
                col.accent,
                7,
            );
            if full {
                self.preview(c, p, 0, 640);
            }
        } else {
            self.preview(c, p, 640, shell.preview);
        }
        unsafe {
            RestoreDC(self.dc, saved);
        }
        self.palette.set(col);
        if shell.nav == 64
            && let Some(h) = p.editor.hovered
        {
            let idx = PAGES.iter().position(|v| *v == h).unwrap();
            let y = nav_y(idx);
            self.round_box((68, y, 174, 37), 10, col.ink, col.bg);
            self.text(78, y + 7, 154, h.label(), col.bg, 1);
        }
        self.grip(shell.width);
        (shell.width, 646)
    }

    fn extra_page(&self, c: &Config, p: &Panel, page: Page) {
        let col = self.palette.get();
        let (ink, muted, accent) = (col.ink, col.muted, col.accent);
        let button = |x, y, w, label: &str| {
            self.pill(x, y, w, 40, 12, col.tile);
            self.text(x + 4, y + 9, w - 8, label, accent, 7);
        };
        match page {
            Keys => {
                self.text(
                    20,
                    59,
                    600,
                    tr(
                        "Choose an action and press the new shortcut.",
                        "Выберите действие и нажмите новое сочетание клавиш.",
                    ),
                    muted,
                    0,
                );
                for (i, title) in crate::hotkeys::titles().iter().enumerate() {
                    let y = 98 + 70 * i as i32;
                    let listening = c.listening == Some(i);
                    let shortcut = if listening {
                        tr("Press keys…", "Нажмите…").to_owned()
                    } else {
                        p.keys
                            .get(i)
                            .cloned()
                            .unwrap_or_else(|| crate::hotkeys::requested(c, i).label())
                    };
                    self.pill(20, y, 600, 60, 14, col.panel);
                    self.text(38, y + 19, 320, title, ink, 1);
                    self.round_box(
                        (388, y + 11, 216, 38),
                        12,
                        if listening { accent } else { col.tile },
                        col.panel,
                    );
                    self.text(
                        396,
                        y + 19,
                        200,
                        &shortcut,
                        if listening {
                            col.bg
                        } else if shortcut == tr("In use", "Занято") {
                            col.warning
                        } else {
                            accent
                        },
                        7,
                    );
                }
                self.text(
                    20,
                    529,
                    600,
                    tr(
                        "Backspace resets a shortcut. Esc cancels the edit.",
                        "Backspace возвращает исходное сочетание. Esc отменяет ввод.",
                    ),
                    muted,
                    0,
                );
            }
            Games => {
                let apps = &p.editor.apps;
                let start = p.editor.first;
                self.text(20, 60, 290, tr("Application", "Приложение"), muted, 1);
                self.text(310, 60, 140, tr("Visibility", "Видимость"), muted, 7);
                self.text(460, 60, 152, tr("Profile", "Профиль"), muted, 7);
                if apps.is_empty() {
                    self.text(
                        20,
                        217,
                        600,
                        tr("No recent apps yet", "Нет недавних приложений"),
                        ink,
                        8,
                    );
                    self.text(
                        20,
                        264,
                        600,
                        tr(
                            "Open a game, then return to this page.",
                            "Откройте игру и вернитесь к списку.",
                        ),
                        muted,
                        6,
                    );
                }
                for (i, app) in apps.iter().skip(start).take(PAGE_SIZE).enumerate() {
                    let y = 99 + 58 * i as i32;
                    self.pill(20, y, 600, 50, 12, col.panel);
                    let active =
                        c.editing_app.as_ref() == Some(app) && c.app_profiles.contains_key(app);
                    self.text(
                        34,
                        y + 3,
                        268,
                        visibility::name(app),
                        if active { accent } else { ink },
                        1,
                    );
                    self.text(34, y + 24, 268, app, muted, 0);
                    let rule = match c.rules.get(app) {
                        None => tr("Auto", "Авто"),
                        Some(true) => tr("Show", "Показывать"),
                        Some(false) => tr("Hide", "Скрывать"),
                    };
                    let profile = c
                        .app_profiles
                        .get(app)
                        .map(|&v| modes()[if active { c.current } else { v }])
                        .unwrap_or(tr("Global", "Общий"));
                    for (x, w, label) in [(310, 140, rule), (460, 152, profile)] {
                        self.round_box((x, y + 8, w, 34), 10, col.tile, col.panel);
                        self.text(x + 4, y + 14, w - 8, &format!("{label}  ›"), accent, 6);
                    }
                }
                if start > 0 {
                    button(20, 522, 102, tr("‹ Back", "‹ Назад"));
                }
                if start + PAGE_SIZE < apps.len() {
                    button(518, 522, 102, tr("Next ›", "Далее ›"));
                }
                self.text(
                    122,
                    531,
                    396,
                    tr(
                        "Click a value to cycle it.",
                        "Нажмите значение, чтобы изменить его.",
                    ),
                    muted,
                    6,
                );
            }
            Overview => {
                let Some(feed) = &p.feed else { return };
                let d = feed.data;
                self.text(
                    20,
                    58,
                    600,
                    if d.gpu.is_empty() {
                        tr("Reading hardware…", "Опрос оборудования…")
                    } else {
                        &d.gpu
                    },
                    muted,
                    1,
                );
                for (i, (title, value, ratio, tint)) in [
                    ("GPU", pct(d.gpu_busy), d.gpu_busy, col.gpu),
                    (
                        "VRAM",
                        memory(d.video, d.capacity),
                        percent(d.video, d.capacity),
                        col.gpu,
                    ),
                    ("CPU", pct(d.cpu), d.cpu, accent),
                    (
                        "RAM",
                        memory(Some(d.used), Some(d.total)),
                        percent(Some(d.used), Some(d.total)),
                        col.memory,
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let x = 20 + (i as i32 % 2) * 306;
                    let y = 104 + (i as i32 / 2) * 148;
                    self.pill(x, y, 294, 134, 16, col.panel);
                    self.text(x + 18, y + 14, 254, title, tint, 1);
                    self.text(x + 18, y + 48, 262, &value, ink, 2);
                    self.rect(x + 18, y + 104, 258, 5, col.tile);
                    if let Some(v) = ratio {
                        self.rect(
                            x + 18,
                            y + 104,
                            (2.58 * v.clamp(0., 100.)).round() as i32,
                            5,
                            tint,
                        );
                    }
                }
                self.text(
                    20,
                    430,
                    386,
                    &format!("{}  ·  {}", tr("Profile", "Профиль"), modes()[c.current]),
                    ink,
                    1,
                );
                button(426, 424, 194, Diagnostic.label());
                self.text(
                    20,
                    491,
                    600,
                    tr(
                        "Readings refresh every second. A dash means no data.",
                        "Обновление раз в секунду. Прочерк означает, что данных нет.",
                    ),
                    muted,
                    0,
                );
            }
            About => {
                self.pill(20, 64, 600, 176, 16, col.panel);
                self.text(
                    44,
                    91,
                    540,
                    concat!("FastestMon  ", env!("CARGO_PKG_VERSION")),
                    ink,
                    2,
                );
                self.text(44, 142, 540, "Windows x64   ·   Rust   ·   MIT", accent, 1);
                self.text(44, 182, 540, "github.com/Ruventium/FastestMon", muted, 0);
                button(
                    20,
                    272,
                    290,
                    if p.updating {
                        tr("Checking…", "Проверка…")
                    } else {
                        tr("Check for updates", "Проверить обновления")
                    },
                );
                button(330, 272, 290, tr("Recordings folder", "Папка замеров"));
                self.text(
                    20,
                    350,
                    600,
                    tr(
                        "If an update is available, the release page opens in your browser.",
                        "Если есть обновление, в браузере откроется страница релиза.",
                    ),
                    muted,
                    0,
                );
            }
            _ => {}
        }
    }
}

fn help(index: usize) -> &'static str {
    match index {
        0 => tr(
            "FPS readout refresh interval.",
            "Интервал обновления счётчика FPS.",
        ),
        1 => tr(
            "Average duration of a frame, in ms.",
            "Среднее время одного кадра в мс.",
        ),
        2 => tr(
            "Frame times over the selected time span.",
            "Время кадров за выбранный период.",
        ),
        3 => tr(
            "GPU utilization on the selected adapter.",
            "Загрузка выбранной видеокарты.",
        ),
        4 => tr(
            "+ RAM shows free VRAM and estimated evictions per sample.",
            "+ ОЗУ показывает остаток и оценку вытеснений за опрос.",
        ),
        5 => tr(
            "+ DWM includes DWM and CSRSS. Do not sum shared resources.",
            "+ DWM добавляет DWM и CSRSS. Общие ресурсы повторяются.",
        ),
        6 => tr(
            "Overall processor utilization.",
            "Общая загрузка процессора.",
        ),
        7 => tr(
            "Performance core or CPU frequency.",
            "Частота производительных ядер или CPU.",
        ),
        8 => tr(
            "Efficiency core frequency.",
            "Частота энергоэффективных ядер.",
        ),
        9 => tr(
            "Low power efficiency core frequency.",
            "Частота ядер с низким энергопотреблением.",
        ),
        10 => tr(
            "Clock rate including time spent idle.",
            "Частота с учётом времени простоя.",
        ),
        11 => tr(
            "Load on each logical processor.",
            "Нагрузка каждого логического процессора.",
        ),
        12 => tr(
            "System memory in use and total capacity.",
            "Занятая и доступная системе память.",
        ),
        13 => tr(
            "Processes ranked by physical memory usage.",
            "Процессы по объёму занятой ОЗУ.",
        ),
        14 => tr(
            "Average over up to 3,000 frame intervals.",
            "Среднее по последним 3 000 интервалам.",
        ),
        15 => tr(
            "Customize readings on the Sensors page.",
            "Показатели выбираются в разделе «Датчики».",
        ),
        16 => tr(
            "Slowest 1% of frames. Requires 100 intervals.",
            "Худший 1% кадров. Нужно 100 интервалов.",
        ),
        17 => tr(
            "Slowest 0.1%. Requires 1,000 intervals.",
            "Худшие 0,1%. Нужно 1 000 интервалов.",
        ),
        _ => tr(
            "Frame generation. Manual factors are estimates.",
            "Генерация кадров. Множитель даёт оценку.",
        ),
    }
}

fn percent(used: Option<u64>, total: Option<u64>) -> Option<f64> {
    Some(used? as f64 * 100. / total.filter(|&v| v > 0)? as f64)
}

#[cfg(test)]
pub(super) fn select(c: &mut Config, page: Page) -> Action {
    let i = PAGES.iter().position(|v| *v == page).unwrap();
    Editor::default().click(Shell::new(1168), c, &[], 30, nav_y(i) + 15)
}

#[test]
fn editor_pages_in_multiple_languages() {
    let mut canvas = Canvas::new(null_mut()).unwrap();
    let mut c = Config::default();
    let apps = vec![
        r"C:\Games\Demo\demo.exe".to_owned(),
        r"C:\Games\Example.exe".to_owned(),
    ];
    let mut ed = Editor::default();
    let data = example_data();
    for (j, lang) in [
        crate::locale::Language::Russian,
        crate::locale::Language::English,
    ]
    .into_iter()
    .enumerate()
    {
        lang.activate();
        for (i, page) in PAGES.iter().enumerate() {
            if matches!(page, Diagnostic | Records) {
                continue;
            }
            for width in [1168, 1032, 820] {
                let shell = Shell::new(width);
                canvas.prepare((width, 646), (width, 646)).unwrap();
                ed.click(shell, &mut c, &apps, 30, nav_y(i) + 16);
                assert_eq!(ed.page(&c), *page);
                let dims = canvas.panel(
                    &c,
                    &Panel {
                        shell,
                        editor: &ed,
                        package: "ok",
                        keys: &[],
                        applied: false,
                        dirty: false,
                        error: "",
                        feed: Some(Feed {
                            data: &data,
                            target: 0,
                            source: "",
                            view: &FrameView::new(),
                            summary: "",
                        }),
                        updating: false,
                    },
                );
                assert_eq!(dims, (width, 646));
                save_preview(&canvas, 200 + j * 20 + i, width, 646);
            }
        }
    }
}

#[test]
fn navigation_preserves_the_draft_and_binds_games() {
    let shell = Shell::new(1168);
    let mut ed = Editor::default();
    let app = "game.exe".to_owned();
    let prior = Config::default();
    let mut c = prior.clone();
    ed.navigate(&mut c, Games, std::slice::from_ref(&app));
    ed.click(shell, &mut c, &[], shell.left + 350, 121);
    ed.click(shell, &mut c, &[], shell.left + 484, 121);
    ed.click(shell, &mut c, &[], shell.left + 484, 121);
    assert_eq!(c.rules.get(&app), Some(&true));
    assert_eq!(c.app_profiles.get(&app), Some(&1));
    ed.navigate(&mut c, Keys, &[]);
    ed.click(shell, &mut c, &[], shell.left + 466, 120);
    assert_eq!(c.listening, Some(0));
    ed.navigate(&mut c, Blocks, &[]);
    assert_eq!(c.listening, None);
    assert!(c.edit_blocks);
    ed.navigate(&mut c, Overlay, &[]);
    assert!(!c.edit_blocks && !c.sensor_page);
    assert_eq!(c.applied(&prior).profile_for(&app), 1);
    assert_eq!(prior.profile_for(&app), 0);
    for width in [720, 832, 976, 1090, 1168] {
        let s = Shell::new(width);
        let x = if s.preview == 0 {
            ed.click(s, &mut c, &[], s.left + 500, 22);
            s.left + 92
        } else {
            width - 85
        };
        ed.click(s, &mut c, &[], x, 22);
        assert!(ed.live);
        ed.click(s, &mut c, &[], x, 22);
        assert!(!ed.live);
        ed.leave_preview();
    }
}

#[test]
fn live_sampling_tracks_panel_visibility_and_uses_actual_sensors() {
    let mut c = Config::default();
    let mut ed = Editor::default();
    let wide = Shell::new(1168);
    let narrow = Shell::new(824);
    assert!(!ed.sampling(wide));
    ed.navigate(&mut c, Overview, &[]);
    assert!(ed.showing_live(wide));
    assert!(ed.sampling(narrow));
    ed.navigate(&mut c, Overlay, &[]);
    assert!(!ed.sampling(narrow));
    ed.click(narrow, &mut c, &[], narrow.left + 510, 24);
    assert!(ed.sampling(narrow));
    assert!(ed.leave_preview());
    assert!(!ed.sampling(narrow));
    let mut canvas = Canvas::new(null_mut()).unwrap();
    canvas.prepare((1168, 646), (1168, 646)).unwrap();
    let data = Snapshot {
        cpu: Some(50.),
        ..Default::default()
    };
    ed.navigate(&mut c, Overview, &[]);
    canvas.panel(
        &c,
        &Panel {
            shell: wide,
            editor: &ed,
            package: "",
            keys: &[],
            applied: false,
            dirty: false,
            error: "",
            feed: Some(Feed {
                data: &data,
                target: 0,
                source: "",
                view: &FrameView::new(),
                summary: "",
            }),
            updating: false,
        },
    );
    let colors = c.theme.palette(c.accent);
    unsafe {
        assert_eq!(
            GetPixel(canvas.dc, wide.left + 38 + 120, 358),
            rgb(colors.accent)
        );
        assert_eq!(
            GetPixel(canvas.dc, wide.left + 38 + 140, 358),
            rgb(colors.tile)
        );
    }
}

#[test]
fn can_remove_and_rebind_the_game_being_edited() {
    let mut config = Config::default();
    let game = "one.exe".to_owned();
    config.app_profiles.insert(game.clone(), 2);
    let mut c = config.edit_for(&game);
    let mut ed = Editor::default();
    let shell = Shell::new(1168);
    ed.navigate(&mut c, Games, &[]);
    for expected in [None, Some(0), Some(1), Some(2), None] {
        ed.click(shell, &mut c, &[], shell.left + 500, 121);
        let saved = c.applied(&config);
        assert_eq!(saved.app_profiles.get(&game).copied(), expected);
        assert_eq!(saved.current, config.current);
    }
}
