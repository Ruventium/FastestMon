# FastestMon 1.6.4

- Closing settings keeps monitoring and recording active. Choose **To tray** or, after edits, **Save and close**. Apply keeps the panel open. Cancel and Alt+F4 discard unsaved edits.
- To stop the application, choose **Quit FastestMon** in the tray menu or use the exit shortcut (Alt+F12 by default).

# FastestMon 1.6.3

- Detect sustained pairs of short and long Present intervals even when a short interval exceeds 0.85 ms. Keep raw timing and total submission FPS intact.
- Show the estimated multiplier in the overlay and CSV. If simulation markers are available without a display timeline, the paired estimate must also agree with the simulation rate.

# FastestMon 1.6.2 · Preview

- Keep the UI responsive if the frame SDK hangs while closing a stale stream. New workers stop waiting for SDK ownership after 250 ms.
- Allow up to two seconds for SDK cleanup at process exit, after UI and recording cleanup. A stuck SDK no longer leaves a monitor or diagnostic worker behind during DLL teardown.
- Store the latest observed SDK close stall in last-sdk-stall.json beside the active profile. No process identities or memory dumps are collected.

# FastestMon 1.6.1 · Preview

- Show dedicated usage as a percentage, free VRAM and estimated evictions since the last sample. Flag budget overruns and rising evictions near the local budget.
- Hide DWM and CSRSS from the VRAM list by default. Use + DWM to include them per profile.
- Label process readings as PDH and record both PDH and WDDM readings for the same DX11 probe in diagnostics.

# FastestMon 1.6.0 · Preview

- Navigate settings using a sidebar that collapses to icons. Narrow windows can show the preview on its own page.
- See actual GPU, VRAM, CPU and RAM readings in Overview. Switch the overlay preview between sample data and the existing hardware sampler.
- Edit per-app visibility and profile assignments, remap shortcuts, and open the layout editor directly from the sidebar.
- Use separate AVG, 1% Low, 0.1% Low and frame generation controls. Hover over metrics for explanations.
- Check for updates or open the recordings folder from About. Existing profiles remain compatible.

- Background SDK capture may still undercount FPS or delay updates. Keep the game focused when recording.

## Also included from the 1.5.2 preview

- Drag the right edge, bottom edge or corner to resize Settings and Benchmarks together. Apply saves the size and leaves the current page open. The preview header shows the running version.
- Toggle AVG FPS directly in each profile. The low FPS selections stay independent and reflect what the overlay actually shows.
- Keep sign-in launches in the tray even when another copy already owns the profile. A manual relaunch still opens Settings.

# FastestMon 1.5.1 · Preview

- Mark foreground state at packet collection in CSV. Warn in the analyzer when background SDK samples may understate FPS. Existing recordings remain readable.

- Compare missing DXGI submissions against raw SDK timestamps in traced game tests. Report background ETW losses separately from the capture session.

- Keep the active display SDK session and frame history when switching profiles that differ in latency visibility. Clear only the old latency samples.

- Report ETW losses when a frame probe captures no intervals. Back off repeated console launches after a silent fallback on a lossy direct ETW session.

- Use event timestamps to avoid false blank sections on source changes. For fresh batches spanning over 200 ms, draw up to 120 ms of the tail over subsequent updates. FPS, recording and stall detection still use the original samples immediately.

- Keep generated and application FPS and latency history when the same live SDK stream moves between collectors. Do not replay samples on handoff.
- Sort imported CSV files by modification time unless they follow the native recording filename format.
- Show delivery gaps separately in the DX11 test and reject missing or duplicate graph summaries.

- Resume ETW on a current batch of at least two intervals when the backup has been silent for 170 ms. Keep two-batch confirmation for a live backup.
- During recovery, keep slow ETW intervals that start on or after the last published backup QPC. Allow two separate ETW batches 170–349 ms apart to confirm recovery after a silent timestamped backup if the latest event is current. Keep conservative handling for clockless CSV.
- Preserve SDK delivery counters across reconnects for the same target. Avoid starting new providers while the DX11 probe drains.
- Report recent DCA_PMON buffer overflow as a boolean when Windows permits reading the event log. No event text is exported.
- Reuse the overlay's SDK stream for the same game during failover only if the latest queued Present is less than 350 ms old by QPC. Do not require optional display metadata or mistake a late display update for a recent submission. Keep overlap checks and the cold-start fallback. Add `Test-Game.ps1 -VerifyDisplay` to exercise this path.
- Poll the SDK queue more frequently during startup only, until the first batch or 350 ms. The normal update cadence and the 500 ms delivery limit are unchanged.
- Report delivery gaps and empty graphs per verification cycle, ETW loss and empty SDK reads immediately preceding late replies. Distinguish the most recent SDK flush result from past errors.
- Keep current ETW access-denied guidance visible when an earlier DCA_PMON overflow is also present.
- Known issues — capture can still return no frames during severe ETW event loss. SDK delivery gaps above one second and reference mismatches in DX11 and Megabonk remain release blockers.

# FastestMon 1.5.0

- Known limitation — SDK fallback may deliver frames in bursts about a second apart.
- Optional FastestMon Capture service for standard accounts. CPU telemetry via PawnIO can still require elevation.
- Optional elevated tray startup for the installing administrator. Portable builds do not register tasks or services.

- Switch the upper chart between FPS, mean frame time and longest frame per interval. Click or press Space to pin the cursor. Home and End jump to the first and last samples.
- Use elapsed frame time for curves, events, cursor hit testing and A/B alignment. Equal frame counts can span different durations.
- Group controls on the main page and open the layout editor directly.
- Flag packet gaps from 500 ms. Game checks now log the returned batch span, longest frame and source change.

## Also included from the 1.4 preview

- Retry once if the SDK connects without delivering frames while ETW access is denied. Release packaging now stops on failed frame measurements.
- Drag seven overlay blocks within each profile or move them with arrows. Reset to follow the global order.
- Show the manual frame generation multiplier separately from automatic estimates.
- Drop stale display intervals and latency samples on stream recovery. Reject mixed XeFG and AFMF labels in one measurement window.

# FastestMon 1.3.0 · 2026-12-20

- Reorder 10 GPU and 3 CPU metrics within their sections per profile. Existing layouts keep their defaults.
- Select WDDM independently for six overlay readings. CSV and alerts retain the profile source.
- Inspect FPS and time for both runs at the same relative position in Benchmarks.
- Add the Plum theme and clarify VRAM checks when compositor counters exceed adapter usage.

# FastestMon 1.2.0 · 2026-12-18

- New per-profile Sensors page with GPU and CPU metric switches, width and section colors. Separate Radeon edge and hotspot readings; expose AMD ADL as an explicit source.
- System tray hardware alerts (`src/alerts.rs`, General → Alerts) for GPU/CPU overheating, thermal throttling (skipping routine power limits), VRAM/RAM usage and budget pressure, and battery low/critical/AC discharge after 3 sustained samples with configurable repeat cooldown and memory warning highlight in the overlay.
- All six GPU/CPU/RAM section orders and installed Windows font selection (`IBM Plex Sans`, `Segoe UI`, `Consolas`, `Bahnschrift`, or custom `font_family`).
- Optional display and input latency from the local PresentMon SDK. CSV records both and Benchmarks can graph them.
- Share one SDK query when fallback is active. Include ETW event-loss counters in diagnostics.

- Show game name, chronological run number and local recording start time in Benchmarks. Update the inspector when hovering over either chart.
- Launch sign-in shortcuts and installer tasks in the tray, including on recoverable hotkey conflicts.

# FastestMon 1.1.1 · 2026-12-18

- Show displayed and application FPS for XeFG and AFMF when tagged SDK data is available. Mark inferred or manually scaled readings with ≈FG. Export both readings and the mode in CSV and support a visible game probe with `--smoke <path> --pid <pid> --show-graph`.
- Added adapter memory breakdown and per-app Windows memory budget to the overlay, plus six optional memory columns and a memory summary.
- Kept the overlay layout stable while waiting for frames. The recording still flags delivery gaps from 500 ms.
- Added experimental Intel and AMD driver frame limits. Preserve unreadable recovery journals and report unsupported limits. Hardware validation of writes and restoration remains open.

# FastestMon 1.1.0

- **Энергопотребление, батарея и обновлённый экран «Замеры» (`metrics.rs`, `benchmark.rs`, `analysis.rs`, `ui.rs`):** добавлен сбор ваттности разряда, остатка энергии (Вт·ч) и оставшегося времени через `CallNtPowerInformation(SystemBatteryState)`, расширена запись CSV до 19 столбцов (`cpu_w`, `gpu_w`, `bat_pct`, `bat_w`, `bat_wh`, `bat_rem_s` с полной обратной совместимостью), а на экране «Замеры» добавлен режим **«Питание · Вт»** (`ChartMode::Power`), карточка `БАТАРЕЯ` / `МОЩНОСТЬ` и отображение Вт/% в инспекторе момента.
- **Установка для всех пользователей и автозапуск от администратора без UAC (`packaging/FastestMon.iss`):** в установщике появился выбор «Для всех пользователей / Только для меня» (`Program Files` или `%LOCALAPPDATA%`), а также задача Планировщика заданий Windows (`/RL HIGHEST`, триггер входа любого пользователя, удаление при деинсталляции).
- **Проверка обновлений в трее (`update.rs`, `tray.rs`, `main.rs`):** пункт «Проверить обновления» выполняет неблокирующий HTTPS-запрос к GitHub Releases `latest` через `winhttp.dll` (строго из `System32`) и показывает уведомление `NIF_INFO`.
- **Нативные датчики AMD Radeon (`amd.rs`, `metrics.rs`):** добавлена поддержка `ADL2_New_QueryPMLogData_Get` через `atiadlxx.dll` (System32): температуры (`EDGE`/`GFX`/`Hotspot`/`VRAM`), частоты ядра/памяти, мощность в Вт, вентиляторы (RPM/%), напряжение и причины троттлинга (`THM`/`PWR`/`HW`) с откатом на `WDDM`.
- **Структура репозитория, безопасность и дистрибуция (`SECURITY.md`, `packaging/winget/`, `docs/`):** второстепенные руководства вынесены в `docs/`, добавлена политика SignPath Foundation, манифесты Winget 1.6.0 и витрина проекта на GitHub Pages.

# FastestMon 1.0.0

- **Живая проверка и релиз `1.0.0`:** подтверждено переключение источников и точность времени кадра в **Megabonk** (`212,61 FPS`, `100%` интервалов в пределах `50 мкс`, `empty_graph=0`, `max_gap_ms=341` в штатном режиме `-Backup Auto` и `4/4` циклов точности Console + SDK), измерено фоновое потребление ресурсов (`0%` CPU, `19 МиБ` WS, `10` потоков, `15` GDI) и пройдена полная проверка поставки (`Finalize-Release.ps1`).
- **Ограничитель FPS (`limiter.rs`, `config.rs`, `ui.rs`, `main.rs`):** в «Общих» параметрах добавлен безопасный драйверный ограничитель FPS (`Выкл / 30–240 FPS`, NVIDIA DRS через системную `nvapi64.dll` без инжекта DLL) с журналом восстановления `frame-limit.json` и автоматическим откатом при закрытии или сбое.
- **Доработки по ревью (`visibility.rs`, `analysis.rs`, `ui.rs`):** добавлено определение `DX10` (`d3d10.dll` / `d3d10core.dll`), периодическая повторная проверка API раз в 2 с, счётчик пропущенных битых строк CSV (`skipped_rows`), а также уточнены цвета/контраст `CPU%`, ось `100%` и порог микропиков в «Замерах».

# FastestMon 0.18.0 · тестовая сборка

- **Окно настроек (`main.rs`, `ui.rs`):** окно параметров переведено в обычный режим (`HWND_NOTOPMOST`) и свободно перетаскивается за верхнюю область заголовка; игровой оверлей сохраняет `HWND_TOPMOST`.
- **Телеметрия в записи CSV (`benchmark.rs`, `main.rs`):** запись замеров расширена до 13 столбцов синхронизированной телеметрии (`cpu_load`, `gpu_load`, `cpu_c`, `gpu_c`, `cpu_mhz`, `gpu_mhz`, `ram_mb`, `vram_mb`, `throttling`) с обратной совместимостью с прежними 4-столбцовыми CSV и продолжением опроса датчиков во время активной записи.
- **Анализатор «Замеры» (`analysis.rs`, `ui.rs`):** добавлен встроенный экран разбора CSV-сессий с KPI-сводкой и сравнением `A vs B`, синхронизированными графиками `frame_ms` и `GPU% / CPU%`, разметкой фризов, смен источников и теплового троттлинга, интерактивным курсором, инспектором момента («что, когда и почему»), переходом по ключевым событиям, защитой от пустых интервалов/UTF-8 имён/битых строк и единым порогом статтеров (`stutter_limit`).
- **Определение графического API и ограничений GPU (`visibility.rs`, `nvidia.rs`, `intel.rs`, `ui.rs`):** в строке источника кадров автоматически отображается графический API активного процесса (`DX12`, `Vulkan`, `DX11`, `OpenGL`, `DX9`), а в строке GPU NVIDIA NVML добавлена индикация причины ограничения частот (`THM`, `PWR`, `HW`).

# FastestMon 0.17.0 · тестовая сборка

- **Интерфейс, локализация и управление:** добавлены русский и английский языки с автовыбором (`locale.rs`), 4 темы с независимым выбором цвета акцента (`theme.rs`), попиксельная отрисовка переключателей и кнопок под масштаб DPI (`shape.rs`), редактирование активного профиля и переназначение 6 горячих клавиш с проверкой конфликтов (`hotkeys.rs`), тематическое меню трея на отдельном потоке без пауз захвата кадров (`popup.rs`, `tray.rs`) и повышение прав в один клик с подтверждением UAC (`startup.rs`).
- **Надёжность захвата и статистики:** выбор активного swapchain в резервном захвате без смешивания или удвоения FPS (`chains.rs`, `frames.rs`), сохранение скользящих 1% / 0,1% Low при смене источника (`benchmark.rs`), защита от повторных неидентифицированных столбцов при `--compare` и экспоненциальный откат при повторных сбоях резервной консоли (`console.rs`, `service.rs`).
- **Диагностика и документация:** фаза 4 с нагрузки `--load` привязана к измеряемому видеоадаптеру и уточнены статусы пропущенных/недоступных показаний (`checks.rs`, `metrics.rs`, `pawn.rs`), основной [README.md](README.md) переведён на английский с русской версией [README.ru.md](README.ru.md), убраны упоминания сторонних мониторов.

# FastestMon 0.16.0 · тестовая сборка

- В `FastestMon-Diagnostics` добавлена безопасная 4-секундная фаза нагрузки GPU+CPU (`--load` на базе headless D3D11 `2048×2048` `ClearRenderTargetView` + `GenerateMips` с `D3D11_QUERY_EVENT` от сброса TDR и 4 потоками CPU), раздел `load_test` с пиками (`gpu_load_peak`, `gpu_mhz_peak`, `vram_mhz_peak`, `gpu_w_peak`, `fans_rpm_peak`, `cpu_load_peak`, `cpu_c_peak`, `cpu_w_peak`) и 8-й вердикт автопроверки `checks.load_test` (`[OK] Тест под нагрузкой (4 с)`).
- В [матрице функций](docs/FEATURE_MATRIX.md), [плане](docs/ROADMAP.md) и [журнале замеров](docs/RESULTS.md) подтверждена работа AMD `PawnIO` (`Zen 2` / `Zen 4` `Tctl`) и `NVIDIA NVML` (`RTX 3060`) по отчётам тестеров `0.15.0`.

# FastestMon 0.15.0 · тестовая сборка

- В `FastestMon-Diagnostics` добавлена автоматическая матрица проверок (`checks` в `report.json`, блок `Автопроверка:` в `summary.txt` и компактная сводка в окне): контроль точности FPS, переключения `ETW → PresentMon → ETW`, пиковой нагрузки и диапазонов датчиков GPU (`gpu_load_peak`), согласованности `RAM / VRAM` и композиторов (`DWM / CSRSS`), состояния `CPU / PawnIO`, вместимости макетов на всех подключённых мониторах с реальным DPI (`DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2`, `overlay_fit`) и собственной нагрузки (`overhead`).
- В отчёт диагностики добавлены признаки удалённого рабочего стола (`remote_session`) и portable-режима (`portable`), статус драйверных модулей GPU (`backends.igcl`, `backends.nvml`), а также замер длительности фонового опроса датчиков (`sample_count`, `sample_ms_max` с предупреждением `slow_sampler` при > 1 500 мс).
- Обновлены [инструкция тестера](docs/TESTING.md) и автопроверка `scripts/Test-Diagnostics.ps1` под новые разделы отчёта.

# FastestMon 0.14.0 · тестовая сборка

- Добавлена привязка отдельного профиля («Игра», «Строка», «Подробно» или «Общий») к конкретному приложению через меню в трее «Профиль приложения» с сохранением в `profiles.json` и поддержкой циклического переключения по `Alt+F7`.
- Состояние графика и текстового среднего (`FrameView`) вынесено из `ui.rs` в платформонезависимый модуль [frame_view.rs](https://github.com/Ruventium/FastestMon/blob/main/src/frame_view.rs); расширено матричное тестирование масштабирования по разрешениям `1280×720`–`3840×2160` и DPI `100–200%`.
- Зафиксированы результаты замеров с повышением прав (`0.13.0`, Arc B580) и сторонний диагностический отчёт на `AMD Ryzen 7 PRO 3700 + Radeon RX 6700 XT`.
- PR Dependabot сгруппированы по связке `windows` + `windows-sys` в `.github/dependabot.yml`.

# FastestMon 0.13.0 · тестовая сборка

- В F10 → «Общие» добавлены выбор цветовой темы акцента (5 вариантов), порог теплового предупреждения CPU/GPU/VRAM (Выкл или 75–95 °C с подсветкой и отметкой `!`) и выбор порядка блоков оверлея (`GPU·CPU`, `CPU·GPU`, `RAM·CPU`) с сохранением совместимости старых `profiles.json`.
- Добавлена команда сравнения двух сохранённых CSV-сессий `--compare <a.csv> <b.csv> [out.txt]` с расчётом AVG FPS, 1%/0,1% Low, среднего/максимального времени кадра, статтеров ≥ 25 мс и смен источника.
- Добавлены шаблон pull request (`.github/pull_request_template.md`), конфигурация Dependabot (`.github/dependabot.yml`) и включение их в исходный архив.

# FastestMon 0.12.0 · тестовая сборка

- Опрос загрузки GPU переведён с тяжёлого счётчика PDH `GPU Engine` на лёгкие вызовы WDDM `D3DKMTQueryStatistics` (`D3DKMT_QUERYSTATISTICS_NODE`). Списки процессов VRAM/RAM и обход `Toolhelp32` запрашиваются только при включённых таблицах в активном профиле.
- Фоновый сборщик и открытые драйверы датчиков больше не пересоздаются при кратких переключениях профиля, открытии меню и затемнении экрана; при возобновлении после простоя от 2 с сбрасываются только базовые интервалы без мигания прочерков при `Alt+F7`.
- Переключение между несколькими DXGI swapchain выбирает активную цепочку по окну последних 250 мс с приоритетом текущей `primary_chain` при равенстве вместо накопительного счётчика за всё время работы.
- Добавлены признак теплового троттлинга Intel (`THROT`, бит 0 MSR `0x1b1`), резервное чтение скорости вентиляторов NVIDIA NVML в `%`, фильтрация `csrss` как композитора (`CSRSS · вкл. общие`), строка системного `Commit` в блоке ОЗУ, подсветка строки активной игры в таблицах памяти и выбор целевого монитора в F10 → «Подробнее».
- Добавлены [матрица функций](docs/FEATURE_MATRIX.md) и [политика безопасности](SECURITY.md), обновлены сценарии упаковки и [журнал замеров](docs/RESULTS.md).

# FastestMon 0.11.1 · тестовая сборка

- В F10 → «Общие» появился выбор шрифта. IBM Plex Sans с цифрами одинаковой ширины включён по умолчанию. Можно вернуть Segoe UI.
- Старые события из общей очереди SDK и пересекающиеся интервалы при смене источника исключаются по QPC. Исправлено лишнее ожидание перед резервным захватом.
- Тест в игре сопоставляет интервалы PresentMon и DXGI за один отрезок. Добавлены отдельные замеры времени чтения SDK и потерь в очереди.

- При подготовке выпуска автоматически проверяются отдельная диагностика, состав каталога и SHA-256 четырёх файлов. Ошибки замера выводятся отдельно от проверки упаковки.

- Обновлены быстрый старт, справочник, план 1.0 и инструкции проверки поставки. Результаты по версиям перенесены в [журнал](docs/RESULTS.md).

# FastestMon 0.11.0 · сборка для тестеров

- В настройках виден черновик оверлея с демонстрационными показаниями. Панель группирует процессы с соответствующей памятью. Появились шкалы заполнения, компактные подписи и линейный график времени кадра.
- Улучшено распознавание игр на Unity, Unreal и Godot. В трее доступны правила для недавних приложений.
- Возврат с PresentMon на ETW требует подтверждения повторным пакетом. Ускорена обработка активной консоли. Проверка DirectX теперь контролирует видимый график.
- Диагностика показывает результат, предлагает добровольный повтор с правами при отказе Windows и сохраняет дополнительный замер памяти WDDM.
- При проверке на других ПК особенно важны ноутбуки с двумя адаптерами, Radeon, пробуждение монитора и смена фокуса.

# FastestMon 0.10.0 · предварительная версия

- Автоматический показ в играх, разрешение и запрет для приложений в трее, отдельная страница «Общие».
- Выбор Alt+F8, Page Up или Page Down, автозапуск через пользовательский ярлык, запрос UAC по выбору.
- Вверху панели находятся FPS и график. Датчики сгруппированы по устройствам. DWM с общими поверхностями вынесен за пределы рейтинга VRAM.
- Опрос оборудования начинается при необходимости. При возврате из простоя накопление показаний начинается заново.
- Диагностика показывает доступ ETW, состояние экрана и DXGI PresentCount. Возможна ситуация, когда SDK подключается и не передаёт кадры.

# FastestMon 0.9.2 · предварительная версия

- Добавлены CPU Package Intel, AMD Tctl и средняя мощность процессора через установленный PawnIO. Поддержка AMD экспериментальная.
- В F10 → «Подробнее» доступны состояние PawnIO и переключатель профиля. Диагностика различает отсутствие драйвера, отказ в доступе и частичные показания.
- Установщик предлагает отдельный шаг установки PawnIO с проверкой контрольной суммы. Portable работает без установки драйвера с ограниченным набором показателей.

# FastestMon 0.9.1 · предварительная версия

- В поставку добавлена официальная консоль PresentMon 2.6.1. Службы и драйверы автоматически не устанавливаются.
- Диагностика разделяет обычные интервалы доставки и паузы теста резерва. Отчёт фиксирует обнаружение консоли и SDK, возврат ETW и измерения по фазам.
- Добавлен экспериментальный источник NVIDIA NVML. Нужна проверка на реальных GPU.

# FastestMon 0.9.0 · предварительная версия

- F10 → «Подробнее» позволяет выбрать видеокарту и источник датчиков для профиля. При переключении адаптера устаревшие показания отбрасываются.
- Добавлены телеметрия WDDM и настроенная скорость RAM в МТ/с. На Intel показание частоты видеопамяти берётся из IGCL.
- В отчёт диагностики добавлен раздел wddm по моделям GPU. Опрос датчиков выполняется отдельно от захвата кадров. Исправлены даты файлов в ZIP.

# FastestMon 0.8.1 · предварительная версия

- F10 открывает настройки с дополнительной страницей и кнопкой диагностики.
- Добавлены оценка частот физических ядер, подписи логических процессоров, часы и данные батареи Windows.
- Профили сохраняют независимые параметры RAM и VRAM, высоту и шкалу графика, выбор AVG и Low и порог медленного кадра.

- Добавлена отдельная утилита FastestMon-Diagnostics для проверки счётчиков, телеметрии и захвата кадров на Windows x64. Кнопка «Диагностика» создаёт локальный ZIP с текстовой сводкой и JSON.
- Добавлены план разработки и рекомендации для участников проекта.

# FastestMon 0.8.0

16 декабря 2026 · Windows x64

- В каждом профиле отдельно настраиваются частота обновления цифр FPS и времени кадра и ширина временного окна графика. Для старых профилей сохранены 300 мс и 3 секунды.
- После 500 мс без свежих измерений появляется индикатор паузы. В текстовом отчёте интервалы между пакетами отделены от времени кадра.
- При выключенном дисплее обычный мониторинг приостанавливается. Включённая пользователем запись остаётся активной.
- Опрос SDK замедляется в простое. Заполненные буферы обрабатываются без дополнительного ожидания.
- В режиме без прав администратора служба может отдавать кадры пакетами примерно раз в секунду. Подробные измерения приведены в README.

# FastestMon 0.7.0

16 декабря 2026 · Windows x64

Проверены обновление с 0.6.2 и три переключения ETW → PresentMon → ETW в Megabonk. Подробные замеры приведены в [журнале](docs/RESULTS.md).

- После завершения записи рядом с CSV появляется текстовый отчёт. В трее появилась команда для открытия папки замеров.
- При закрытии игры FastestMon завершает запись, если Windows разрешила отслеживать процесс.
- При повреждении файла настроек приложение предлагает восстановление и сохраняет исходный файл.
- Если консоль PresentMon недоступна или замолчала, приложение пробует совместимую службу через SDK.
- Сборка не подписана. При работе через SDK возможна задержка обновления. Настройка разгона и управление вентиляторами не входят в эту версию.
