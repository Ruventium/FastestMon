use crate::{checks, metrics::wide, probe, report_zip};
use serde_json::{Value, json};
use std::{
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    ptr::null_mut,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

fn collect() -> Option<Value> {
    let mut worker = Command::new(std::env::current_exe().ok()?)
        .arg("--worker")
        .env_remove("FASTESTMON_PRESENTMON")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut pipe = worker.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut data = vec![];
        pipe.read_to_end(&mut data).ok()?;
        serde_json::from_slice::<Value>(&data).ok()
    });
    let start = Instant::now();
    loop {
        match worker.try_wait() {
            Ok(Some(status)) => {
                return if status.success() {
                    reader.join().ok()?
                } else {
                    Some(json!({"status":"worker_failed","exit":status.code()}))
                };
            }
            Ok(None) if start.elapsed().as_secs() < 45 => {
                std::thread::sleep(Duration::from_millis(100))
            }
            _ => {
                let _ = worker.kill();
                let _ = worker.wait();
                return Some(json!({"status":"timeout"}));
            }
        }
    }
}
struct Report {
    path: PathBuf,
    details: String,
    retry_admin: bool,
}
fn report() -> Result<Report, ()> {
    let mut data = collect().unwrap_or(json!({"status":"worker_unavailable"}));
    let admin = unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 };
    data["elevated"] = json!(admin);
    data["version"] = json!(env!("CARGO_PKG_VERSION"));
    let f = &data["frames"];
    let number = |key: &str| {
        f[key]
            .as_f64()
            .map(|n| format!("{n:.2}"))
            .unwrap_or_else(|| "—".to_string())
    };
    let switch = match f["switch_status"].as_str().unwrap_or_default() {
        "confirmed" => "подтверждено",
        "no_provider" => "пропущено, компоненты PresentMon не найдены. ETW оставлен включённым",
        "no_primary" => "пропущено, нет исходного потока ETW",
        "no_backup_frames" if f["etw_resumed"] == true => {
            "PresentMon не выдал кадры, ETW возобновился"
        }
        "no_backup_frames" => "PresentMon не выдал кадры, возврат ETW не подтверждён",
        "no_return" => "кадры PresentMon получены, ETW не вернулся",
        _ => "не проверено",
    };
    let hw = &data["hardware"];
    let display = |field: &str, unit: &str| {
        hw[field]
            .as_f64()
            .map(|v| format!("{v:.1} {unit}"))
            .unwrap_or_else(|| "—".into())
    };
    let driver = match hw["pawnio"].as_str().unwrap_or_default() {
        "ok" => "работает",
        "access_denied" => "нужны права администратора",
        "missing" => "не установлен",
        "unsupported" => "нет поддержки CPU",
        "partial" => "не все данные",
        "no_data" => "нет показаний",
        _ => "не удалось проверить",
    };
    let mut summary = format!(
        "\u{feff}FastestMon {} • DirectX 11\r\nРезультат теста кадров — {}\r\nЭкран — {}. Счётчик DXGI PresentCount — {}\r\nКонтрольный FPS — {}\r\nFPS монитора — {}\r\nСреднее время кадра — {} мс\r\nИсточники — {}\r\nМакс. интервал между пакетами — {}\r\nПри принудительном переключении — {}\r\nИнтервалы доставки данных не измеряют длительность игровых кадров.\r\nETW → PresentMon → ETW — {}\r\n\r\nPawnIO — {}\r\nCPU {} — {}\r\nМощность CPU Package — {}\r\n\r\nПропуск измерения не означает нулевое значение. Подробности в report.json.\r\n",
        env!("CARGO_PKG_VERSION"),
        match data["fps_status"]
            .as_str()
            .or_else(|| data["status"].as_str())
            .unwrap_or_default()
        {
            "ok" => "FPS совпадает с контрольным в пределах 15 %",
            "no_frames" if f["presentmon"]["sdk_connected"] == true && f["etw_error"] == 5 =>
                "SDK подключён, но кадры не поступили. Для ETW нужны права. Повторите с активным экраном от администратора.",
            "no_frames" if f["etw_error"] == 5 =>
                "ETW отказано в доступе. Запустите диагностику от администратора.",
            "no_frames" => "нет данных от источников FPS",
            "probe_failed" | "probe_start_failed" => "тест DirectX не завершён",
            "short_sample" | "partial_capture" => "кадры получены только на части теста",
            "fps_mismatch" => "расхождение FPS больше 15 %",
            "delivery_gap" => "перерыв в получении кадров от 500 мс",
            "switch_incomplete" => "не удалось подтвердить переключение источников",
            "timeout" => "истекло время проверки",
            _ => "ошибка модуля диагностики",
        },
        match f["display"]["state"].as_str() {
            Some("on") => "активен",
            Some("off") => "выключен",
            Some("dimmed") => "приглушён",
            _ => "неизвестно",
        },
        f["display"]["dxgi_present_count"]
            .as_u64()
            .map_or("нет данных".into(), |v| v.to_string()),
        number("probe_fps"),
        number("fps"),
        number("mean_frame_ms"),
        f["sources"]
            .as_array()
            .map(|s| s
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" → "))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "нет данных".into()),
        if f["normal_gap_ms"].as_u64().unwrap_or(0) == 0 {
            "нет данных".into()
        } else {
            format!("{} мс", number("normal_gap_ms"))
        },
        if f["etw_pause_test"] == true {
            format!("{} мс", number("transition_gap_ms"))
        } else {
            "проверка пропущена".into()
        },
        switch,
        driver,
        if hw["amd_tctl"] == true {
            "Tctl"
        } else {
            "Package"
        },
        display("cpu_c", "°C"),
        display("cpu_w", "Вт")
    );
    let gib = |key: &str| {
        hw[key]
            .as_u64()
            .map(|n| format!("{:.3} ГиБ", n as f64 / 1073741824.))
            .unwrap_or_else(|| "нет данных".into())
    };
    let mode = if admin {
        "администратор"
    } else {
        "обычный"
    };
    let display_list: Vec<String> = data["system"]["displays"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|d| {
                    let w = d["width"].as_i64()?;
                    let h = d["height"].as_i64()?;
                    let dpi = d["dpi"].as_u64()?;
                    Some(format!("{w}×{h} @ {}%", (dpi * 100 + 48) / 96))
                })
                .collect()
        })
        .unwrap_or_default();
    let monitors_text = if display_list.is_empty() {
        "нет данных".into()
    } else {
        display_list.join(", ")
    };
    let checks = &data["checks"];
    fn check_reason(code: &str) -> &str {
        match code {
            "needs_admin" => "нужны права администратора",
            "pawnio_missing" => "драйвер PawnIO не установлен",
            "cpu_unsupported" => "CPU не поддерживается",
            "no_provider" => "компоненты PresentMon не найдены",
            "transition_gap" => "пауза переключения ≥ 500 мс",
            "no_gpu_load" => "нет показаний загрузки GPU",
            "no_gpu_telemetry" => "нет расширенной телеметрии GPU",
            "sensor_out_of_range" => "показания вне допустимого диапазона",
            "no_gpu" => "GPU не определён",
            "ram_invalid" => "некорректные данные RAM",
            "compositor_above_total" => "память DWM/CSRSS больше общего объёма VRAM",
            "vram_pdh_wddm_diff" => "расхождение VRAM между PDH и WDDM > 20 %",
            "no_vram_usage" => "нет данных об использовании VRAM",
            "overlay_clip" => "оверлей или окно настроек не помещается",
            "no_displays" => "мониторы не обнаружены",
            "high_cpu" => "высокая нагрузка CPU (> 5 %)",
            "high_ram" => "высокое потребление RAM (> 128 МиБ)",
            "slow_sampler" => "медленный опрос датчиков (> 1500 мс)",
            "partial" => "не все датчики доступны",
            "partial_load" => "неполные показания под нагрузкой",
            "load_test_failed" => "тест нагрузки завершился с ошибкой",
            "insufficient_batches" => "недостаточно пакетов для проверки переключения",
            "missing_overhead" => "нет данных о расходе ресурсов",
            "load_test_skipped" => "тест нагрузки не выполнен",
            "low_load_response" => "слабый отклик датчиков под нагрузкой",
            "probe_failed" | "probe_start_failed" => "тест DirectX не завершён",
            "no_frames" => "кадры не получены",
            "short_sample" | "partial_capture" => "получена только часть интервала",
            "fps_mismatch" => "расхождение FPS > 15 %",
            "delivery_gap" => "пауза доставки ≥ 500 мс",
            other => other,
        }
    }
    let badge = |status: &str| match status {
        "pass" => "[OK]",
        "skip" => "[ПРОПУСК]",
        "warn" => "[ВНИМАНИЕ]",
        "fail" => "[ОШИБКА]",
        _ => "[?]",
    };
    let lt = &data["load_test"];
    let lt_opt = |field: &str, unit: &str, dec: usize| {
        lt[field]
            .as_f64()
            .map(|v| format!("{v:.dec$} {unit}"))
            .unwrap_or_else(|| "—".into())
    };
    summary.push_str(&format!(
        "\r\nЗапуск — {mode}\r\n{}Мониторы — {monitors_text}\r\nVRAM по PDH — {}\r\nРезидентная память WDDM (сегменты без апертуры) — {}\r\n{}Нагрузка (4 с) — GPU {}, {}, {} | CPU {}, {}, {}\r\n\r\nАвтопроверка:\r\n",
        if data["system"]["remote_session"] == true {
            "Удалённый рабочий стол — да\r\n"
        } else {
            ""
        },
        gib("vram_used_bytes"),
        gib("wddm_resident_non_aperture_bytes"),
        hw["sample_ms_max"]
            .as_u64()
            .map(|ms| format!("Макс. время опроса датчиков — {ms} мс\r\n"))
            .unwrap_or_default(),
        lt_opt("gpu_load_peak", "%", 0),
        lt_opt("gpu_c_peak", "°C", 1),
        lt_opt("gpu_mhz_peak", "МГц", 0),
        lt_opt("cpu_load_peak", "%", 0),
        lt_opt("cpu_c_peak", "°C", 1),
        lt_opt("cpu_w_peak", "Вт", 1),
    ));
    for (key, label) in [
        ("fps", "Кадры и FPS"),
        ("switch", "Переключение ETW → PresentMon → ETW"),
        ("gpu_sensors", "Датчики GPU"),
        ("vram_memory", "Память RAM / VRAM"),
        ("cpu_sensors", "Датчики CPU / PawnIO"),
        ("displays", "Мониторы и DPI"),
        ("overhead", "Нагрузка диагностики"),
        ("load_test", "Тест под нагрузкой (4 с)"),
    ] {
        let entry = &checks[key];
        let st = entry["status"].as_str().unwrap_or("unknown");
        let code = entry["code"].as_str().unwrap_or("");
        if st == "pass" {
            summary.push_str(&format!("{} {}\r\n", badge(st), label));
        } else {
            summary.push_str(&format!(
                "{} {} ({})\r\n",
                badge(st),
                label,
                check_reason(code)
            ));
        }
    }
    let path = report_zip::save(
        &serde_json::to_string_pretty(&data).map_err(|_| ())?,
        &summary,
    )
    .map_err(|_| ())?;
    let overall_text = match checks["overall"].as_str() {
        Some("pass") => "пройдена",
        Some("warn") => "есть предупреждения",
        Some("partial") => "часть проверок пропущена",
        Some("fail") => "есть ошибки",
        _ => "не выполнена",
    };
    let gpu_load = lt["gpu_load_peak"]
        .as_f64()
        .or_else(|| hw["gpu_load_peak"].as_f64())
        .or_else(|| hw["gpu_load"].as_f64())
        .map(|v| format!("{v:.0}%"))
        .unwrap_or_else(|| "—".into());
    let monitors_short = if display_list.is_empty() {
        "нет данных".into()
    } else if display_list.len() > 2 {
        format!(
            "{} ({}, …)",
            display_list.len(),
            display_list[..2].join(", ")
        )
    } else {
        format!("{} ({})", display_list.len(), display_list.join(", "))
    };
    let switch_short = match f["switch_status"].as_str().unwrap_or_default() {
        "confirmed" => "OK",
        "no_provider" => "нет PresentMon",
        "no_primary" => "нет ETW",
        "no_backup_frames" if f["etw_resumed"] == true => "резерв пуст, ETW ок",
        "no_backup_frames" => "резерв пуст",
        "no_return" => "ETW не вернулся",
        _ => "не проверено",
    };
    let details = format!(
        "Итог автопроверки: {}\nFPS {} / Контроль {} · Перекл.: {}\nGPU {} · CPU {} {} · PawnIO: {}\nМониторы: {}",
        overall_text,
        number("fps"),
        number("probe_fps"),
        switch_short,
        gpu_load,
        display("cpu_c", "°C"),
        display("cpu_w", "Вт"),
        driver,
        monitors_short
    );
    Ok(Report {
        path,
        details,
        retry_admin: !admin && (f["etw_error"] == 5 || hw["pawnio"] == "access_denied"),
    })
}
pub fn dispatch(standalone: bool) -> bool {
    match std::env::args_os()
        .nth(1)
        .and_then(|v| v.into_string().ok())
        .as_deref()
    {
        Some("--font-license") => print!("{}", include_str!("../third_party/plex/LICENSE.txt")),
        Some("--probe") => {
            if probe::main().is_err() {
                std::process::exit(1)
            }
        }
        Some("--load") => {
            let secs = std::env::args()
                .nth(2)
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(4);
            if probe::load(secs, std::env::args().nth(3).as_deref()).is_err() {
                std::process::exit(1)
            }
        }
        Some("--worker") => println!("{}", checks::run()),
        Some("--diagnostics") => window(false),
        Some("--diagnostics-run") => window(true),
        _ if standalone => window(false),
        _ => return false,
    }
    true
}

enum State {
    Ready,
    Busy(Instant, std::thread::JoinHandle<Result<Report, ()>>),
    Done(Report),
    Failed,
}
thread_local! {
    static USE_SYSTEM_FONT: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    static STATE: std::cell::RefCell<State> = const { std::cell::RefCell::new(State::Ready) };
}
fn px(v: i32) -> i32 {
    v * unsafe { GetDpiForSystem() } as i32 / 96
}
fn rect(x: i32, y: i32, r: i32, b: i32) -> RECT {
    RECT {
        left: px(x),
        top: px(y),
        right: px(r),
        bottom: px(b),
    }
}
fn paint(h: HWND, state: &State) {
    let system_font = USE_SYSTEM_FONT.get();
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        let fill = |bounds: RECT, color| {
            let brush = CreateSolidBrush(color);
            FillRect(dc, &bounds, brush);
            DeleteObject(brush);
        };
        let text = |s: &str, mut area: RECT, size, color, flags| {
            let style = if size >= 22 {
                2
            } else if size >= 17 {
                1
            } else {
                0
            };
            let font = crate::font::create(px(size), style, system_font);
            let prev = SelectObject(dc, font);
            SetTextColor(dc, color);
            SetBkMode(dc, TRANSPARENT as i32);
            let mut w = wide(s);
            DrawTextW(dc, w.as_mut_ptr(), -1, &mut area, flags | DT_NOPREFIX);
            SelectObject(dc, prev);
            DeleteObject(font);
        };
        let mut body = String::new();
        let (title, label) = match state {
            State::Ready => {
                body.push_str("Проверим CPU, GPU, память, датчики под нагрузкой и захват FPS (~16 секунд). В ZIP попадут модели устройств, версии Windows и драйверов, показатели и коды ошибок.");
                ("Проверка компьютера", "Диагностика")
            }
            State::Busy(t, _) => {
                body.push_str(&format!("Идёт тест DirectX и сбор показателей. Оставьте тестовое окно открытым.\n\nПрошло {} с",t.elapsed().as_secs()));
                ("Измеряем время кадра", "Проверка…")
            }
            State::Done(result) => {
                body.push_str(&result.details);
                ("Отчёт готов", "Показать ZIP")
            }
            State::Failed => {
                body.push_str("Не удалось записать ZIP. Проверьте свободное место и доступ к папке программы.");
                ("Ошибка сохранения", "Повторить")
            }
        };
        fill(rect(0, 0, 540, 310), 0x1b1110);
        text(title, rect(28, 22, 516, 64), 26, 0xfbf6f6, DT_SINGLELINE);
        text(&body, rect(28, 74, 510, 189), 16, 0xded3d1, DT_WORDBREAK);
        text(
            "Только локальный отчёт  •  Без автоматической отправки",
            rect(28, 191, 518, 219),
            14,
            0xb9aaa6,
            DT_SINGLELINE,
        );
        let retry = matches!(state,State::Done(r) if r.retry_admin);
        if retry {
            let alt = rect(222, 230, 512, 280);
            crate::shape::rounded(dc, alt, px(16), 0x222437, 0x10111b);
            text(
                "Повторить от администратора",
                alt,
                16,
                0xfbf6f6,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER,
            );
        }
        if let State::Busy(t, _) = state {
            fill(rect(28, 166, 512, 170), 0x393029);
            fill(
                rect(
                    28,
                    166,
                    28 + (t.elapsed().as_millis().min(16000) * 484 / 16000) as i32,
                    170,
                ),
                0xff9abb,
            );
        }
        let button = rect(28, 230, if retry { 210 } else { 512 }, 280);
        crate::shape::rounded(
            dc,
            button,
            px(16),
            if matches!(state, State::Busy(..)) {
                0x59637a
            } else {
                0xbb9aff
            },
            0x10111b,
        );
        text(
            label,
            button,
            18,
            0x1b1110,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER,
        );
        EndPaint(h, &ps);
    }
}
fn activate(h: HWND) {
    STATE.with_borrow_mut(|s| match s {
        State::Ready | State::Failed => {
            *s = State::Busy(Instant::now(), std::thread::spawn(report));
            unsafe {
                SetTimer(h, 1, 250, None);
            }
        }
        State::Done(result) => {
            if let Some(root) = std::env::var_os("SystemRoot") {
                let _ = Command::new(PathBuf::from(root).join("explorer.exe"))
                    .arg("/select,")
                    .arg(&result.path)
                    .spawn();
            }
        }
        _ => (),
    });
    unsafe {
        InvalidateRect(h, null_mut(), 0);
    }
}
unsafe extern "system" fn handler(h: HWND, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        match msg {
            WM_PAINT => STATE.with_borrow(|s| paint(h, s)),
            WM_KEYDOWN if (w == 13 || w == 32) && l & (1 << 30) == 0 => activate(h),
            WM_LBUTTONUP => {
                let (x, y) = (l as i16 as i32, (l >> 16) as i16 as i32);
                if (px(28)..px(512)).contains(&x) && (px(230)..px(280)).contains(&y) {
                    let retry = STATE.with_borrow(|s| matches!(s,State::Done(r) if r.retry_admin));
                    if retry && x >= px(222) {
                        // Keep the original ZIP and window available if consent is declined.
                        if let Ok(exe) = std::env::current_exe() {
                            windows_sys::Win32::UI::Shell::ShellExecuteW(
                                h,
                                wide("runas").as_ptr(),
                                wide(&exe.to_string_lossy()).as_ptr(),
                                wide(if USE_SYSTEM_FONT.get() {
                                    "--diagnostics-run --system-font"
                                } else {
                                    "--diagnostics-run"
                                })
                                .as_ptr(),
                                null_mut(),
                                SW_SHOWNORMAL,
                            );
                        }
                    } else if !retry || x < px(210) {
                        activate(h);
                    }
                }
            }
            WM_TIMER => {
                STATE.with_borrow_mut(|s| {
                    if matches!(s,State::Busy(_,j) if j.is_finished()) {
                        KillTimer(h, 1);
                        if let State::Busy(_, j) = std::mem::replace(s, State::Failed)
                            && let Ok(Ok(p)) = j.join()
                        {
                            *s = State::Done(p);
                        }
                    }
                });
                InvalidateRect(h, null_mut(), 0);
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(h, msg, w, l),
        }
    }
    0
}
fn window(run: bool) {
    let registration = crate::font::Registration::load();
    USE_SYSTEM_FONT
        .set(!registration.available() || std::env::args_os().any(|v| v == "--system-font"));
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        let instance = GetModuleHandleW(null_mut());
        let class = wide("FastestMonCheck");
        let wc = WNDCLASSW {
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            lpfnWndProc: Some(handler),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: LoadIconW(instance, 1usize as _),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut r = rect(0, 0, 540, 310);
        AdjustWindowRect(&mut r, style, 0);
        let h = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("FastestMon • Диагностика").as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            r.right - r.left,
            r.bottom - r.top,
            null_mut(),
            null_mut(),
            instance,
            null_mut(),
        );
        if h.is_null() {
            return;
        }
        ShowWindow(h, SW_SHOW);
        if run {
            activate(h);
        }
        let mut m = MSG::default();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}
