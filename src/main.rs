#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod alerts;
mod amd;
mod analysis;
mod benchmark;
mod chains;
mod checks;
mod config;
mod console;
mod diagnostic_ui;
mod font;
mod frame_view;
mod frames;
mod hotkeys;
mod intel;
mod limiter;
mod locale;
mod memory;
mod metrics;
mod nvidia;
mod pawn;
mod popup;
#[path = "../examples/dxgi_probe.rs"]
mod probe;
mod report_zip;
mod service;
mod shape;
mod startup;
mod theme;
mod tray;
mod ui;
mod update;
mod verification;
mod viewport;
mod visibility;
mod vram;
mod wddm;
use config::Config;
use metrics::{Sampler, Snapshot, wide};
use std::{
    ptr::null_mut,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use ui::{Action, Canvas};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

fn open_benchmarks_folder(window: HWND, root: &std::path::Path) -> std::io::Result<()> {
    let dir = root.join("benchmarks");
    std::fs::create_dir_all(&dir)?;
    use std::os::windows::ffi::OsStrExt;
    let folder = dir
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<u16>>();
    let rc = unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            window,
            wide("open").as_ptr(),
            folder.as_ptr(),
            null_mut(),
            null_mut(),
            SW_SHOWNORMAL,
        )
    };
    if rc as isize <= 32 {
        Err(std::io::Error::other(crate::locale::tr(
            "Could not open the recordings folder",
            "Не удалось открыть папку замеров",
        )))
    } else {
        Ok(())
    }
}

fn main() {
    if let Some(arg) = std::env::args_os().nth(1)
        && (arg == "--install-logon" || arg == "--remove-logon")
    {
        if let Err(e) = startup::logon::configure(arg == "--remove-logon") {
            eprintln!("{e}");
            std::process::exit(1)
        }
        return;
    }
    if std::env::args_os()
        .nth(1)
        .is_some_and(|v| v == "--capture-service")
    {
        frames::broker::dispatch();
        return;
    }
    locale::Language::Auto.activate();
    if diagnostic_ui::dispatch(false) {
        return;
    }
    let result = run();
    service::finish_process(u32::from(result.is_err()));
    if let Err(e) = result {
        if std::env::args_os().any(|a| a == "--smoke" || a == "--compare") {
            eprintln!("{e}");
            std::process::exit(1)
        }
        unsafe {
            MessageBoxW(
                null_mut(),
                wide(&e).as_ptr(),
                wide("FastestMon").as_ptr(),
                MB_ICONERROR,
            );
        }
    }
}
fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().collect();
    if let Some(pos) = args.iter().position(|a| a == "--compare") {
        let a = args.get(pos + 1).ok_or_else(|| {
            crate::locale::tr(
                "Usage — --compare <a.csv> <b.csv> [out.txt]",
                "Использование: --compare <a.csv> <b.csv> [out.txt]",
            )
            .to_owned()
        })?;
        let b = args.get(pos + 2).ok_or_else(|| {
            crate::locale::tr(
                "Usage — --compare <a.csv> <b.csv> [out.txt]",
                "Использование: --compare <a.csv> <b.csv> [out.txt]",
            )
            .to_owned()
        })?;
        let report = benchmark::compare_csv(std::path::Path::new(a), std::path::Path::new(b))
            .map_err(|e| {
                crate::local_format!("CSV comparison failed — {e}", "Ошибка сравнения CSV: {e}")
            })?;
        if let Some(out) = args.get(pos + 3) {
            // A mistyped output path must not truncate either input CSV.
            use std::io::Write;
            let mut file = std::fs::File::create_new(out).map_err(|e| e.to_string())?;
            file.write_all(report.as_bytes())
                .map_err(|e| e.to_string())?;
        }
        print!("{report}");
        return Ok(());
    }
    let value = |key: &str| args.windows(2).find(|w| w[0] == key).map(|w| &w[1]);
    let number = |k: &str| value(k).and_then(|a| a.to_str()?.parse::<u32>().ok());
    let report = value("--smoke");
    let smoke = report.is_some();
    let fixed = number("--pid");
    let path = config::file().map_err(|e| e.to_string())?;
    let admin = unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 };
    let startup_launch = args.iter().any(|v| v == "--startup" || v == "--scheduled");
    let handoff = admin && args.iter().any(|v| v == "--consented");
    let owner = if smoke {
        None
    } else {
        let timeout = if handoff {
            Duration::from_secs(8)
        } else {
            Duration::ZERO
        };
        let claim = tray::Instance::claim(&path, startup_launch || handoff, timeout);
        let Some(instance) = claim.map_err(|e| e.to_string())? else {
            return Ok(());
        };
        Some(instance)
    };
    let (mut cfg, mut error) = if smoke {
        Config::load(&path).map(|c| (c, String::new()))
    } else {
        Config::open(&path)
    }
    .map_err(|e| format!("{} — {e}", path.display()))?;
    cfg.language.activate();
    let mut active_language = cfg.language;
    let mut limiter = limiter::Limiter::new(path.parent().unwrap());
    if !smoke {
        if cfg.elevate && (args.len() == 1 || startup_launch) && !admin {
            match startup::request_admin(if startup_launch {
                startup::Launch::Background
            } else {
                startup::Launch::Interactive
            }) {
                Ok(true) => return Ok(()),
                Ok(false) => {}
                Err(e) if error.is_empty() => error = startup::consent_message(Err(e)),
                Err(_) => {}
            }
        }
        if let Err(e) = limiter.apply(0).and_then(|()| {
            if cfg.fps_limit == 0 {
                Ok(())
            } else {
                limiter.apply(cfg.fps_limit)
            }
        }) {
            cfg.fps_limit = 0;
            if error.is_empty() {
                error = e;
            }
        }
        cfg.startup = startup::enabled(&mut cfg.elevate).unwrap_or(false);
    }
    let mut focus = visibility::Focus::default();
    let mut eligible = fixed.is_some();
    let mut draft = cfg.clone();
    let mut editor = ui::editor::Editor::default();
    let mut shell = ui::editor::Shell::new(1168);
    let mut diagnostic: Option<std::process::Child> = None;
    let mut data = Snapshot::default();
    let mut alert_monitor = alerts::Monitor::default();
    let allowed = !args.iter().any(|v| v == "--no-sensors");
    let mut package_status = if allowed { "" } else { "disabled" };
    let (tx, rx) = mpsc::sync_channel(1);
    type Request = (bool, String, (u8, bool), bool, bool, bool, u32);
    let (control, requests) = mpsc::channel::<Option<Request>>();
    let mut last_request = None;
    let worker = thread::spawn(move || {
        let mut history = vram::History::default();
        let mut drivers = metrics::Drivers::default();
        let mut sampler: Option<Result<Sampler, String>> = None;
        let mut idle_since: Option<std::time::Instant> = None;
        let mut request: Option<Request> = None;
        loop {
            while let Ok(newer) = requests.try_recv() {
                request = newer;
            }
            if let Some((
                sensors,
                ref gpu,
                driver,
                package,
                want_gpu_rows,
                want_ram_rows,
                game_pid,
            )) = request
            {
                if idle_since
                    .take()
                    .is_some_and(|t| t.elapsed() >= Duration::from_secs(2))
                {
                    if let Some(Ok(s)) = sampler.as_mut() {
                        s.reset_baselines();
                    }
                    drivers.package.reset();
                    if package {
                        let _ = drivers.package.sample();
                    }
                    thread::sleep(Duration::from_millis(150));
                }
                // PDH rates need two readings separated by a real interval. Keep
                // cold-start work off the window thread and out of desktop idle.
                let mut result = sampler
                    .get_or_insert_with(|| {
                        let query = Sampler::new();
                        thread::sleep(Duration::from_millis(150));
                        query
                    })
                    .as_mut()
                    .map_err(|e| e.clone())
                    .and_then(|sampler| sampler.sample_with(gpu, want_gpu_rows, want_ram_rows));
                if game_pid != 0
                    && let Ok(s) = &mut result
                    && let Some(key) = s.adapter_key.as_deref()
                {
                    s.game_memory = wddm::process_memory(key, game_pid).unwrap_or_default();
                }
                if let Ok(s) = &mut result {
                    history.observe(s, game_pid, Instant::now());
                } else {
                    history = vram::History::default();
                }
                if sensors && let Ok(s) = &mut result {
                    s.read_sensors(&mut drivers, driver.0);
                    // One extra adapter query at most, only for mixed-source overlays.
                    if driver.1
                        && s.telemetry != "WDDM"
                        && let Some(key) = s.adapter_key.as_deref()
                    {
                        s.overlay_wddm = wddm::sample(key).map(|mut data| {
                            if s.intel_key.is_some() {
                                data.memory_mhz = None;
                            }
                            data
                        });
                    }
                }
                if package && let Ok(s) = &mut result {
                    s.package = drivers.package.sample();
                }
                if result.is_err() {
                    sampler = None;
                }
                if tx
                    .send((
                        (
                            sensors,
                            gpu.clone(),
                            driver,
                            package,
                            want_gpu_rows,
                            want_ram_rows,
                            game_pid,
                        ),
                        result,
                    ))
                    .is_err()
                {
                    break;
                }
                match requests.recv_timeout(Duration::from_secs(1)) {
                    Ok(next) => request = next,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            } else {
                history = vram::History::default();
                idle_since.get_or_insert_with(std::time::Instant::now);
                let Ok(next) = requests.recv() else { break };
                request = next;
            }
        }
    });
    let mut capture = frames::Capture::new();
    let mut view = ui::FrameView::new();
    let mut generation = service::generation::Tracker::default();

    let mut stats = benchmark::Statistics::default();
    let mut recording: Option<benchmark::Recording> = None;
    let mut toggle_record = false;

    let verify_switch = smoke && args.iter().any(|a| a == "--verify-switch");
    if verify_switch && fixed.unwrap_or(0) == 0 {
        return Err("--verify-switch requires --pid".into());
    }
    let live = smoke && fixed.is_some_and(|id| id != 0) && args.iter().any(|a| a == "--show-graph");
    if live {
        cfg = Config::default();
    }
    let mut empty_graph = 0usize;
    let cycles = if verify_switch {
        number("--cycles").unwrap_or(1).clamp(1, 10) as usize
    } else {
        1
    };
    let sdk_from_cycle = number("--sdk-from-cycle").unwrap_or(u32::MAX) as usize;
    let mut comparisons = Vec::new();
    if verify_switch {
        capture.reference = Some(frames::Reference::default());
        if args.iter().any(|a| a == "--trace-sdk") {
            capture.sdk_trace = Some(Default::default());
        }
        comparisons.resize_with(cycles, verification::Comparison::default);
    }
    // Exercise the normal overlay's display tracker without ever using its
    // samples in the independent Present_Start comparison.
    let verify_display = verify_switch && args.iter().any(|a| a == "--verify-display");
    let mut display_batches = vec![0usize; if verify_display { 3 * cycles } else { 0 }];
    let mut phase_batches = vec![0usize; 3 * cycles];
    let mut focus_samples = vec![[0usize; 3]; 3 * cycles];
    let mut phases = vec![0usize; 3 * cycles];
    let test_seconds = if verify_switch {
        15 * cycles as u64
    } else {
        number("--seconds").unwrap_or(6) as u64
    };
    let start = Instant::now();
    let mut log = String::new();
    if capture.sdk_trace.is_some() {
        let frequency = frames::qpc_frequency().ok_or("QPC unavailable")?;
        log.push_str(&format!(
            "trace_start_qpc={} frequency={frequency}\n",
            frames::qpc_now()
        ));
    }
    let mut samples = 0;
    let mut ages = std::collections::BTreeMap::<String, Vec<f64>>::new();
    let mut delivery = benchmark::Delivery::default();
    let mut intervals = 0usize;
    let mut duration_ms = 0.;
    let mut first_frame = None;
    let mut last_frame: Option<u128> = None;
    let mut previous_source = String::new();
    let mut previous_console = None;
    let mut validation = Ok(());
    let mut visible = true;
    // All HWND and GDI operations are confined to this message thread.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = wide("FastestMon-panel");
        let module = GetModuleHandleW(null_mut());
        let wc = WNDCLASSW {
            lpszClassName: class.as_ptr(),
            hInstance: module,
            lpfnWndProc: Some(tray::procedure),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let base = WS_EX_LAYERED | WS_EX_TOOLWINDOW;
        let overlay = base | WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
        let window = CreateWindowExW(
            overlay,
            class.as_ptr(),
            wide("FastestMon").as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            module,
            null_mut(),
        );
        if window.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let mut canvas = Canvas::new(window)
            .ok_or(crate::locale::tr("GDI initialization failed", "Ошибка GDI"))?;
        let display = probe::display::DisplayWatch::new(window);
        let mut last_display = "";
        let mut display_off_seen = false;
        let mut tray = (!smoke).then(|| tray::Tray::install(window, module));
        let (mut keys, conflict) = if smoke {
            (hotkeys::Shortcuts::default(), false)
        } else {
            hotkeys::Shortcuts::start(window, &cfg)
        };
        if conflict && error.is_empty() {
            error = locale::tr(
                "Some shortcuts were busy. Select a row to change the active shortcut.",
                "Часть клавиш занята. Нажмите на строку, чтобы изменить сочетание.",
            )
            .to_owned();
        }
        let mut settings =
            !startup_launch && (!error.is_empty() || args.iter().any(|v| v == "--settings"));
        let mut applied_at: Option<Instant> = None;
        let mut tracking_leave = false;
        let mut last_panel_frame = None::<Instant>;
        let mut last_mode = None;
        let mut previous = None;
        let mut size = ui::MENU;
        let mut target = fixed.unwrap_or_default();
        let mut anchor = GetForegroundWindow();
        let mut was_editing = false;
        let mut settings_pos: Option<(i32, i32)> = None;
        let mut resize: Option<(viewport::Resize, viewport::Viewport)> = None;
        let mut analyzer = analysis::AnalyzerState::default();
        let mut update_rx: Option<std::sync::mpsc::Receiver<update::UpdateStatus>> = None;
        let mut renders: usize = 0;
        let mut msg = MSG::default();
        'main: loop {
            let foreground = GetForegroundWindow();
            if let Some(rx) = &update_rx
                && let Ok(status) = rx.try_recv()
            {
                update_rx = None;
                match status {
                    update::UpdateStatus::Available { tag, url } => {
                        if let Some(t) = &mut tray {
                            t.notify(
                                "FastestMon",
                                &crate::local_format!(
                                    "Update {tag} is available — opening download page.",
                                    "Доступно обновление {tag} — открываю страницу загрузки."
                                ),
                            );
                        }
                        update::open_url(&url);
                    }
                    update::UpdateStatus::UpToDate(tag) => {
                        if let Some(t) = &mut tray {
                            t.notify(
                                "FastestMon",
                                &crate::local_format!(
                                    "You are on the latest version ({tag}).",
                                    "Установлена актуальная версия ({tag})."
                                ),
                            );
                        }
                    }
                    update::UpdateStatus::Error(err) => {
                        if let Some(t) = &mut tray {
                            t.notify(
                                "FastestMon",
                                &crate::local_format!(
                                    "Update check failed — {err}",
                                    "Не удалось проверить обновления — {err}"
                                ),
                            );
                        }
                    }
                }
            }
            if tray.as_ref().is_some_and(tray::Tray::completed) {
                PostMessageW(window, tray::COMMAND, tray::DONE, 0);
            }
            if !was_editing
                && !foreground.is_null()
                && foreground != window
                && !tray.as_ref().is_some_and(tray::Tray::menu_active)
            {
                anchor = foreground;
            }
            if owner.as_ref().is_some_and(tray::Instance::requested) {
                if !settings {
                    draft = cfg.edit_for(&focus.recent);
                    settings = true;
                    error.clear();
                }
                SetForegroundWindow(window);
            }
            let mut action = Action::None;
            let mut interaction = false;
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if settings
                    && matches!(
                        msg.message,
                        WM_MOUSEMOVE
                            | WM_LBUTTONUP
                            | WM_LBUTTONDOWN
                            | WM_HOTKEY
                            | WM_KEYDOWN
                            | tray::COMMAND
                    )
                {
                    interaction = true;
                }
                if matches!(msg.message, WM_LBUTTONDOWN | WM_HOTKEY | WM_KEYDOWN) {
                    applied_at = None;
                }
                if (resize.is_some() || draft.dragging.is_some())
                    && (matches!(
                        msg.message,
                        WM_LBUTTONUP
                            | WM_LBUTTONDOWN
                            | WM_HOTKEY
                            | WM_KEYDOWN
                            | WM_CANCELMODE
                            | tray::COMMAND
                    ) || GetCapture() != window)
                {
                    resize = None;
                    draft.dragging = None;
                    if GetCapture() == window {
                        ReleaseCapture();
                    }
                }
                if settings
                    && draft.dragging.is_none()
                    && matches!(msg.message, WM_MOUSEMOVE | WM_LBUTTONDOWN)
                {
                    let point = (msg.lParam as i16 as i32, (msg.lParam >> 16) as i16 as i32);
                    if let Some((drag, view)) = resize {
                        if msg.wParam & 1 == 0 {
                            resize = None;
                            ReleaseCapture();
                        } else if let Some((sx, sy)) = settings_pos {
                            let mut rect = RECT::default();
                            if GetWindowRect(window, &mut rect) != 0 {
                                let relative = (point.0 + rect.left - sx, point.1 + rect.top - sy);
                                draft.panel_width = drag.width(relative, view);
                            }
                            SetCursor(LoadCursorW(null_mut(), drag.cursor()));
                        }
                        continue;
                    }
                    if let Some(grip) = viewport::Resize::hit(point, size) {
                        SetCursor(LoadCursorW(null_mut(), grip.cursor()));
                        if msg.message == WM_LBUTTONDOWN {
                            let mut rect = RECT::default();
                            if GetWindowRect(window, &mut rect) != 0 {
                                settings_pos = Some((rect.left, rect.top));
                                resize = Some((grip, viewport::Viewport::for_window(window)));
                                SetCapture(window);
                            }
                        }
                        continue;
                    }
                }
                match msg.message {
                    WM_CLOSE if settings => action = Action::Cancel,
                    WM_QUIT | WM_CLOSE => break 'main,
                    tray::COMMAND => {
                        if msg.wParam == 0 {
                            if let Some(t) = tray.as_mut()
                                && let Err(e) = t.open(tray::Menu {
                                    visible,
                                    editing: settings,
                                    recording: recording.is_some(),
                                    admin,
                                    focus: &focus,
                                    cfg: &cfg,
                                    shortcuts: keys.labels(&cfg, &cfg),
                                })
                            {
                                if !settings {
                                    draft = cfg.edit_for(&focus.recent);
                                }
                                settings = true;
                                error = e.to_string();
                            }
                            continue;
                        }
                        let choice = if msg.wParam == tray::DONE {
                            tray.as_mut().map_or(0, tray::Tray::finish)
                        } else {
                            msg.wParam
                        };
                        let (choice, app) = if let Some(i) = choice.checked_sub(tray::RECENT)
                            && let Some(path) = focus.history.get(i / 3)
                        {
                            ([tray::AUTO, tray::ALLOW, tray::DENY][i % 3], path)
                        } else {
                            (choice, &focus.recent)
                        };
                        match choice {
                            tray::SETTINGS => {
                                if !settings {
                                    draft = cfg.edit_for(&focus.recent);
                                    settings = true;
                                    error.clear();
                                }
                                SetForegroundWindow(window);
                            }
                            tray::AUTO | tray::ALLOW | tray::DENY if !app.is_empty() => {
                                let mut next = cfg.clone();
                                if choice == tray::AUTO {
                                    next.rules.remove(app);
                                } else {
                                    next.rules.insert(app.clone(), choice == tray::ALLOW);
                                }
                                match next.save(&path) {
                                    Ok(()) => {
                                        // Keep unsaved changes for unrelated games.
                                        if let Some(&v) = next.rules.get(app) {
                                            draft.rules.insert(app.clone(), v);
                                        } else {
                                            draft.rules.remove(app);
                                        }
                                        cfg = next;
                                    }
                                    Err(e) => {
                                        error = e.to_string();
                                        settings = true;
                                    }
                                }
                            }
                            tray::APP_PROFILE_AUTO | 112..=114 if !settings && !app.is_empty() => {
                                let mut next = cfg.clone();
                                if choice == tray::APP_PROFILE_AUTO {
                                    next.app_profiles.remove(app);
                                } else {
                                    next.app_profiles
                                        .insert(app.clone(), choice - tray::APP_PROFILE_BASE);
                                }
                                match next.save(&path) {
                                    Ok(()) => {
                                        cfg = next;
                                    }
                                    Err(e) => {
                                        error = e.to_string();
                                        settings = true;
                                    }
                                }
                            }
                            tray::ADMIN if !admin && !settings && recording.is_none() => {
                                match startup::request_admin(startup::Launch::Interactive) {
                                    Ok(true) => break 'main,
                                    result => {
                                        draft = cfg.edit_for(&focus.recent);
                                        draft.general = true;
                                        settings = true;
                                        error = startup::consent_message(result);
                                    }
                                }
                            }
                            tray::RECORD if !settings || recording.is_some() => {
                                toggle_record = true
                            }
                            tray::DIAGNOSE => {
                                if !settings {
                                    draft = cfg.edit_for(&focus.recent);
                                }
                                action = Action::Diagnostic;
                            }
                            tray::TOGGLE => visible = !visible,
                            tray::PROFILE if !settings => {
                                draft = cfg.clone();
                                draft.cycle_for(&focus.recent);
                                action = Action::Apply;
                            }
                            tray::RESET => stats.update(&[], true),
                            tray::RESTORE => {
                                if let Some(t) = &tray {
                                    t.restore()
                                }
                            }
                            tray::REPORTS => {
                                if let Err(e) =
                                    open_benchmarks_folder(window, path.parent().unwrap())
                                {
                                    settings = true;
                                    error = e.to_string();
                                }
                            }
                            tray::UPDATE if update_rx.is_none() => {
                                let (tx, rx) = std::sync::mpsc::channel();
                                if std::thread::Builder::new()
                                    .name("FastestMon update".into())
                                    .spawn(move || {
                                        let _ = tx.send(update::check(env!("CARGO_PKG_VERSION")));
                                    })
                                    .is_ok()
                                {
                                    update_rx = Some(rx);
                                }
                            }
                            tray::CLOSE_WINDOW if settings => action = Action::Cancel,
                            tray::EXIT | tray::CLOSE_WINDOW => break 'main,
                            _ => {}
                        }
                    }
                    WM_KEYDOWN | WM_SYSKEYDOWN | WM_HOTKEY
                        if settings && draft.listening.is_some() =>
                    {
                        if let Some(i) = draft.listening {
                            let result = if msg.message == WM_HOTKEY {
                                keys.capture_registered(&mut draft, i, msg.wParam)
                            } else {
                                hotkeys::key_down(&mut draft, i, msg.wParam as u16)
                            };
                            error = result.err().unwrap_or_default();
                        }
                    }
                    WM_HOTKEY => match keys.slot(msg.wParam).map(|slot| slot + 1).unwrap_or(0) {
                        1 => {
                            if !settings {
                                draft = cfg.clone();
                                draft.cycle_for(&focus.recent);
                            }
                            action = Action::Apply;
                        }
                        2 => visible = !visible,
                        3 => {
                            draft = cfg.edit_for(&focus.recent);
                            settings = !settings;
                            error.clear();
                        }
                        4 => break 'main,
                        5 if !settings || recording.is_some() => toggle_record = true,
                        6 => stats.update(&[], true),
                        _ => {}
                    },
                    WM_KEYDOWN
                        if settings && !analyzer.active && msg.wParam == VK_RETURN as usize =>
                    {
                        action = Action::Apply
                    }
                    WM_KEYDOWN if settings && msg.wParam == VK_ESCAPE as usize => {
                        if analyzer.active {
                            analyzer.active = false;
                        } else if !editor.leave_preview() {
                            action = Action::Cancel;
                        }
                    }
                    WM_KEYDOWN
                        if settings
                            && analyzer.active
                            && matches!(
                                msg.wParam as u16,
                                VK_LEFT | VK_RIGHT | VK_HOME | VK_END | VK_SPACE
                            ) =>
                    {
                        match msg.wParam as u16 {
                            VK_HOME => analyzer.set_cursor(0),
                            VK_END => analyzer.set_cursor(usize::MAX),
                            VK_LEFT => analyzer.set_cursor(analyzer.cursor.saturating_sub(1)),
                            VK_RIGHT => analyzer.set_cursor(analyzer.cursor.saturating_add(1)),
                            VK_SPACE if msg.lParam & (1 << 30) == 0 => analyzer.toggle_pin(),
                            _ => {}
                        }
                    }
                    WM_MOUSEMOVE if settings && draft.dragging.is_some() => {
                        if msg.wParam & 1 != 0 {
                            ui::drag_block(
                                &mut draft,
                                (msg.lParam >> 16) as i16 as i32 * ui::MENU.1 / size.1,
                            );
                        } else {
                            draft.dragging = None;
                            ReleaseCapture();
                        }
                    }
                    WM_MOUSEMOVE if settings && analyzer.active => {
                        let x = msg.lParam as i16 as i32 * ui::MENU.0 / size.0;
                        let y = (msg.lParam >> 16) as i16 as i32 * ui::MENU.1 / size.1;
                        ui::benchmarks_hover(&mut analyzer, x, y);
                    }
                    windows_sys::Win32::UI::Controls::WM_MOUSELEAVE => {
                        tracking_leave = false;
                        editor.hover(shell, -1, -1);
                    }
                    WM_MOUSEMOVE if settings => {
                        if !tracking_leave {
                            tracking_leave = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: window,
                                dwHoverTime: 0,
                            }) != 0;
                        }
                        editor.hover(
                            shell,
                            msg.lParam as i16 as i32 * shell.width / size.0,
                            (msg.lParam >> 16) as i16 as i32 * ui::MENU.1 / size.1,
                        );
                    }
                    WM_LBUTTONDOWN if settings => {
                        let width = if analyzer.active {
                            ui::MENU.0
                        } else {
                            shell.width
                        };
                        let x = msg.lParam as i16 as i32 * width / size.0;
                        let y = (msg.lParam >> 16) as i16 as i32 * ui::MENU.1 / size.1;
                        let drag = if analyzer.active {
                            ui::benchmark_drag(x, y)
                        } else {
                            shell.draggable(x, y)
                        };
                        if drag
                            && !(shell.preview == 0 && editor.full_preview() && !analyzer.active)
                            && GetKeyState(VK_LBUTTON as i32) < 0
                        {
                            ReleaseCapture();
                            SendMessageW(window, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
                            let mut r = RECT::default();
                            if GetWindowRect(window, &mut r) != 0 {
                                settings_pos = Some((r.left, r.top));
                            }
                            continue;
                        }
                        if analyzer.active {
                            action = ui::benchmarks_click(&mut analyzer, x, y);
                        } else {
                            let editing_key = draft.listening.is_some();
                            action = editor.click(shell, &mut draft, &focus.history, x, y);
                            if draft.dragging.is_some() {
                                SetCapture(window);
                            }
                            if editing_key || draft.listening.is_some() {
                                error.clear();
                            }
                        }
                    }
                    _ => {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                if !matches!(action, Action::None) {
                    break;
                }
            }
            match action {
                Action::Update => {
                    PostMessageW(window, tray::COMMAND, tray::UPDATE, 0);
                }
                Action::SensorPage => editor.advanced = false,
                Action::Benchmarks => {
                    analyzer.active = true;
                    analyzer.refresh(path.parent().unwrap());
                    error.clear();
                }
                Action::OpenBenchmarks => {
                    if let Err(e) = open_benchmarks_folder(window, path.parent().unwrap()) {
                        error = e.to_string();
                    }
                }
                Action::Diagnostic => {
                    if !diagnostic
                        .as_mut()
                        .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
                    {
                        match std::env::current_exe().and_then(|exe| {
                            std::process::Command::new(exe)
                                .arg("--diagnostics")
                                .args([
                                    "--lang",
                                    locale::tr("en", "ru"),
                                    "--theme",
                                    draft.theme.code(),
                                    "--accent",
                                    &draft.accent.to_string(),
                                ])
                                .args(draft.system_font.then_some("--system-font"))
                                .spawn()
                        }) {
                            Ok(child) => {
                                diagnostic = Some(child);
                                error.clear();
                            }
                            Err(e) => {
                                error = crate::local_format!(
                                    "Diagnostics failed • {e}",
                                    "Ошибка диагностики • {e}"
                                )
                            }
                        }
                    } else {
                        error = crate::locale::tr(
                            "Diagnostics are already open",
                            "Окно диагностики уже открыто",
                        )
                        .into();
                    }
                }
                Action::SaveAndClose if draft.applied(&cfg) == cfg => settings = false,
                Action::Apply | Action::SaveAndClose => {
                    let close = matches!(action, Action::SaveAndClose);
                    let candidate = draft.applied(&cfg);
                    let staged = if smoke {
                        keys.clone()
                    } else {
                        match keys.stage(window, &cfg, &candidate) {
                            Ok(next) => next,
                            Err(message) => {
                                settings = true;
                                error = message;
                                continue;
                            }
                        }
                    };
                    let limit_changed = !smoke && cfg.fps_limit != candidate.fps_limit;
                    if limit_changed && let Err(msg) = limiter.apply(candidate.fps_limit) {
                        error = msg;
                        if cfg.fps_limit != 0
                            && let Err(e) = limiter.apply(cfg.fps_limit)
                        {
                            error.push_str(&format!(" • {e}"));
                        }
                        settings = true;
                        continue;
                    }
                    let startup_changed = cfg.startup != draft.startup
                        || (draft.startup && cfg.elevate != draft.elevate);
                    let result = if startup_changed {
                        startup::set(draft.startup, draft.elevate).map(|_| ())
                    } else {
                        Ok(())
                    };
                    match result.and_then(|()| {
                        candidate.save(&path).inspect_err(|_| {
                            if startup_changed {
                                let _ = startup::set(cfg.startup, cfg.elevate);
                            }
                        })
                    }) {
                        Ok(()) => {
                            keys = staged;

                            let prompt = !smoke
                                && !admin
                                && !cfg.elevate
                                && candidate.elevate
                                && recording.is_none();
                            if cfg.alerts != candidate.alerts {
                                alert_monitor.reset();
                            }
                            cfg = candidate;
                            if draft
                                .editing_app
                                .as_ref()
                                .is_some_and(|app| !cfg.app_profiles.contains_key(app))
                            {
                                draft.editing_app = None;
                                draft.current = cfg.current;
                            }
                            // Keep the draft's open page and per-game context. Esc now
                            // discards only changes since the last successful commit.
                            if close {
                                settings = false;
                            }
                            applied_at = settings.then(Instant::now);
                            error.clear();
                            if prompt {
                                let launch = if close {
                                    startup::Launch::Background
                                } else {
                                    startup::Launch::Settings
                                };
                                match startup::request_admin(launch) {
                                    Ok(true) => break 'main,
                                    result => {
                                        draft = cfg.edit_for(&focus.recent);
                                        draft.general = true;
                                        settings = true;
                                        error = startup::consent_message(result);
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            settings = true;
                            error = e.to_string();
                            if limit_changed && let Err(msg) = limiter.apply(cfg.fps_limit) {
                                error.push_str(&format!(" • {msg}"));
                            }
                        }
                    }
                }
                Action::Cancel => settings = false,
                _ => {}
            }
            let language = if settings {
                draft.language
            } else {
                cfg.language
            };
            if language != active_language {
                active_language = language;
                language.activate();
                if let Some(t) = tray.as_mut() {
                    t.refresh();
                }
            }
            if !smoke && let Some(elapsed) = service::take_slow_close() {
                // Bound disk use to the most recent stall. No process names,
                // command lines or profile contents belong in this report.
                let file = path.with_file_name("last-sdk-stall.json");
                let _ = thread::Builder::new().spawn(move || {
                    let _ = config::write_atomic_json(
                        &file,
                        &serde_json::json!({
                            "version": env!("CARGO_PKG_VERSION"),
                            "operation": "pmCloseSession",
                            "observed_ms": elapsed.as_millis(),
                            "unix_seconds": std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()
                        }),
                    );
                });
            }
            if let Ok((origin, result)) = rx.try_recv()
                && last_request.as_ref() == Some(&origin)
            {
                match result {
                    Ok(s) => {
                        if !s.package.status.is_empty() {
                            package_status = s.package.status;
                        }
                        data = s;
                        samples += 1;
                        if !smoke {
                            for alert in alert_monitor.observe(&cfg.alerts, &data, Instant::now()) {
                                if let Some(t) = tray.as_mut() {
                                    t.notify_alert(&alert.title, &alert.body, alert.critical);
                                }
                            }
                        }
                        if smoke {
                            use std::fmt::Write;
                            let _ = writeln!(
                                log,
                                "cpu_sample_ms={} pawnio={} cpu_c={:?} cpu_w={:?} load={:?} code={:?}",
                                start.elapsed().as_millis(),
                                data.package.status,
                                data.package.celsius,
                                data.package.watts,
                                data.cpu,
                                data.package.error
                            );
                        }
                    }
                    Err(e) => {
                        data = Snapshot::default();
                        error = e;
                    }
                }
            }
            if !settings && !tray.as_ref().is_some_and(tray::Tray::menu_active) {
                if was_editing && GetForegroundWindow() == window && IsWindow(anchor) != 0 && !smoke
                {
                    SetForegroundWindow(anchor);
                }
                target = 0;
                let active_window = GetForegroundWindow();
                GetWindowThreadProcessId(
                    if active_window == window {
                        anchor
                    } else {
                        active_window
                    },
                    &mut target,
                );
                eligible = smoke
                    || fixed.is_some()
                    || focus.allowed(
                        &cfg,
                        if active_window == window {
                            anchor
                        } else {
                            active_window
                        },
                        target,
                    );
                target = fixed.unwrap_or(target);
                if target == std::process::id() {
                    target = 0;
                }
            }
            if toggle_record && recording.is_none() && !eligible {
                toggle_record = false;
                draft = cfg.clone();
                settings = true;
                error = crate::locale::tr(
                    "Select a game or allow the app in the tray menu to start recording.",
                    "Для записи выберите игру или разрешите приложение в трее.",
                )
                .into();
            }
            if toggle_record || recording.as_ref().is_some_and(benchmark::Recording::ended) {
                toggle_record = false;
                let result = if let Some(r) = recording.take() {
                    r.finish()
                } else {
                    benchmark::Recording::start_named(
                        path.parent().unwrap(),
                        target,
                        &visibility::game_name(target),
                    )
                    .map(|r| {
                        stats.update(&[], true);
                        visible = true;
                        recording = Some(r)
                    })
                };
                if let Err(e) = result {
                    settings = true;
                    error = e.to_string();
                }
            }
            let visible = visible && eligible && recording.as_ref().is_none_or(|r| r.pid == target);
            if let Some(r) = &recording {
                target = r.pid;
            }
            let display_off = display.off();
            if smoke && last_display != display.status() {
                last_display = display.status();
                display_off_seen |= display_off;
                log.push_str(&format!(
                    "display={last_display} elapsed_ms={}\n",
                    start.elapsed().as_millis()
                ));
            }
            let mode = if smoke {
                cfg.current
            } else {
                cfg.profile_for(&focus.recent)
            };
            // The preview borrows the ordinary sampler. A recording always owns
            // the capture profile, even while the user edits another layout.
            let sampling =
                settings && !analyzer.active && editor.sampling(shell) && !display_off && !smoke;
            let preview = sampling && recording.is_none();
            let profile = if preview {
                &draft.layouts[draft.current]
            } else {
                &cfg.layouts[mode]
            };
            let sensor_mode = if preview { draft.current } else { mode };
            let request =
                (smoke || recording.is_some() || sampling || visible && !settings && !display_off)
                    .then(|| {
                        (
                            allowed
                                && (smoke
                                    || recording.is_some()
                                    || (profile.sensors
                                        && profile.extra.sensor_fields.gpu_requested())),
                            profile.extra.gpu.clone(),
                            (
                                profile.extra.driver,
                                profile.sensors
                                    && profile.extra.driver != 1
                                    && profile.extra.sensor_fields.needs_wddm(),
                            ),
                            allowed
                                && (smoke
                                    || recording.is_some()
                                    || (profile.enabled[6]
                                        && profile.extra.cpu_sensors.unwrap_or(sensor_mode != 1)
                                        && profile.extra.sensor_fields.cpu_requested())),
                            smoke || profile.enabled[5],
                            smoke || profile.enabled[13],
                            if smoke
                                || (cfg.alerts.enabled && cfg.alerts.memory)
                                || recording.is_some()
                                || (profile.enabled[4]
                                    && profile
                                        .extra
                                        .gpu_memory_breakdown
                                        .unwrap_or(sensor_mode != 1))
                            {
                                target
                            } else {
                                0
                            },
                        )
                    });
            if last_request != request {
                let _ = control.send(request.clone());
                // A previous game's readings must never appear in the new game's CSV.
                if request.is_none()
                    || last_request
                        .as_ref()
                        .zip(request.as_ref())
                        .is_some_and(|(a, b)| a.6 != b.6 || a.1 != b.1 || a.2 != b.2)
                {
                    data = Snapshot::default();
                }
                last_request = request.clone();
            }
            let active = smoke
                || recording.is_some()
                || ((visible && !settings && !display_off)
                    || (sampling && editor.showing_live(shell) && eligible && target != 0))
                    && (profile.lows
                        || profile.extra.stutter_ms > 0
                        || profile.extra.display_latency
                        || profile.extra.input_latency
                        || profile.enabled[..3].iter().any(|v| *v));
            let second = start
                .elapsed()
                .as_secs()
                .min(test_seconds.saturating_sub(1));
            let phase = if verify_switch {
                3 * (second / 15) as usize
                    + match second % 15 {
                        0..=2 => 0,
                        3..=9 => 1,
                        _ => 2,
                    }
            } else {
                0
            };
            let empty_before = empty_graph;
            let target_foreground = if verify_switch || recording.is_some() {
                // Sample independently of packet delivery. Do not record other app names or PIDs.
                let mut owner = 0;
                GetWindowThreadProcessId(GetForegroundWindow(), &mut owner);
                (owner != 0).then_some(owner == target)
            } else {
                None
            };
            if verify_switch {
                let state = target_foreground.map_or(2, |active| usize::from(!active));
                focus_samples[phase][state] += 1;
            }
            capture.pause_primary = verify_switch && phase % 3 == 1;
            capture.test_sdk = verify_switch && phase / 3 + 1 >= sdk_from_cycle;
            let fg_mode = profile.extra.frame_generation;
            let wants_latency = profile.extra.display_latency || profile.extra.input_latency;
            let collect_display = active
                && (!verify_switch || verify_display)
                && crate::console::development_override().is_none()
                && (fg_mode == 0 || wants_latency);
            let (source, frames) = if verify_switch && !verify_display {
                capture.poll(if active { target } else { 0 })
            } else {
                capture.poll_with_tracker(if active { target } else { 0 }, &mut generation)
            };
            if let Some(events) = &capture.reference {
                comparisons[phase / 3].observe(events);
            }
            let shared = capture.sdk_display_events();
            let shared_display = shared.is_some();
            let observed_rates = if collect_display {
                if let Some(events) = shared {
                    generation.poll_shared(target, wants_latency, events)
                } else {
                    generation.poll(target, wants_latency, &capture.sdk_stats)
                }
            } else {
                generation.poll(0, false, &capture.sdk_stats)
            };
            if verify_display
                && collect_display
                && !generation.fresh.is_empty()
                && if phase % 3 == 1 {
                    shared_display && source == "PresentMon SDK"
                } else {
                    !shared_display && source.ends_with(" ETW")
                }
            {
                display_batches[phase] += 1;
            }
            let rates = if fg_mode == 0 { observed_rates } else { None };
            let mut latency = generation.latency();
            if !profile.extra.display_latency {
                latency.display_ms = None;
            }
            if !profile.extra.input_latency {
                latency.input_ms = None;
            }
            let switched = view.tagged != rates.is_some();
            if switched {
                view = ui::FrameView::new();
                stats.update(&[], true);
            }
            view.configure(profile);
            let now = start.elapsed().as_millis();
            let fresh = if let Some((display, app)) = rates {
                // Display durations and submission intervals are separate timelines.
                view.update(target, now, &[1000. / display], &generation.fresh, false);
                if view.refreshed_at(now) || view.app_fps.is_none() {
                    view.mean = Some(1000. / display);
                    view.app_fps = Some(app);
                }
                view.tagged = true;
                view.fg_label = generation.label();
                &generation.fresh
            } else {
                view.update_timed(
                    target,
                    now,
                    &frames,
                    &capture.fresh,
                    capture.discontinuity,
                    capture.latest_age_ms(),
                );
                view.app_fps = None;
                view.fg_label = "";
                &capture.fresh
            };
            let estimate = if rates.is_none() && !verify_switch && view.waiting_ms == 0 {
                view.mean.and_then(|ms| {
                    if fg_mode == 0
                        && let Some(base) = capture.simulation_fps()
                    {
                        return generation.corroborate(base, ms, &frames);
                    }
                    service::generation::estimate(fg_mode, &frames, ms)
                })
            } else {
                None
            };
            let rounded = |value: Option<f64>| value.map(|v| (v * 10.).round() / 10.);
            view.latency = service::generation::Latency {
                display_ms: rounded(latency.display_ms),
                input_ms: rounded(latency.input_ms),
            };
            view.estimated_display = estimate.map(|pair| pair.0);
            if let Some((total, base)) = estimate {
                view.app_fps = Some(base);
                view.fg_label = frame_view::rate_label(fg_mode, total, base);
            }

            stats.configure(profile.extra.stutter_ms);
            if profile.lows || profile.extra.stutter_ms > 0 {
                stats.observe(target, rates.is_some() || !frames.is_empty(), fresh);
            } else if !stats.label.is_empty() {
                stats.update(&[], true);
            }
            if let Some(r) = &mut recording {
                let telemetry = benchmark::TelemetryRow {
                    target_foreground,
                    rates: rates.or(estimate),
                    fg_label: view.fg_label,
                    latency,
                    cpu_load: data.cpu,
                    gpu_load: data.gpu_busy,
                    cpu_c: data.package.celsius,
                    gpu_c: data.sensors.core_c,
                    cpu_mhz: data.clocks.first().map(|&(_, m)| m),
                    gpu_mhz: data.sensors.core_mhz,
                    ram_mb: (data.used > 0).then_some(data.used >> 20),
                    vram_mb: data.video.map(|b| b >> 20),
                    gpu_shared_mib: data.gpu_shared.map(|b| b >> 20),
                    gpu_total_mib: data.gpu_memory_total().map(|b| b >> 20),
                    game_memory: data.game_memory,
                    throttling: data.package.throttling,
                    cpu_w: data.package.watts,
                    gpu_w: data.sensors.gpu_watts,
                    bat_pct: data.battery_state.and_then(|b| b.pct),
                    bat_w: data.battery_state.and_then(|b| b.discharge_w),
                    bat_wh: data.battery_state.and_then(|b| b.remaining_wh),
                    bat_rem_s: data.battery_state.and_then(|b| b.remaining_s),
                };
                if let Err(e) = r.append(&source, &capture.fresh, telemetry) {
                    recording = None;
                    error = e.to_string();
                    settings = true;
                }
            }
            let mut summary = if profile.lows {
                stats.selected(&profile.extra)
            } else {
                String::new()
            };
            if let Some(r) = &recording {
                summary = if summary.is_empty() {
                    crate::local_format!(
                        "REC    PID {}    {} frames",
                        "REC    PID {}    {} кадров",
                        r.pid,
                        r.count
                    )
                } else {
                    format!("REC   {summary}")
                };
            }
            if profile.extra.stutter_ms > 0 {
                if !summary.is_empty() {
                    summary.push('\n');
                }
                summary.push_str(&stats.slow_label());
            }
            if smoke {
                if wants_latency && (latency.display_ms.is_some() || latency.input_ms.is_some()) {
                    use std::fmt::Write;
                    let _ = writeln!(
                        log,
                        "latency display={:?} input={:?}",
                        latency.display_ms, latency.input_ms
                    );
                }
                if let Some((display, app)) = rates
                    && !generation.fresh.is_empty()
                {
                    use std::fmt::Write;
                    let _ = writeln!(
                        log,
                        "{} displayed={display:.2} application={app:.2} samples={}",
                        view.fg_label,
                        generation.fresh.len()
                    );
                }
                if capture.console_start != previous_console {
                    previous_console = capture.console_start;
                    if let Some(t) = previous_console {
                        let launch = t.saturating_duration_since(start).as_millis();
                        log.push_str(&format!("console_start_ms={launch} phase={phase}\n"));
                    }
                }
                if !capture.fresh.is_empty() {
                    if verify_switch
                        && !frames.is_empty()
                        && (if phase % 3 == 1 {
                            source.starts_with("PresentMon")
                        } else {
                            source.ends_with(" ETW")
                        })
                    {
                        phases[phase] += capture.fresh.len();
                    }
                    intervals += capture.fresh.len();
                    duration_ms += capture.fresh.iter().sum::<f64>();
                    let at = start.elapsed().as_millis();
                    use std::fmt::Write;
                    let _ = writeln!(
                        log,
                        "at_ms={at} source={source} new_intervals={} avg_ms={:.3} history={} phase={phase}",
                        capture.fresh.len(),
                        capture.fresh.iter().sum::<f64>() / capture.fresh.len() as f64,
                        frames.len()
                    );
                    if verify_switch && let Some(last) = last_frame {
                        // Assign a gap crossing a cycle boundary to the receiving cycle.
                        comparisons[phase / 3].record_gap(at.saturating_sub(last));
                    }
                    if let Some(last) = last_frame
                        && at.saturating_sub(last) >= frame_view::WAIT_WARN_MS
                    {
                        let gap = at - last;
                        let longest = capture.fresh.iter().copied().fold(0., f64::max);
                        let batch = capture.fresh.iter().sum::<f64>();
                        let changed = previous_source != source;
                        let _ = writeln!(
                            log,
                            "delivery_gap_ms={gap} source={source} changed={changed} batch_frames={} batch_span_ms={batch:.2} longest_frame_ms={longest:.2} phase={phase}",
                            capture.fresh.len()
                        );
                    }
                    previous_source.clone_from(&source);
                    first_frame.get_or_insert(at);
                    delivery.receive(at);
                    last_frame = Some(at);
                }
                if !live {
                    cfg.current = renders % 3;
                    settings = renders % 4 == 3;
                }
                if renders.is_multiple_of(10) {
                    use std::fmt::Write;
                    let _ = writeln!(
                        log,
                        "{:?} pid={target} source={source} frames={} cpu={:?} clocks={:?} gpu={} gpu_busy={:?} video={:?}/{:?} gpu_shared={:?} game_memory={:?} RAM={}/{} processes={}/{} sensors={:?} error={error}",
                        start.elapsed(),
                        frames.len(),
                        data.cpu,
                        data.clocks,
                        data.gpu,
                        data.gpu_busy,
                        data.video,
                        data.capacity,
                        data.gpu_shared,
                        data.game_memory,
                        data.used,
                        data.total,
                        data.gpu_rows.len(),
                        data.ram_rows.len(),
                        data.sensors
                    );
                }
            }
            let alpha = if settings {
                255
            } else {
                ((profile.opacity as u16 * 255 + 50) / 100) as u8
            };
            if last_mode != Some((settings, visible, alpha)) {
                SetWindowLongPtrW(
                    window,
                    GWL_EXSTYLE,
                    if settings { base } else { overlay } as isize,
                );
                SetLayeredWindowAttributes(window, 0, alpha, LWA_ALPHA);
                if !visible && !settings {
                    ShowWindow(window, SW_HIDE);
                    previous = None;
                }
                last_mode = Some((settings, visible, alpha));
            }
            if !settings {
                if was_editing {
                    editor = ui::editor::Editor::default();
                }
                analyzer.active = false;
            }
            let viewport = if settings && let Some((x, y)) = settings_pos {
                viewport::Viewport::at((x + 24, y + 24)).unwrap_or_else(|| {
                    settings_pos = None;
                    viewport::Viewport::for_preference(anchor, profile.extra.monitor)
                })
            } else {
                viewport::Viewport::for_preference(anchor, profile.extra.monitor)
            };
            if diagnostic
                .as_mut()
                .is_some_and(|child| !matches!(child.try_wait(), Ok(None)))
            {
                diagnostic = None;
            }
            let applied = settings
                && error.is_empty()
                && applied_at.is_some_and(|at| at.elapsed() < Duration::from_millis(1400));
            let state = (
                (settings, applied, settings_pos),
                visible,
                mode,
                target,
                samples,
                (source.clone(), focus.api, summary.clone()),
                (
                    view.mean,
                    view.app_fps,
                    view.estimated_display,
                    view.fg_label,
                    view.bars,
                    view.waiting_ms,
                    view.latency,
                ),
                (
                    settings.then(|| draft.clone()),
                    settings.then(|| editor.clone()),
                    update_rx.is_some(),
                    analyzer.active,
                    analyzer.revision,
                    diagnostic.is_some(),
                    package_status,
                ),
                error.clone(),
                viewport,
            );
            if display_off && !smoke {
                previous = None;
            }
            // Sample and record every packet. Limit only the heavy settings
            // redraw, and never postpone clicks, navigation or resizing.
            let throttle = sampling
                && was_editing
                && !interaction
                && previous.is_some()
                && last_panel_frame.is_some_and(|at| at.elapsed() < Duration::from_millis(100));
            if (settings || visible)
                && (smoke || !display_off && !throttle && previous.as_ref() != Some(&state))
            {
                last_panel_frame = settings.then(Instant::now);
                previous = Some(state);
                let effective = if mode == cfg.current {
                    std::borrow::Cow::Borrowed(&cfg)
                } else {
                    let mut c = cfg.clone();
                    c.current = mode;
                    std::borrow::Cow::Owned(c)
                };
                if settings && !analyzer.active {
                    shell = ui::editor::Shell::new(viewport.editor_width(draft.panel_width));
                    if shell.preview > 0 {
                        editor.leave_preview();
                    }
                }
                let draw = |canvas: &Canvas| {
                    if settings {
                        if analyzer.active {
                            canvas.benchmarks(&draft, &analyzer)
                        } else {
                            canvas.panel(
                                &draft,
                                &ui::editor::Panel {
                                    shell,
                                    editor: &editor,
                                    package: package_status,
                                    keys: &keys.labels(&cfg, &draft),
                                    applied,
                                    dirty: draft.applied(&cfg) != cfg,
                                    updating: update_rx.is_some(),
                                    error: if error.is_empty() && recording.is_some() {
                                        &summary
                                    } else {
                                        &error
                                    },
                                    feed: sampling.then_some(ui::editor::Feed {
                                        data: &data,
                                        target,
                                        source: &source,
                                        view: &view,
                                        summary: &summary,
                                    }),
                                },
                            )
                        }
                    } else {
                        canvas.overlay_with_api(
                            &effective,
                            &data,
                            target,
                            (focus.api, &source),
                            &view,
                            &summary,
                        )
                    }
                };
                let dims = if settings {
                    if analyzer.active {
                        ui::MENU
                    } else {
                        (shell.width, ui::MENU.1)
                    }
                } else {
                    draw(&canvas)
                };
                let (x, y, fit) = if settings {
                    viewport.panel(settings_pos, draft.panel_width, dims)
                } else {
                    viewport.overlay(&effective.layouts[effective.current], dims)
                };
                size = fit;
                if canvas.prepare(dims, fit)? || settings {
                    draw(&canvas);
                }
                SetWindowPos(
                    window,
                    if settings {
                        HWND_NOTOPMOST
                    } else {
                        HWND_TOPMOST
                    },
                    x,
                    y,
                    size.0,
                    size.1,
                    SWP_NOACTIVATE | if smoke && !live { 0 } else { SWP_SHOWWINDOW },
                );
                if settings && !was_editing && !smoke {
                    SetForegroundWindow(window);
                }
                if smoke && let Some(age) = capture.latest_age_ms() {
                    ages.entry(source.clone()).or_default().push(age);
                }
                if !canvas.blit(window, size) && live {
                    empty_graph += 1;
                }
                if live {
                    if first_frame.is_some()
                        && (frames.is_empty()
                            || view.mean.is_none()
                            || !view.bars.iter().any(|v| *v > 0.)
                            || settings
                            || IsWindowVisible(window) == 0)
                    {
                        empty_graph += 1;
                    }
                    if verify_switch
                        && !capture.fresh.is_empty()
                        && (if phase % 3 == 1 {
                            source.starts_with("PresentMon")
                        } else {
                            source.ends_with(" ETW")
                        })
                    {
                        phase_batches[phase] += 1;
                    }
                }
                renders += 1;
            }
            was_editing = settings;
            if verify_switch {
                comparisons[phase / 3].empty_graph += empty_graph - empty_before;
            }
            if let Some(out) = report
                && start.elapsed().as_secs() >= test_seconds
            {
                let summary = if intervals > 0 {
                    format!(
                        "avg_ms={:.3} avg_fps={:.2} first_batch_ms={} last_batch_ms={}",
                        duration_ms / intervals as f64,
                        1000. * intervals as f64 / duration_ms,
                        first_frame.unwrap_or_default(),
                        last_frame.unwrap_or_default()
                    )
                } else {
                    "avg_ms=NA avg_fps=NA".into()
                };
                if samples < 2 || data.total == 0 || data.ram_rows.is_empty() {
                    validation =
                        Err(crate::locale::tr("No memory readings", "Нет данных памяти")
                            .to_string());
                } else if args.iter().any(|a| a == "--require-frames")
                    && (intervals < 2 || first_frame == last_frame || frames.is_empty())
                {
                    validation = Err(crate::locale::tr(
                        "No stable frame stream",
                        "Нет устойчивого потока кадров",
                    )
                    .to_string());
                }
                log.push_str(&format!("{}\n", capture.diagnostics()));
                let lost = capture.etw_lost_events();
                log.push_str(&format!("etw_lost_events={lost:?}\n"));
                if verify_switch {
                    let mut raw = None;
                    for (phase, [active, background, unknown]) in focus_samples.iter().enumerate() {
                        log.push_str(&format!("focus_phase={phase} foreground={active} background={background} unknown={unknown}\n"));
                    }
                    if let Some(trace) = &capture.sdk_trace {
                        raw = trace.report(&mut log);
                        if raw.is_none() {
                            validation = Err("Missing or incomplete SDK poll trace".into());
                        }
                        for (i, comparison) in comparisons.iter().enumerate() {
                            comparison.trace(i + 1, &mut log);
                        }
                    }
                    for (i, comparison) in comparisons.iter_mut().enumerate() {
                        if !comparison.report(i + 1, &mut log, raw.as_deref()) {
                            validation = Err("PresentMon / DXGI comparison failed".into());
                        }
                    }
                    log.push_str(&format!("switch_counts={phases:?} batches={phase_batches:?} empty_graph={empty_graph}\n"));
                    if verify_display {
                        log.push_str(&format!("display_batches={display_batches:?}\n"));
                        if display_batches.iter().any(|&n| n < 3) {
                            validation = Err("Insufficient display tracker batches".into());
                        }
                    }
                    if phases.iter().any(|&n| n < 30)
                        || (live
                            && (empty_graph != 0
                                || phase_batches.iter().any(|&n| n < 3)
                                || delivery.longest >= benchmark::LATE_MS))
                    {
                        validation = Err("ETW / PresentMon / ETW verification failed".into());
                    }
                }
                if live && !verify_switch {
                    log.push_str(&format!("empty_graph={empty_graph}\n"));
                    if empty_graph > 0 || intervals == 0 {
                        validation = Err("No visible frame graph".into());
                    }
                }
                if intervals == 0
                    && let Some(n @ 1..) = lost
                    && (verify_switch || args.iter().any(|a| a == "--require-frames"))
                {
                    validation = Err(crate::local_format!(
                        "No frame intervals. ETW events lost: {}",
                        "Нет интервалов кадров. Потери событий ETW: {}",
                        n
                    ));
                }
                if display_off_seen
                    && (verify_switch || args.iter().any(|a| a == "--require-frames"))
                {
                    validation=Err(crate::locale::tr("The display turned off during measurement. Repeat with the display on.", "Во время замера дисплей был выключен. Повторите тест с включённым экраном.").into());
                }
                for (name, ages) in &mut ages {
                    ages.sort_unstable_by(f64::total_cmp);
                    log.push_str(&format!(
                        "clock_source={name} batch_count={} newest_age_p50_ms={:.2} newest_age_p95_ms={:.2}\n",
                        ages.len(),
                        ages[ages.len() / 2],
                        ages[(ages.len() * 95).div_ceil(100) - 1]
                    ));
                }
                let status = validation
                    .as_ref()
                    .err()
                    .map(String::as_str)
                    .unwrap_or("OK");
                let worst_gap = delivery.longest;
                log.push_str(&format!(
                    "packets={} gaps_500ms={}\n",
                    delivery.batches, delivery.delayed
                ));
                std::fs::write(out,format!("{log}samples={samples} renders={renders} intervals={intervals} max_gap_ms={worst_gap} {summary} result={status}")).map_err(|e|e.to_string())?;
                break;
            }
            MsgWaitForMultipleObjectsEx(
                0,
                null_mut(),
                if smoke || active {
                    capture.wait_ms()
                } else {
                    400
                },
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
        }
        drop(display);
        drop(keys);
        drop(tray);
        DestroyWindow(window);
        drop(rx);
        drop(control);
        worker.join().map_err(|_| {
            crate::locale::tr(
                "Sensor worker stopped unexpectedly",
                "Ошибка потока сбора показателей",
            )
            .to_owned()
        })?;
        if let Some(r) = recording {
            r.finish().map_err(|e| e.to_string())?;
        }
    }
    validation
}
