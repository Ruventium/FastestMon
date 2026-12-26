use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use windows_sys::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

pub fn features() -> [&'static str; 14] {
    [
        "FPS",
        crate::locale::tr("Frame time", "Время кадра"),
        crate::locale::tr("Frame graph", "График кадров"),
        "GPU",
        "VRAM",
        crate::locale::tr("VRAM by process", "Процессы VRAM"),
        "CPU",
        crate::locale::tr("P / CPU frequency", "Частота P / CPU"),
        crate::locale::tr("E-core frequency", "Частота E"),
        crate::locale::tr("LPE-core frequency", "Частота LPE"),
        crate::locale::tr("Effective frequency", "Эффективная частота"),
        crate::locale::tr("Thread utilization", "Загрузка потоков"),
        crate::locale::tr("RAM", "ОЗУ"),
        crate::locale::tr("RAM by process", "Процессы ОЗУ"),
    ]
}
pub const READOUT_MS: [u16; 4] = [100, 300, 500, 1000];
pub const GRAPH_SECONDS: [u8; 3] = [3, 6, 9];
pub fn default_readout() -> u16 {
    READOUT_MS[1]
}
pub fn default_graph() -> u8 {
    GRAPH_SECONDS[0]
}
fn opacity_default() -> u8 {
    92
}
pub fn modes() -> [&'static str; 3] {
    [
        crate::locale::tr("Game", "Игра"),
        crate::locale::tr("Strip", "Строка"),
        crate::locale::tr("Detailed", "Подробно"),
    ]
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Layout {
    pub enabled: [bool; 14],
    pub rows: usize,
    pub scale: u32,
    pub right: bool,
    #[serde(default)]
    pub bottom: bool,
    #[serde(default = "opacity_default")]
    pub opacity: u8,
    #[serde(default)]
    pub lows: bool,
    #[serde(default)]
    pub sensors: bool,
    #[serde(default = "default_readout")]
    pub readout_ms: u16,
    #[serde(default = "default_graph")]
    pub graph_seconds: u8,
    #[serde(default)]
    pub extra: Extra,
}
/// The sensor selection is local to one overlay profile. Missing fields in
/// older settings preserve the default display of that metric.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct SensorFields {
    pub order: [usize; 13],
    pub wddm: [bool; 10],
    pub gpu_temp: bool,
    pub gpu_hotspot: bool,
    pub gpu_clock: bool,
    pub gpu_power: bool,
    pub memory_temp: bool,
    pub memory_clock: bool,
    pub fan_rpm: bool,
    pub fan_percent: bool,
    pub voltage: bool,
    pub gpu_throttle: bool,
    pub cpu_temp: bool,
    pub cpu_power: bool,
    pub cpu_throttle: bool,
}
impl Default for SensorFields {
    fn default() -> Self {
        Self {
            order: Self::ORDER,
            wddm: [false; 10],
            gpu_temp: true,
            gpu_hotspot: false,
            gpu_clock: true,
            gpu_power: true,
            memory_temp: true,
            memory_clock: true,
            fan_rpm: true,
            fan_percent: true,
            voltage: false,
            gpu_throttle: true,
            cpu_temp: true,
            cpu_power: true,
            cpu_throttle: true,
        }
    }
}
impl SensorFields {
    // Stable IDs match the sensor switches, grouped by compact overlay row.
    pub const ORDER: [usize; 13] = [0, 2, 3, 9, 4, 5, 1, 8, 6, 7, 10, 11, 12];
    pub const WDDM_IDS: [usize; 6] = [0, 2, 3, 5, 6, 8];
    fn valid(&self) -> bool {
        let mut ids = self.order;
        ids[..10].sort_unstable();
        ids[10..].sort_unstable();
        ids == std::array::from_fn(|i| i)
            && self
                .wddm
                .iter()
                .enumerate()
                .all(|(i, on)| !on || Self::WDDM_IDS.contains(&i))
    }
    pub fn needs_wddm(&self) -> bool {
        (self.gpu_temp && self.wddm[0])
            || (self.gpu_clock && self.wddm[2])
            || (self.gpu_power && self.wddm[3])
            || (self.memory_clock && self.wddm[5])
            || (self.fan_rpm && self.wddm[6])
            || (self.voltage && self.wddm[8])
    }
    pub fn gpu_requested(&self) -> bool {
        self.gpu_temp
            || self.gpu_hotspot
            || self.gpu_clock
            || self.gpu_power
            || self.memory_temp
            || self.memory_clock
            || self.fan_rpm
            || self.fan_percent
            || self.voltage
            || self.gpu_throttle
    }
    pub fn cpu_requested(&self) -> bool {
        self.cpu_temp || self.cpu_power || self.cpu_throttle
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Extra {
    pub gpu: String,
    pub sensor_fields: SensorFields,
    // None follows the global preset, including profiles saved before 1.4.
    pub blocks: Option<[Block; 7]>,
    pub display_latency: bool,
    pub input_latency: bool,
    // 0 preserves automatic sizing. Other widths set a minimum logical width.
    pub overlay_width: u16,
    // FPS / GPU / CPU / RAM. 0 inherits the theme, 1..=5 choose a preset.
    pub section_colors: [u8; 4],
    pub ram_speed: bool,
    pub cpu_sensors: Option<bool>,
    pub driver: u8,
    pub clock: bool,
    pub battery: bool,
    pub thread_labels: bool,
    pub core_clocks: bool,
    pub stutter_ms: u16,
    pub graph_max: u16,
    pub graph_height: u16,
    pub gpu_rows: usize,
    pub ram_rows: usize,
    // 0 auto, 1 off, +N derives total from base, -N derives base from total.
    pub frame_generation: i8,
    // The adapter summary is independent of the per-process shared column.
    pub gpu_memory_breakdown: Option<bool>,
    pub show_compositors: bool,
    pub shared: Option<bool>,
    pub commit: Option<bool>,
    pub gpu_percent: Option<bool>,
    pub ram_percent: Option<bool>,
    pub hide_avg: bool,
    pub hide_one: bool,
    pub hide_tenth: bool,
    pub monitor: u8,
}
pub const THRESHOLDS: [u16; 6] = [0, 25, 33, 50, 75, 100];
pub const LIMITS: [u16; 6] = [0, 8, 16, 33, 50, 100];
pub const HEIGHTS: [u16; 4] = [0, 24, 64, 88];
pub const TEMP_WARNS: [u8; 6] = [0, 75, 80, 85, 90, 95];
pub const GPU_TEMP_ALERTS: [u8; 5] = [75, 80, 85, 90, 95];
pub const CPU_TEMP_ALERTS: [u8; 5] = [80, 85, 90, 95, 100];
pub const MEMORY_ALERTS: [u8; 4] = [80, 85, 90, 95];
pub const BATTERY_ALERTS: [u8; 5] = [10, 15, 20, 25, 30];
pub const REPEAT_MINUTES: [u8; 5] = [5, 10, 15, 30, 60];
pub const FPS_LIMITS: [u16; 10] = [0, 30, 45, 60, 75, 90, 120, 144, 165, 240];

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct AlertConfig {
    pub enabled: bool,
    pub overheat: bool,
    pub gpu_temp_c: u8,
    pub cpu_temp_c: u8,
    pub throttling: bool,
    pub memory: bool,
    pub memory_pct: u8,
    pub battery: bool,
    pub battery_pct: u8,
    pub repeat_min: u8,
}

impl Default for AlertConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            overheat: true,
            gpu_temp_c: 85,
            cpu_temp_c: 95,
            throttling: true,
            memory: true,
            memory_pct: 95,
            battery: true,
            battery_pct: 20,
            repeat_min: 15,
        }
    }
}

impl AlertConfig {
    fn valid(&self) -> bool {
        GPU_TEMP_ALERTS.contains(&self.gpu_temp_c)
            && CPU_TEMP_ALERTS.contains(&self.cpu_temp_c)
            && MEMORY_ALERTS.contains(&self.memory_pct)
            && BATTERY_ALERTS.contains(&self.battery_pct)
            && REPEAT_MINUTES.contains(&self.repeat_min)
    }
}
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Block {
    Graph,
    Gpu,
    Vram,
    VideoApps,
    Cpu,
    Ram,
    RamApps,
}

impl Extra {
    pub fn block_layout(&self, preset: u8) -> [Block; 7] {
        use Block::*;
        self.blocks.unwrap_or(match preset {
            1 => [Graph, Cpu, Gpu, Vram, VideoApps, Ram, RamApps],
            2 => [Graph, Ram, RamApps, Cpu, Gpu, Vram, VideoApps],
            3 => [Graph, Gpu, Vram, VideoApps, Ram, RamApps, Cpu],
            4 => [Graph, Cpu, Ram, RamApps, Gpu, Vram, VideoApps],
            5 => [Graph, Ram, RamApps, Gpu, Vram, VideoApps, Cpu],
            _ => [Graph, Gpu, Vram, VideoApps, Cpu, Ram, RamApps],
        })
    }
    fn valid(&self) -> bool {
        self.blocks.is_none_or(|order| {
            order
                .iter()
                .enumerate()
                .all(|(i, b)| !order[..i].contains(b))
        }) && self.driver <= 4
            && self.sensor_fields.valid()
            && [0, 340, 400, 480].contains(&self.overlay_width)
            && self.section_colors.iter().all(|&v| v <= 5)
            && self.monitor <= 8
            && self.gpu.len() <= 512
            && self.ram_rows <= 10
            && self.gpu_rows <= 10
            && THRESHOLDS.contains(&self.stutter_ms)
            && LIMITS.contains(&self.graph_max)
            && HEIGHTS.contains(&self.graph_height)
    }
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Config {
    pub language: crate::locale::Language,
    pub theme: crate::theme::Theme,
    /// Preferred settings width in 96-DPI units. Zero uses the default size.
    pub panel_width: u16,
    pub everywhere: bool,
    pub system_font: bool,
    pub font_family: String,
    pub accent: u8,
    pub temp_warn_c: u8,
    pub alerts: AlertConfig,
    pub block_order: u8,
    pub fps_limit: u16,
    pub rules: std::collections::BTreeMap<String, bool>,
    pub app_profiles: std::collections::BTreeMap<String, usize>,
    pub hide_key: u8,
    pub bindings: [Option<crate::hotkeys::Binding>; crate::hotkeys::COUNT],
    #[serde(skip)]
    pub listening: Option<usize>,
    #[serde(skip)]
    pub editing_app: Option<String>,
    pub elevate: bool,
    #[serde(skip)]
    pub startup: bool,
    #[serde(skip)]
    pub general: bool,
    #[serde(skip)]
    pub alerts_page: bool,
    #[serde(skip)]
    pub sensor_page: bool,
    #[serde(skip)]
    pub edit_rows: bool,
    #[serde(skip)]
    pub edit_blocks: bool,
    #[serde(skip)]
    pub dragging: Option<usize>,
    pub current: usize,
    pub layouts: [Layout; 3],
}
impl Default for Config {
    fn default() -> Self {
        let mut game = Layout {
            enabled: [true; 14],
            rows: 4,
            scale: 100,
            right: false,
            bottom: false,
            opacity: opacity_default(),
            lows: false,
            sensors: true,
            readout_ms: default_readout(),
            graph_seconds: default_graph(),
            extra: Extra::default(),
        };
        game.enabled[10] = false;
        let mut strip = game.clone();
        strip.sensors = false;
        for n in [2, 5, 7, 8, 9, 11, 13] {
            strip.enabled[n] = false;
        }
        let mut full = game.clone();
        full.enabled[10] = true;
        full.rows = 6;
        full.lows = true;
        Self {
            language: Default::default(),
            theme: Default::default(),
            panel_width: 0,
            current: 0,
            everywhere: false,
            system_font: false,
            font_family: String::new(),
            accent: 0,
            temp_warn_c: 0,
            alerts: AlertConfig::default(),
            block_order: 0,
            fps_limit: 0,
            rules: Default::default(),
            app_profiles: Default::default(),
            hide_key: 0,
            bindings: Default::default(),
            listening: None,
            editing_app: None,
            elevate: false,
            startup: false,
            general: false,
            alerts_page: false,
            sensor_page: false,
            edit_rows: false,
            edit_blocks: false,
            dragging: None,
            layouts: [game, strip, full],
        }
    }
}
pub fn file() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let dir = exe.parent().ok_or(io::ErrorKind::NotFound)?;
    let folder = if dir.join("portable.flag").exists() {
        dir.to_owned()
    } else {
        PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?)
            .join("FastestMon")
    };
    Ok(folder.join("profiles.json"))
}
pub(crate) fn write_atomic_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    fs::create_dir_all(path.parent().ok_or(io::ErrorKind::NotFound)?)?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    {
        use std::io::Write;
        let mut file = fs::File::create_new(&temp)?;
        if let Err(e) = file
            .write_all(&serde_json::to_vec_pretty(value)?)
            .and_then(|_| file.sync_all())
        {
            drop(file);
            let _ = fs::remove_file(&temp);
            return Err(e);
        }
    }
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let src = wide(&temp);
    let dst = wide(path);
    // Retry transient sharing locks from readers or scanners without FILE_SHARE_DELETE.
    let mut last = None;
    for attempt in 0..8u64 {
        if unsafe {
            MoveFileExW(
                src.as_ptr(),
                dst.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } != 0
        {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        let transient = matches!(e.raw_os_error(), Some(5 | 32));
        last = Some(e);
        if !transient || attempt == 7 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15 * (attempt + 1)));
    }
    let _ = fs::remove_file(&temp);
    Err(last.unwrap())
}
impl Config {
    pub fn load(path: &Path) -> io::Result<Self> {
        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        let mut c: Self =
            serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if !crate::hotkeys::valid(&c)
            || c.hide_key > 2
            || c.accent > 4
            || c.font_family.len() > 64
            || !TEMP_WARNS.contains(&c.temp_warn_c)
            || !c.alerts.valid()
            || c.block_order > 5
            || (c.fps_limit != 0 && !(20..=1000).contains(&c.fps_limit))
            || c.current >= c.layouts.len()
            || c.app_profiles.values().any(|&v| v >= c.layouts.len())
            || c.layouts.iter().any(|p| {
                !p.extra.valid()
                    || !READOUT_MS.contains(&p.readout_ms)
                    || !GRAPH_SECONDS.contains(&p.graph_seconds)
                    || !(1..=10).contains(&p.rows)
                    || !(70..=160).contains(&p.scale)
                    || !(30..=100).contains(&p.opacity)
            })
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        // Old profiles could have an enabled statistics row with every field hidden.
        for layout in &mut c.layouts {
            let e = &layout.extra;
            if e.hide_avg && e.hide_one && e.hide_tenth {
                layout.lows = false;
            }
        }
        Ok(c)
    }
    // Preserve the original bytes before allowing a repaired configuration
    // to be saved. Permission and disk errors must not reset user preferences.
    pub fn open(path: &Path) -> io::Result<(Self, String)> {
        match Self::load(path) {
            Ok(c) => Ok((c, String::new())),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                let backup = path.with_file_name(format!("profiles-invalid-{stamp}.json"));
                let mut original = fs::File::open(path)?;
                let mut copy = fs::File::create_new(backup)?;
                io::copy(&mut original, &mut copy)?;
                copy.sync_all()?;
                let previous = Self::load(&path.with_extension("bak"))
                    .ok()
                    .filter(|_| path.with_extension("bak").is_file());
                let note = if previous.is_some() {
                    crate::locale::tr(
                        "Profiles recovered from backup. Click Apply to save them.",
                        "Профили восстановлены из копии. Нажмите «Применить».",
                    )
                } else {
                    crate::locale::tr(
                        "Could not load profiles. The original file was saved. Review the settings.",
                        "Ошибка профилей. Оригинал сохранён. Проверьте настройки.",
                    )
                };
                Ok((previous.unwrap_or_default(), note.to_owned()))
            }
            Err(e) => Err(e),
        }
    }
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if path.is_file()
            && let Ok(previous) = Self::load(path)
        {
            previous.write_atomic(&path.with_extension("bak"))?;
        }
        self.write_atomic(path)
    }
    fn write_atomic(&self, path: &Path) -> io::Result<()> {
        write_atomic_json(path, self)
    }
    pub fn edit_for(&self, app: &str) -> Self {
        let mut draft = self.clone();
        if self.app_profiles.contains_key(app) {
            draft.editing_app = Some(app.to_owned());
            draft.current = self.profile_for(app);
        }
        draft
    }
    // Profile tabs edit shared layouts. For an app with a profile binding,
    // Apply changes that binding while preserving the global selection.
    pub fn applied(&self, original: &Self) -> Self {
        let mut result = self.clone();
        if let Some(app) = result.editing_app.take() {
            if let Some(binding) = result.app_profiles.get_mut(&app) {
                *binding = self.current;
            }
            result.current = original.current;
        }
        result.listening = None;
        result.general = false;
        result.alerts_page = false;
        result.sensor_page = false;
        result.edit_rows = false;
        result.edit_blocks = false;
        result.dragging = None;
        result
    }
    pub fn cycle(&mut self) {
        self.current = (self.current + 1) % 3;
    }
    pub fn profile_for(&self, app: &str) -> usize {
        self.app_profiles
            .get(app)
            .copied()
            .filter(|&v| v < self.layouts.len())
            .unwrap_or(self.current)
    }
    pub fn cycle_for(&mut self, app: &str) {
        if let Some(&bound) = self.app_profiles.get(app) {
            self.app_profiles
                .insert(app.to_owned(), (bound + 1) % self.layouts.len());
        } else {
            self.cycle();
        }
    }
}
#[test]
fn per_app_profile_binding_falls_back_and_persists() {
    let mut cfg = Config::default();
    assert_eq!(cfg.profile_for("z:\\games\\alpha.exe"), 0);
    cfg.app_profiles.insert("z:\\games\\alpha.exe".into(), 2);
    assert_eq!(cfg.profile_for("z:\\games\\alpha.exe"), 2);
    cfg.cycle_for("z:\\games\\alpha.exe");
    assert_eq!(cfg.profile_for("z:\\games\\alpha.exe"), 0);
    assert_eq!(cfg.current, 0);
    cfg.cycle_for("z:\\games\\beta.exe");
    assert_eq!(cfg.current, 1);
    assert_eq!(cfg.profile_for("z:\\games\\beta.exe"), 1);
    let roundtrip: Config = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
    assert_eq!(roundtrip.profile_for("z:\\games\\alpha.exe"), 0);
    assert_eq!(roundtrip.profile_for("z:\\games\\beta.exe"), 1);
    let legacy: Config = serde_json::from_str("{}").unwrap();
    assert!(legacy.app_profiles.is_empty());
}
#[test]
fn persistence() {
    let dir = std::env::temp_dir().join(format!("FastestMon-config-{}", std::process::id()));
    let file = dir.join("settings.json");
    let mut config = Config::default();
    config.layouts[0].rows = 9;
    config.layouts[0].readout_ms = 500;
    config.layouts[0].graph_seconds = 9;
    config.save(&file).unwrap();
    config.cycle();
    config.save(&file).unwrap();
    let got = Config::load(&file).unwrap();
    assert_eq!(got, config);
    // Older profiles had no sensor switch. Preserve their original layout.
    let mut old = serde_json::to_value(&config).unwrap();
    for key in ["everywhere", "hide_key", "rules", "elevate"] {
        old.as_object_mut().unwrap().remove(key);
    }
    for p in old["layouts"].as_array_mut().unwrap() {
        for field in [
            "extra",
            "sensors",
            "opacity",
            "bottom",
            "readout_ms",
            "graph_seconds",
        ] {
            p.as_object_mut().unwrap().remove(field);
        }
    }
    fs::write(&file, serde_json::to_vec(&old).unwrap()).unwrap();
    let migrated = Config::load(&file).unwrap();
    assert!(migrated.layouts.iter().all(|p| !p.sensors));
    assert_eq!(migrated.current, config.current);
    assert_eq!(migrated.layouts[0].graph_seconds, 3);
    assert_eq!(migrated.layouts[0].readout_ms, 300);
    assert_eq!(migrated.layouts[0].rows, 9);
    config.current = 4;
    config.save(&file).unwrap();
    assert!(Config::load(&file).is_err());
    let (recovered, note) = Config::open(&file).unwrap();
    assert_eq!(recovered, migrated);
    assert!(!note.is_empty());
    let invalid = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .find(|v| {
            v.file_name()
                .to_string_lossy()
                .starts_with("profiles-invalid-")
        })
        .unwrap()
        .path();
    assert_eq!(fs::read(&invalid).unwrap(), fs::read(&file).unwrap());
    recovered.save(&file).unwrap();
    assert_eq!(Config::load(&file).unwrap(), migrated);
    fs::remove_file(invalid).unwrap();
    fs::remove_file(file.with_extension("bak")).unwrap();
    fs::remove_file(file).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn editing_a_bound_app_keeps_default_and_other_bindings() {
    let mut cfg = Config::default();
    cfg.app_profiles.insert("a".into(), 2);
    cfg.app_profiles.insert("b".into(), 0);
    let mut draft = cfg.edit_for("a");
    assert_eq!(draft.current, 2);
    draft.current = 1;
    draft.listening = Some(2);
    draft.general = true;
    let saved = draft.applied(&cfg);
    assert_eq!(saved.current, 0);
    assert_eq!(saved.profile_for("a"), 1);
    assert_eq!(saved.profile_for("b"), 0);
    assert!(!saved.general);
    assert!(saved.editing_app.is_none() && saved.listening.is_none());
    let mut other = saved.edit_for("unknown");
    other.current = 2;
    assert_eq!(other.applied(&saved).current, 2);
    assert_eq!(cfg.profile_for("a"), 2);
}

#[test]
fn write_atomic_json_retries_transient_read_lock() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = std::env::temp_dir().join(format!("FastestMon-atomic-retry-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let file = dir.join("profiles.json");
    let initial = Config::default();
    write_atomic_json(&file, &initial).unwrap();

    // FILE_SHARE_READ (1) without FILE_SHARE_DELETE mimics readers blocking MoveFileExW.
    let guard = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&file)
        .unwrap();
    let locker = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(50));
        drop(guard);
    });

    let updated = Config {
        current: 2,
        ..Config::default()
    };
    write_atomic_json(&file, &updated).unwrap();
    locker.join().unwrap();

    assert_eq!(Config::load(&file).unwrap().current, 2);
    fs::remove_file(&file).unwrap();
    fs::remove_dir(&dir).unwrap();
}

#[test]
fn sensor_order_rejects_duplicates_cross_section_moves_and_unsupported_sources() {
    let mut f = SensorFields::default();
    assert!(f.valid());
    f.wddm[0] = true;
    assert!(f.needs_wddm());
    f.gpu_temp = false;
    assert!(!f.needs_wddm());
    f.order.swap(9, 10);
    assert!(!f.valid());
    f.order = SensorFields::ORDER;
    f.order[0] = 2;
    assert!(!f.valid());
    f.order = SensorFields::ORDER;
    f.wddm[1] = true;
    assert!(!f.valid());
}

#[test]
fn block_layout_migrates_all_presets_and_rejects_duplicates() {
    let mut e: Extra = serde_json::from_str("{}").unwrap();
    let orders: Vec<_> = (0..6).map(|id| e.block_layout(id)).collect();
    for (i, order) in orders.iter().enumerate() {
        assert!(!orders[..i].contains(order));
        e.blocks = Some(*order);
        assert!(e.valid());
        assert_eq!(e.block_layout(0), *order);
    }
    e.blocks = Some([Block::Gpu; 7]);
    assert!(!e.valid());
}
