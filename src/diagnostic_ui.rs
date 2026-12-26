use crate::{checks, metrics::wide, probe, report_zip};
use crate::{
    locale::{Language, tr},
    theme::{Theme, rgb},
};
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
    let delayed_switch = f["transition_gap_ms"]
        .as_u64()
        .is_some_and(|gap| gap >= 500);
    let switch = match f["switch_status"].as_str().unwrap_or_default() {
        "confirmed" if delayed_switch => {
            crate::locale::tr("switched with delay", "переключение с задержкой")
        }
        "confirmed" => crate::locale::tr("confirmed", "подтверждено"),
        "insufficient_batches" => crate::locale::tr(
            "too few batches or intervals",
            "недостаточно пакетов или интервалов",
        ),
        "no_provider" => crate::locale::tr(
            "skipped, PresentMon unavailable. ETW remained active",
            "пропущено, компоненты PresentMon не найдены. ETW оставлен включённым",
        ),
        "no_primary" => crate::locale::tr(
            "skipped, no initial ETW stream",
            "пропущено, нет исходного потока ETW",
        ),
        "no_backup_frames" if f["etw_resumed"] == true => crate::locale::tr(
            "no backup frames, ETW resumed",
            "PresentMon не выдал кадры, ETW возобновился",
        ),
        "no_backup_frames" => crate::locale::tr(
            "no backup frames or confirmed ETW return",
            "PresentMon не выдал кадры, возврат ETW не подтверждён",
        ),
        "no_return" => crate::locale::tr(
            "received backup frames but ETW did not resume",
            "кадры PresentMon получены, ETW не вернулся",
        ),
        _ => crate::locale::tr("not verified", "не проверено"),
    };
    let hw = &data["hardware"];
    let display = |field: &str, unit: &str| {
        hw[field]
            .as_f64()
            .map(|v| format!("{v:.1} {unit}"))
            .unwrap_or_else(|| "—".into())
    };
    let driver = match hw["pawnio"].as_str().unwrap_or_default() {
        "ok" => crate::locale::tr("ready", "работает"),
        "access_denied" => crate::locale::tr(
            "administrator access required",
            "нужны права администратора",
        ),
        "missing" => crate::locale::tr("not installed", "не установлен"),
        "unsupported" => crate::locale::tr("unsupported CPU", "нет поддержки CPU"),
        "partial" => crate::locale::tr("partial data", "не все данные"),
        "no_data" => crate::locale::tr("no readings", "нет показаний"),
        _ => crate::locale::tr("could not verify", "не удалось проверить"),
    };
    let mut summary = crate::local_format!(
        "\u{feff}FastestMon {} • DirectX 11\r\nFrame test — {}\r\nDisplay — {}. DXGI PresentCount — {}\r\nReference FPS — {}\r\nMeasured FPS — {}\r\nMean frame time — {} ms\r\nSources — {}\r\nLargest steady delivery gap — {}\r\nDuring forced handoff — {}\r\nPacket delivery intervals do not measure game frame time.\r\nETW → PresentMon → ETW — {}\r\n\r\nPawnIO — {}\r\nCPU {} — {}\r\nCPU package power — {}\r\n\r\nMissing values are unknown. See report.json for details.\r\n",
        "\u{feff}FastestMon {} • DirectX 11\r\nРезультат теста кадров — {}\r\nЭкран — {}. Счётчик DXGI PresentCount — {}\r\nКонтрольный FPS — {}\r\nFPS монитора — {}\r\nСреднее время кадра — {} мс\r\nИсточники — {}\r\nМакс. интервал между пакетами вне переходов — {}\r\nПри принудительном переключении — {}\r\nИнтервалы доставки данных не измеряют длительность игровых кадров.\r\nETW → PresentMon → ETW — {}\r\n\r\nPawnIO — {}\r\nCPU {} — {}\r\nМощность CPU Package — {}\r\n\r\nПропуск измерения не означает нулевое значение. Подробности в report.json.\r\n",
        env!("CARGO_PKG_VERSION"),
        match data["fps_status"]
            .as_str()
            .or_else(|| data["status"].as_str())
            .unwrap_or_default()
        {
            "ok" => crate::locale::tr(
                "within 15% of reference FPS",
                "FPS совпадает с контрольным в пределах 15 %"
            ),
            "no_frames" if f["presentmon"]["sdk_connected"] == true && f["etw_error"] == 5 =>
                crate::locale::tr(
                    "SDK connected without frames. ETW needs access. Retry as administrator with the display on.",
                    "SDK подключён, но кадры не поступили. Для ETW нужны права. Повторите с активным экраном от администратора."
                ),
            "no_frames" if f["etw_error"] == 5 => crate::locale::tr(
                "ETW access denied. Run diagnostics as administrator.",
                "ETW отказано в доступе. Запустите диагностику от администратора."
            ),
            "no_frames" if f["etw_lost_events"].as_u64().is_some_and(|n| n > 0) =>
                crate::locale::tr(
                    "Windows ETW reported lost events. Frame providers returned no usable frames.",
                    "Windows ETW потерял события. Источники не вернули пригодные интервалы кадров."
                ),
            "no_frames" => crate::locale::tr(
                "no data from frame providers",
                "нет данных от источников FPS"
            ),
            "probe_failed" | "probe_start_failed" =>
                crate::locale::tr("DirectX test did not finish", "тест DirectX не завершён"),
            "short_sample" | "partial_capture" => crate::locale::tr(
                "frames received for only part of the test",
                "кадры получены только на части теста"
            ),
            "fps_mismatch" => crate::locale::tr(
                "FPS differs by more than 15%",
                "расхождение FPS больше 15 %"
            ),
            "delivery_gap" => crate::locale::tr(
                "frame delivery gap of at least 500 ms",
                "перерыв в получении кадров от 500 мс"
            ),
            "switch_incomplete" => crate::locale::tr(
                "source handoff unconfirmed",
                "не удалось подтвердить переключение источников"
            ),
            "timeout" => crate::locale::tr("test timed out", "истекло время проверки"),
            _ => crate::locale::tr("diagnostic worker error", "ошибка модуля диагностики"),
        },
        match f["display"]["state"].as_str() {
            Some("on") => crate::locale::tr("on", "активен"),
            Some("off") => crate::locale::tr("off", "выключен"),
            Some("dimmed") => crate::locale::tr("dimmed", "приглушён"),
            _ => crate::locale::tr("unknown", "неизвестно"),
        },
        f["display"]["dxgi_present_count"].as_u64().map_or(
            crate::locale::tr("no data", "нет данных").into(),
            |v| v.to_string()
        ),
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
            .unwrap_or_else(|| crate::locale::tr("no data", "нет данных").into()),
        if f["normal_gap_ms"].as_u64().unwrap_or(0) == 0 {
            crate::locale::tr("no data", "нет данных").into()
        } else {
            crate::local_format!("{} ms", "{} мс", number("normal_gap_ms"))
        },
        if f["etw_pause_test"] == true {
            crate::local_format!("{} ms", "{} мс", number("transition_gap_ms"))
        } else {
            crate::locale::tr("test skipped", "проверка пропущена").into()
        },
        switch,
        driver,
        if hw["amd_tctl"] == true {
            "Tctl"
        } else {
            "Package"
        },
        display("cpu_c", "°C"),
        display("cpu_w", crate::locale::tr("W", "Вт"))
    );
    if f["etw_pause_test"] == true {
        summary.push_str(&crate::local_format!(
            "Max gaps (ms): ETW → backup {} · within backup {} · backup → ETW {}\r\n",
            "Макс. паузы (мс): ETW → резерв {} · внутри резерва {} · резерв → ETW {}\r\n",
            number("to_backup_ms"),
            number("within_backup_ms"),
            number("to_primary_ms")
        ));
    }
    let gib = |key: &str| {
        hw[key]
            .as_u64()
            .map(|n| crate::local_format!("{:.3} GiB", "{:.3} ГиБ", n as f64 / 1073741824.))
            .unwrap_or_else(|| crate::locale::tr("no data", "нет данных").into())
    };
    if let Some(lost) = f["etw_lost_events"].as_u64() {
        summary.push_str(&crate::local_format!(
            "ETW events lost — {lost}\r\n",
            "Потеряно событий ETW — {lost}\r\n"
        ));
    }
    let mode = if admin {
        crate::locale::tr("administrator", "администратор")
    } else {
        crate::locale::tr("standard", "обычный")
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
        crate::locale::tr("no data", "нет данных").into()
    } else {
        display_list.join(", ")
    };
    let checks = &data["checks"];
    fn check_reason(code: &str) -> &str {
        match code {
            "needs_admin" => crate::locale::tr(
                "administrator access required",
                "нужны права администратора",
            ),
            "pawnio_missing" => {
                crate::locale::tr("PawnIO driver missing", "драйвер PawnIO не установлен")
            }
            "cpu_unsupported" => crate::locale::tr("CPU unsupported", "CPU не поддерживается"),
            "no_provider" => {
                crate::locale::tr("PresentMon unavailable", "компоненты PresentMon не найдены")
            }
            "transition_gap" => {
                crate::locale::tr("handoff gap ≥ 500 ms", "пауза переключения ≥ 500 мс")
            }
            "no_gpu_load" => {
                crate::locale::tr("GPU usage unavailable", "нет показаний загрузки GPU")
            }
            "no_gpu_telemetry" => crate::locale::tr(
                "GPU telemetry unavailable",
                "нет расширенной телеметрии GPU",
            ),
            "sensor_out_of_range" => crate::locale::tr(
                "sensor reading out of range",
                "показания вне допустимого диапазона",
            ),
            "no_gpu" => crate::locale::tr("GPU not detected", "GPU не определён"),
            "ram_invalid" => crate::locale::tr("invalid RAM readings", "некорректные данные RAM"),
            "compositor_above_total" => crate::locale::tr(
                "DWM/CSRSS exceeds measured usage, WDDM cross-check unavailable",
                "счётчик DWM/CSRSS выше занятой VRAM, сверка с WDDM недоступна",
            ),
            "vram_pdh_wddm_diff" => crate::locale::tr(
                "VRAM difference between PDH and WDDM > 20%",
                "расхождение VRAM между PDH и WDDM > 20 %",
            ),
            "no_vram_usage" => {
                crate::locale::tr("VRAM usage unavailable", "нет данных об использовании VRAM")
            }
            "overlay_clip" => crate::locale::tr(
                "overlay or settings window does not fit",
                "оверлей или окно настроек не помещается",
            ),
            "no_displays" => crate::locale::tr("no displays detected", "мониторы не обнаружены"),
            "high_cpu" => {
                crate::locale::tr("high CPU usage (> 5%)", "высокая нагрузка CPU (> 5 %)")
            }
            "high_ram" => crate::locale::tr(
                "high RAM usage (> 128 MiB)",
                "высокое потребление RAM (> 128 МиБ)",
            ),
            "slow_sampler" => crate::locale::tr(
                "slow sensor sampling (> 1500 ms)",
                "медленный опрос датчиков (> 1500 мс)",
            ),
            "partial" => crate::locale::tr("some sensors unavailable", "не все датчики доступны"),
            "partial_load" => crate::locale::tr(
                "incomplete load measurements",
                "неполные показания под нагрузкой",
            ),
            "load_test_failed" => {
                crate::locale::tr("load test failed", "тест нагрузки завершился с ошибкой")
            }
            "insufficient_batches" => crate::locale::tr(
                "too few batches to verify handoff",
                "недостаточно пакетов для проверки переключения",
            ),
            "missing_overhead" => crate::locale::tr(
                "resource usage unavailable",
                "нет данных о расходе ресурсов",
            ),
            "load_test_skipped" => {
                crate::locale::tr("load test skipped", "тест нагрузки не выполнен")
            }
            "low_load_response" => crate::locale::tr(
                "low response during load",
                "слабый отклик датчиков под нагрузкой",
            ),
            "probe_failed" | "probe_start_failed" => {
                crate::locale::tr("DirectX test did not finish", "тест DirectX не завершён")
            }
            "no_frames" => crate::locale::tr("no frames received", "кадры не получены"),
            "short_sample" | "partial_capture" => crate::locale::tr(
                "only part of the test was captured",
                "получена только часть интервала",
            ),
            "fps_mismatch" => crate::locale::tr("FPS difference > 15%", "расхождение FPS > 15 %"),
            "delivery_gap" => crate::locale::tr("delivery gap ≥ 500 ms", "пауза доставки ≥ 500 мс"),
            other => other,
        }
    }
    let badge = |status: &str| match status {
        "pass" => "[OK]",
        "skip" => crate::locale::tr("[SKIP]", "[ПРОПУСК]"),
        "warn" => crate::locale::tr("[WARNING]", "[ВНИМАНИЕ]"),
        "fail" => crate::locale::tr("[FAILED]", "[ОШИБКА]"),
        _ => "[?]",
    };
    let lt = &data["load_test"];
    let lt_opt = |field: &str, unit: &str, dec: usize| {
        lt[field]
            .as_f64()
            .map(|v| format!("{v:.dec$} {unit}"))
            .unwrap_or_else(|| "—".into())
    };
    summary.push_str(&crate::local_format!("\r\nAccess — {mode}\r\n{}Displays — {monitors_text}\r\nDedicated VRAM (PDH) — {}\r\nSystem RAM used by GPU — {}\r\nTotal GPU memory in use — {}\r\nWDDM resident memory (non-aperture segments) — {}\r\n{}Load (4 s) — GPU {}, {}, {} | CPU {}, {}, {}\r\n\r\nChecks\r\n", "\r\nЗапуск — {mode}\r\n{}Мониторы — {monitors_text}\r\nВыделенная VRAM (PDH) — {}\r\nОЗУ, занятая GPU — {}\r\nВсего памяти GPU занято — {}\r\nРезидентная память WDDM (сегменты без апертуры) — {}\r\n{}Нагрузка (4 с) — GPU {}, {}, {} | CPU {}, {}, {}\r\n\r\nАвтопроверка:\r\n",
        if data["system"]["remote_session"] == true {
            crate::locale::tr("Remote desktop — yes\r\n", "Удалённый рабочий стол — да\r\n")
        } else {
            ""
        },
        gib("vram_used_bytes"),
        gib("gpu_shared_bytes"),
        gib("gpu_total_used_bytes"),
        gib("wddm_resident_non_aperture_bytes"),
        hw["sample_ms_max"]
            .as_u64()
            .map(|ms| crate::local_format!("Longest sensor poll — {ms} ms\r\n", "Макс. время опроса датчиков — {ms} мс\r\n"))
            .unwrap_or_default(),
        lt_opt("gpu_load_peak", "%", 0),
        lt_opt("gpu_c_peak", "°C", 1),
        lt_opt("gpu_mhz_peak", crate::locale::tr("MHz", "МГц"), 0),
        lt_opt("cpu_load_peak", "%", 0),
        lt_opt("cpu_c_peak", "°C", 1),
        lt_opt("cpu_w_peak", crate::locale::tr("W", "Вт"), 1),
    ));
    for (key, label) in [
        ("fps", crate::locale::tr("Frames and FPS", "Кадры и FPS")),
        (
            "switch",
            crate::locale::tr(
                "ETW → PresentMon → ETW handoff",
                "Переключение ETW → PresentMon → ETW",
            ),
        ),
        (
            "gpu_sensors",
            crate::locale::tr("GPU sensors", "Датчики GPU"),
        ),
        (
            "vram_memory",
            crate::locale::tr("RAM and VRAM", "Память RAM / VRAM"),
        ),
        (
            "cpu_sensors",
            crate::locale::tr("CPU sensors and PawnIO", "Датчики CPU / PawnIO"),
        ),
        (
            "displays",
            crate::locale::tr("Displays and scaling", "Мониторы и DPI"),
        ),
        (
            "overhead",
            crate::locale::tr("Diagnostic overhead", "Нагрузка диагностики"),
        ),
        (
            "load_test",
            crate::locale::tr("Load test (4 s)", "Тест под нагрузкой (4 с)"),
        ),
    ] {
        let entry = &checks[key];
        let st = entry["status"].as_str().unwrap_or("unknown");
        let code = entry["code"].as_str().unwrap_or("");
        if st == "pass" {
            summary.push_str(&format!("{} {}\r\n", badge(st), label));
            if key == "vram_memory" && crate::checks::compositor_above_usage(hw) {
                summary.push_str(crate::locale::tr(
                    "DWM/CSRSS counters exceed adapter usage and may include shared resources. Do not add them to game VRAM.\r\n",
                    "Счётчик DWM/CSRSS выше занятой VRAM и может включать общие ресурсы. Не прибавляйте его к памяти игры.\r\n",
                ));
            }
        } else {
            summary.push_str(&format!(
                "{} {} ({})\r\n",
                badge(st),
                label,
                check_reason(code)
            ));
        }
    }
    if f["dca_overflow_last_hour"] == true {
        summary.push_str(crate::locale::tr(
            "\r\nWindows recorded a DCA_PMON trace buffer overflow in the last hour. This event alone does not establish the cause of a capture failure.\r\n",
            "\r\nЗа последний час Windows зарегистрировала переполнение буфера DCA_PMON. По одному событию нельзя установить причину сбоя захвата.\r\n",
        ));
    }
    let path = report_zip::save(
        &serde_json::to_string_pretty(&data).map_err(|_| ())?,
        &summary,
    )
    .map_err(|_| ())?;
    let overall_text = match checks["overall"].as_str() {
        Some("pass") => crate::locale::tr("passed", "пройдена"),
        Some("warn") => crate::locale::tr("warnings", "есть предупреждения"),
        Some("partial") => crate::locale::tr("some checks skipped", "часть проверок пропущена"),
        Some("fail") => crate::locale::tr("failed", "есть ошибки"),
        _ => crate::locale::tr("not run", "не выполнена"),
    };
    let gpu_load = lt["gpu_load_peak"]
        .as_f64()
        .or_else(|| hw["gpu_load_peak"].as_f64())
        .or_else(|| hw["gpu_load"].as_f64())
        .map(|v| format!("{v:.0}%"))
        .unwrap_or_else(|| "—".into());
    let monitors_short = if display_list.is_empty() {
        crate::locale::tr("no data", "нет данных").into()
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
        "confirmed" if delayed_switch => crate::locale::tr("delayed", "с задержкой"),
        "confirmed" => "OK",
        "insufficient_batches" => crate::locale::tr("insufficient samples", "мало данных"),
        "no_provider" => crate::locale::tr("no PresentMon", "нет PresentMon"),
        "no_primary" => crate::locale::tr("no ETW", "нет ETW"),
        "no_backup_frames" if f["etw_resumed"] == true => {
            crate::locale::tr("no backup frames, ETW resumed", "резерв пуст, ETW ок")
        }
        "no_backup_frames" => crate::locale::tr("no backup frames", "резерв пуст"),
        "no_return" => crate::locale::tr("ETW did not resume", "ETW не вернулся"),
        _ => crate::locale::tr("not verified", "не проверено"),
    };
    let denied = f["etw_error"] == 5;
    let retry_admin = !admin && (denied || hw["pawnio"] == "access_denied");
    let details = if data["fps_status"] == "no_frames"
        && f["etw_lost_events"].as_u64().is_some_and(|n| n > 0)
    {
        let fps = number("probe_fps");
        let lost = f["etw_lost_events"].as_u64().unwrap_or(0);
        crate::local_format!(
            "Reference {fps} FPS · No frames captured\nETW lost {lost} events. Check Windows tracing and the PresentMon service.\nThe ZIP includes the original counters.",
            "Контроль {fps} FPS · Кадры не получены\nETW потерял {lost} событий. Проверьте трассировку Windows и службу PresentMon.\nИсходные счётчики сохранены в ZIP."
        )
    } else if !denied && data["fps_status"] == "no_frames" && f["dca_overflow_last_hour"] == true {
        // A historical overflow must not mask a current access denial.
        // The ZIP summary above always retains the overflow evidence.
        let fps = number("probe_fps");
        crate::local_format!(
            "Reference {fps} FPS · No frames captured\nWindows logged a DCA_PMON buffer overflow in the last hour.\nCheck Windows tracing. The ZIP includes capture counters.",
            "Контроль {fps} FPS · Кадры не получены\nЗа последний час переполнился буфер DCA_PMON.\nПроверьте трассировку Windows. Счётчики сохранены в ZIP."
        )
    } else if denied && data["fps_status"] == "no_frames" {
        let fps = number("probe_fps");
        let hint = if admin {
            tr(
                "Check Windows tracing permissions. The ZIP contains the error codes.",
                "Проверьте права на трассировку Windows. Коды ошибок сохранены в ZIP.",
            )
        } else {
            tr(
                "Retry as administrator to allow Windows frame tracing.",
                "Повторите от администратора, чтобы разрешить сбор кадров.",
            )
        };
        crate::local_format!(
            "Reference {fps} FPS · No frames captured\nWindows denied access to ETW (5). The backup provided no frames.\n{hint}",
            "Контроль {fps} FPS · Кадры не получены\nWindows отказала в доступе к ETW (5). Резерв не выдал кадры.\n{hint}"
        )
    } else {
        crate::local_format!(
            "Checks — {}\nFPS {} / Reference {} · Handoff — {}\nGPU {} · CPU {} {} · PawnIO — {}\nDisplays — {}",
            "Итог автопроверки: {}\nFPS {} / Контроль {} · Перекл.: {}\nGPU {} · CPU {} {} · PawnIO: {}\nМониторы: {}",
            overall_text,
            number("fps"),
            number("probe_fps"),
            switch_short,
            gpu_load,
            display("cpu_c", "°C"),
            display("cpu_w", crate::locale::tr("W", "Вт")),
            driver,
            monitors_short
        )
    };
    Ok(Report {
        path,
        details,
        retry_admin,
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
        Some("--worker") => {
            use std::io::Write;
            println!("{}", checks::run());
            let _ = std::io::stdout().flush();
            crate::service::finish_process(0);
        }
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
    static DPI: std::cell::Cell<i32> = const { std::cell::Cell::new(96) };
    static APPEARANCE: std::cell::Cell<(Theme,u8)> = const { std::cell::Cell::new((Theme::Midnight,0)) };
    static ADMIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static USE_SYSTEM_FONT: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    static STATE: std::cell::RefCell<State> = const { std::cell::RefCell::new(State::Ready) };
}
fn px(v: i32) -> i32 {
    (v * DPI.get() + 48) / 96
}
fn rect(x: i32, y: i32, r: i32, b: i32) -> RECT {
    RECT {
        left: px(x),
        top: px(y),
        right: px(r),
        bottom: px(b),
    }
}
fn title() -> &'static str {
    tr("FastestMon • Diagnostics", "FastestMon • Диагностика")
}

fn offer_admin(state: &State) -> bool {
    !ADMIN.get()
        && (matches!(state, State::Ready) || matches!(state,State::Done(r) if r.retry_admin))
}

fn paint(h: HWND, state: &State) {
    let (theme, accent) = APPEARANCE.get();
    let p = theme.palette(accent);
    let system_font = USE_SYSTEM_FONT.get();
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        draw(dc, state, system_font, p);
        EndPaint(h, &ps);
    }
}
fn draw(dc: HDC, state: &State, system_font: bool, p: crate::theme::Palette) {
    unsafe {
        let fill = |bounds: RECT, color| {
            let brush = CreateSolidBrush(rgb(color));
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
            SetTextColor(dc, rgb(color));
            SetBkMode(dc, TRANSPARENT as i32);
            let mut w = wide(s);
            DrawTextW(dc, w.as_mut_ptr(), -1, &mut area, flags | DT_NOPREFIX);
            SelectObject(dc, prev);
            DeleteObject(font);
        };
        let mut body = String::new();
        let (title, label) = match state {
            State::Ready => {
                body.push_str(crate::locale::tr("Check FPS, memory, CPU and GPU sensors in about 16 seconds, including four seconds under load. The ZIP contains hardware models, Windows and driver versions, readings and error codes.", "Проверим CPU, GPU, память, датчики под нагрузкой и захват FPS (~16 секунд). В ZIP попадут модели устройств, версии Windows и драйверов, показатели и коды ошибок."));
                (
                    crate::locale::tr("Check this computer", "Проверка компьютера"),
                    crate::locale::tr("Run diagnostics", "Диагностика"),
                )
            }
            State::Busy(t, _) => {
                body.push_str(&crate::local_format!("Testing DirectX and collecting readings. Keep the test window open.\n\nElapsed {} s", "Идёт тест DirectX и сбор показателей. Оставьте тестовое окно открытым.\n\nПрошло {} с",t.elapsed().as_secs()));
                (
                    crate::locale::tr("Measuring frame times", "Измеряем время кадра"),
                    crate::locale::tr("Testing…", "Проверка…"),
                )
            }
            State::Done(result) => {
                body.push_str(&result.details);
                (
                    crate::locale::tr("Report ready", "Отчёт готов"),
                    crate::locale::tr("Show ZIP", "Показать ZIP"),
                )
            }
            State::Failed => {
                body.push_str(crate::locale::tr("Could not write the ZIP. Check disk space and folder permissions.", "Не удалось записать ZIP. Проверьте свободное место и доступ к папке программы."));
                (
                    crate::locale::tr("Could not save report", "Ошибка сохранения"),
                    crate::locale::tr("Retry", "Повторить"),
                )
            }
        };
        fill(rect(0, 0, 540, 310), p.bg);
        let ready = matches!(state, State::Ready);
        text(
            title,
            rect(28, 22, if ready { 399 } else { 516 }, 64),
            26,
            p.ink,
            DT_SINGLELINE,
        );
        if ready {
            let button = rect(408, 20, 512, 56);
            crate::shape::rounded(dc, button, px(14), p.tile, p.bg);
            text(
                Language::alternative().name(),
                button,
                15,
                p.accent,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER,
            );
        }
        text(&body, rect(28, 74, 510, 189), 16, p.ink, DT_WORDBREAK);
        text(
            crate::locale::tr(
                "Local report only  •  No automatic uploads",
                "Только локальный отчёт  •  Без автоматической отправки",
            ),
            rect(28, 191, 518, 219),
            14,
            p.muted,
            DT_SINGLELINE,
        );
        let retry = offer_admin(state);
        if retry {
            let alt = rect(222, 230, 512, 280);
            crate::shape::rounded(dc, alt, px(16), p.tile, p.bg);
            text(
                if ready {
                    tr("Run as administrator", "От администратора")
                } else {
                    tr("Retry as administrator", "Повторить от администратора")
                },
                alt,
                16,
                p.ink,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER,
            );
        }
        if let State::Busy(t, _) = state {
            fill(rect(28, 166, 512, 170), p.tile);
            fill(
                rect(
                    28,
                    166,
                    28 + (t.elapsed().as_millis().min(16000) * 484 / 16000) as i32,
                    170,
                ),
                p.accent,
            );
        }
        let button = rect(28, 230, if retry { 210 } else { 512 }, 280);
        crate::shape::rounded(
            dc,
            button,
            px(16),
            if matches!(state, State::Busy(..)) {
                p.muted
            } else {
                p.accent
            },
            p.bg,
        );
        text(
            label,
            button,
            18,
            p.bg,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER,
        );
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
            WM_DPICHANGED if l != 0 => {
                let r = &*(l as *const RECT);
                DPI.set((w as u16 as i32).max(1));
                SetWindowPos(
                    h,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
                InvalidateRect(h, null_mut(), 0);
            }
            WM_KEYDOWN if w == 0x41 && l & (1 << 30) == 0 && STATE.with_borrow(offer_admin) => {
                elevate(h)
            }
            WM_KEYDOWN if w == 0x1b => {
                PostMessageW(h, WM_CLOSE, 0, 0);
            }
            WM_KEYDOWN if (w == 13 || w == 32) && l & (1 << 30) == 0 => activate(h),
            WM_LBUTTONUP => {
                let (x, y) = (l as i16 as i32, (l >> 16) as i16 as i32);
                if (px(408)..px(512)).contains(&x)
                    && (px(20)..px(56)).contains(&y)
                    && STATE.with_borrow(|s| matches!(s, State::Ready))
                {
                    Language::alternative().activate();
                    SetWindowTextW(h, wide(title()).as_ptr());
                    InvalidateRect(h, null_mut(), 0);
                }
                if (px(28)..px(512)).contains(&x) && (px(230)..px(280)).contains(&y) {
                    let retry = STATE.with_borrow(offer_admin);
                    if retry && x >= px(222) {
                        elevate(h);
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
// Only pass options generated from parsed enums and validated numbers across UAC.
fn elevate(h: HWND) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let (theme, accent) = APPEARANCE.get();
    let args = format!(
        "--diagnostics-run --lang {} --theme {} --accent {}{}",
        tr("en", "ru"),
        theme.code(),
        accent,
        if USE_SYSTEM_FONT.get() {
            " --system-font"
        } else {
            ""
        }
    );
    let result = unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            h,
            wide("runas").as_ptr(),
            wide(&exe.to_string_lossy()).as_ptr(),
            wide(&args).as_ptr(),
            null_mut(),
            SW_SHOWNORMAL,
        )
    };
    // On cancellation keep the window, and always preserve an earlier report.
    if result as usize > 32 && STATE.with_borrow(|s| matches!(s, State::Ready)) {
        unsafe {
            PostMessageW(h, WM_CLOSE, 0, 0);
        }
    }
}
fn window(run: bool) {
    let args: Vec<_> = std::env::args_os().collect();
    let arg = |key: &str| {
        args.windows(2)
            .find(|w| w[0] == key)
            .and_then(|w| w[1].to_str())
            .unwrap_or_default()
    };
    match arg("--lang") {
        "en" => Language::English,
        "ru" => Language::Russian,
        _ => Language::Auto,
    }
    .activate();
    let accent = arg("--accent")
        .parse::<u8>()
        .ok()
        .filter(|x| *x <= 4)
        .unwrap_or(0);
    APPEARANCE.set((Theme::from_code(arg("--theme")), accent));
    ADMIN.set(unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 });
    let registration = crate::font::Registration::load();
    USE_SYSTEM_FONT
        .set(!registration.available() || std::env::args_os().any(|v| v == "--system-font"));
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        DPI.set(GetDpiForSystem() as i32);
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
        AdjustWindowRectExForDpi(&mut r, style, 0, 0, DPI.get() as u32);
        let h = CreateWindowExW(
            0,
            class.as_ptr(),
            wide(title()).as_ptr(),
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
        let dpi = GetDpiForWindow(h);
        if dpi != 0 && dpi != DPI.get() as u32 {
            DPI.set(dpi as i32);
            let mut r = rect(0, 0, 540, 310);
            AdjustWindowRectExForDpi(&mut r, style, 0, 0, dpi);
            SetWindowPos(
                h,
                null_mut(),
                0,
                0,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE,
            );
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

#[cfg(test)]
#[test]
fn offer_elevation_before_running_and_only_retry_relevant_failures() {
    ADMIN.set(false);
    assert!(offer_admin(&State::Ready));
    let done = |retry_admin| {
        State::Done(Report {
            path: PathBuf::new(),
            details: String::new(),
            retry_admin,
        })
    };
    assert!(!offer_admin(&done(false)));
    assert!(offer_admin(&done(true)));
    ADMIN.set(true);
    assert!(!offer_admin(&State::Ready));
    assert!(!offer_admin(&done(true)));
}
