# Журнал измерений

## 1.3.0 · 2026-12-20 · Intel Arc B580

Встроенный тест DX11 с повышением прав, 108,30 против контрольных 107,79 FPS. ETW → PresentMon → ETW, интервалы по фазам 433 / 447 / 364, потери ETW 0. Максимальный разрыв доставки внутри источника 151 мс, при переходе 300 мс. PawnIO 34 °C и 43,09 Вт. Обычный запуск на предварительной сборке дал 110,92 против 110,92 FPS без проверки перехода. Генерацию кадров и эксклюзивный полный экран этот тест не проверяет.

## 1.2.0 · 2026-12-18 · Radeon RX 6600

DX11 без повышения прав, 117,05 FPS при контрольных 117,06. ETW → PresentMon → ETW подтверждено, переход 338 мс, потерь ETW нет. PawnIO отсутствует. PDH и WDDM совпали до байта (2 223 349 760). Счётчик одного из процессов DWM/CSRSS выше (2 547 462 144). Версия 1.2.0 выдала предупреждение. После исправления при согласованных показаниях адаптера это отдельное пояснение.

## 1.2.0 · 2026-12-18 · Windows 11 build 26300 / Arc B580

Tested release binaries: `FastestMon.exe` (`SHA-256: 12C555935BF8F0D3BA346B9786EBB497786025418C992075636230F6370472F9`) and `FastestMon-Diagnostics.exe` (`SHA-256: DD1DAF99B52E281513CA848D12A0D4DB2951C5F1C698134BA3ED954A92321601`).

- `186` Rust tests passed (`124` main + `62` diagnostics; `1` hardware-dependent test skipped) and `cargo clippy --all-targets -- -D warnings` passed.
- UI fixture (`Test-Panel.ps1 -LocalBuild -WithMenu`, two consecutive runs): per-profile sensor and latency switches, width/colors, all 6 GPU/CPU/RAM section orders, 4-step font cycle, hardware alert settings, `Alt+F7`, backup recovery under Windows read-share lock, native tray menu, and `1001` recorded CSV intervals passed.
- The SDK query shares raw Present, frame type, and optional latency data when it is the active fallback. Synthetic tests cover query offsets, ownership transitions, stale latency, sustained alert hysteresis, and older CSV files.
- Elevated DX11 verification after OS reboot (`Test-Dxgi.ps1 -Elevated -VerifySwitch`, 15 s): measured `116.44 FPS` (`8.588 ms`, `1718` intervals) against `116.47 FPS` (`2097` presents) reference. `DXGI ETW -> PresentMon -> DXGI ETW` passed (`switch_counts=[333, 773, 588]`, `batches=[26, 71, 43]`, `empty_graph=0`, `max_gap_ms=345`, `gaps_500ms=0`, `within_50us=797/797`, `p95_frame_error_us=2.90`, `EventsLost=0`, `rejected_overlap=3`, `DXGI ETW` age `p50/p95 = 7.50 / 73.17 ms`, `PresentMon` `p50/p95 = 109.99 / 171.71 ms`, `pawnio=ok`).
- Standard-user DX11 verification after OS reboot (`Test-Dxgi.ps1`, SDK fallback, `etw_error=5`): `117.22 FPS` vs `117.14 FPS` reference (`696` intervals, `8.531 ms`, `sdk_ready=true`, `p50/p95 = 96.42 / 172.94 ms`), with known PresentMon service buffering stalls (`max_gap_ms=1023`, `gaps_500ms=3`, `sdk_max_gap_ms=992`).
- Standalone non-elevated diagnostics (`Test-Diagnostics.ps1 -Standalone`, 12 s): `displays`, `gpu_sensors` (`igcl=loaded`), `vram_memory`, `overhead`, and the `4.52 s` GPU/CPU `load_test` (`gpu_load_peak=24.89%`, `3000 MHz` core / `2406.25 MHz` VRAM, `42.58 W`, `33.0 °C`, fans `[1655, 1589, 1545] RPM`, `cpu_load_peak=20.52%`) passed; `cpu_sensors` and `switch` skipped (`needs_admin`); `fps` / overall reported `delivery_gap` (`116.77` vs `116.71` probe, `1358` intervals, `max_batch_gap_ms=1007`, `sdk_max_gap_ms=2396`).
- Live elevated gameplay in **Megabonk** (`Test-Game.ps1 -ProcessName Megabonk -Cycles 2 -Backup Auto`, 30 s): `4868` intervals, `165.61 FPS` (`6.038 ms`), `empty_graph=0`, `EventsLost=0`, `rejected_overlap=0`, `gaps_500ms=0`, `max_gap_ms=331`, `result=OK`. Both `DXGI ETW -> PresentMon -> DXGI ETW` cycles passed (`1229/1229` within `50 us`, `p95=3.00 us`, `178.502 FPS`; `991/991` within `50 us`, `p95=3.60 us`, `147.898 FPS`; `switch_counts=[514, 1203, 848, 529, 984, 757]`, transitions `327–331 ms` forward and `49–51 ms` back, `DXGI ETW` age `p50/p95 = 9.75 / 70.81 ms`, `pawnio=ok` `CPU 37–63 °C / 68.0–77.8 W`, `Arc B580` `54–56 °C / 90.2–101.2 W`).
- Live non-elevated **Megabonk** SDK latency check (`--smoke --seconds 8`, `display_latency=true`, `input_latency=true`): `1441` intervals, `181.23 FPS` (`5.518 ms`), `max_gap_ms=142`, `gaps_500ms=0`, `sdk_max_gap_ms=64`, `result=OK`; across `68` batches, PresentMon SDK reported `display_latency` `10.67–12.42 ms` (median `11.61 ms`) and `input_latency` `8.11–12.25 ms` (median `11.48 ms`).
- Pre-reboot zero-frame runs (`EventsLost=16489–24545` and service trace session collision `0xC0000035`) were caused by wedged Windows kernel ETW sessions cleared by the reboot. External multi-vendor (`NVIDIA` / `AMD`) latency verification remains open.


## 1.1.1 · 2026-12-18 · Arc B580

- Final Windows x64 binary, DX11 probe without elevation. 115.83 FPS against 115.86 reference, maximum gap 126 ms. Earlier SDK delivery stalls remain a known risk.
- Development build, The Last of Us Part I, Arc B580. Tagged Intel XeFG samples included 110.03 displayed / 55.01 application FPS. AFMF and Reflex inference have synthetic coverage only. No universal detection claim.
- Metro 2033 Redux recorded intervals but the external overlay was not visible over fullscreen gameplay. The window visibility flag alone is insufficient.


DX11 probe, Windows x64. Elevated DXGI ETW → PresentMon → DXGI ETW confirmed. Measured 115.80 FPS against 115.83 reference, maximum transition gap 324 ms, normal gap 151 ms. Compositor accounting warning remains. Standard user SDK only, 116.86 vs 116.88 FPS, maximum gap 1057 ms and p95 event age 1129 ms. Delivery check failed. Probe budget 11.08 GiB for 11.83 GiB dedicated capacity. This initial run used the DX11 probe. Intel driver limit read passed, writes untested.


Результаты относятся к указанным сборкам и стендам. Синтетический тест не доказывает совместимость с игрой. [Методика](DEVELOPMENT.md) · [План проверок](ROADMAP.md)

## Проверка поставки 0.11.0 · 17 декабря 2026

С GitHub скачаны четыре файла [v0.11.0](https://github.com/Ruventium/FastestMon/releases/tag/v0.11.0). SHA-256 совпали с опубликованным списком. Из source.zip в отдельном каталоге собраны release с bundle-presentmon и тесты Windows x64 GNU. Пройдено 53 теста основного EXE и 31 диагностического. Общие модули тестируются в обоих. Побайтовое совпадение пересборки с опубликованным EXE не проверялось.

## Повтор диагностики 0.11.0 · 17 декабря 2026

Отдельный EXE, экран включён. Прямой ETW вернул ошибку 5. PresentMon SDK передал 1 088 интервалов, 93,16 FPS при контрольных 117,03 FPS. Максимальная пауза доставки 2 065 мс, возраст события p95 около 1 058 мс. Результат `fps_mismatch`. Переключение не проверено из-за отсутствия первичного потока (`no_primary`). ZIP сформирован успешно. Требуется повтор с доступным ETW в тех же условиях.

При повторе без повышения прав SDK передал 1 241 интервал, 104,02 FPS при контрольных 116,63 FPS. Максимальная пауза 1 056 мс. Результат `delivery_gap`, первичный поток снова недоступен.

## Измерения по версиям

### FastestMon 1.0.0

17 декабря 2026 года на Windows 11 x64 (`Intel Arc B580`) выполнены живые проверки в запущенной игре **Megabonk** на сборке `main` (`0801c5c`):

- **Живой тест переключения (`Test-Game.ps1 -ProcessName Megabonk -Cycles 2 -Backup Auto`, 30 с с повышением прав):** `result=OK`, `6 242` интервала, средний FPS `212,61` (`4,703 мс`), `renders=456`, `samples=29`. Оба цикла `DXGI ETW -> PresentMon Console -> DXGI ETW` пройдены: цикл 1 `1 385 / 1 385` в пределах `50 мкс` (`205,709 == 205,709 FPS`, `p95_frame_error=2,90 мкс`), цикл 2 `1 481 / 1 481` в пределах `50 мкс` (`220,466 == 220,466 FPS`, `p95_frame_error=2,90 мкс`), `switch_counts=[595, 1368, 1141, 756, 1462, 884]`, `batches=[26, 74, 45, 28, 70, 46]`, `empty_graph=0`, `rejected_overlap=0`, `gaps_500ms=0`, `max_gap_ms=341`, время переключений `340 / 341 мс` (`ETW -> PresentMon`) и `98 / 99 мс` (`PresentMon -> ETW`), `pawnio=ok` (`39–55 °C`, `76,6–88,6 Вт`).
- **Сравнительный прогон Console + SDK (`Test-Game.ps1 -ProcessName Megabonk -Cycles 2 -Backup Both`, 60 с с повышением прав):** все `4/4` циклов прошли по точности (`1 321/1 321` `193,277 FPS`, `1 321/1 321` `194,136 FPS`, `1 464/1 464` `214,407 FPS`, `1 561/1 561` `229,364 FPS`, ошибка `p95` `0,30–3,00 мкс`, `empty_graph=0`, `switch_counts >= 556`, переключения `59–344 мс`). На `PresentMon Console` задержек `>= 500 мс` не было; в принудительных фазах `PresentMon SDK` зафиксированы 3 системные буферизации службы `PresentMon Service` (`997 / 1 016 / 1 100 мс`, `sdk_max_gap_ms=965` при `sdk_max_call_us=247` и `0` потерянных кадров).
- **Ресурсы в фоне при запущенной Megabonk (10 с, изолированная копия с `portable.flag`):** `0%` CPU, `19 МиБ` рабочий набор (`2,72 МиБ` private), `10` потоков, `243` дескриптора, `15` GDI-объектов и `5` User-объектов.

### FastestMon 0.17.0

17 декабря 2026 года на Windows 11 x64 (`Intel Arc B580`) выполнены модульные, интерфейсные и UAC-проверки сборки `FastestMon.exe` (`SHA-256: EC53EB38743556EEDE52A91CFD04E5667F6F5E863ED14B4D24A14660E0040D11`) и `FastestMon-Diagnostics.exe` (`SHA-256: 2660D8521E1A90A96109B87F99A643758D5E70A44382DD0B8708EDC59322D32A`):

- **Тесты и линтер:** `cargo fmt --all -- --check`, `cargo test --locked --features bundle-presentmon` (91 тест основного EXE и 52 теста диагностики = 143 теста пройдены) и `cargo clippy --locked --features bundle-presentmon --all-targets -- -D warnings`.
- **DirectX 11 с повышением прав (`Test-Dxgi.ps1 -Elevated -VerifySwitch`, 15 с):** контрольный FPS `116,96` (`2 106` кадров), монитор `116,97 FPS` (`8,549 мс`, `1 697` интервалов). Переключение `ETW -> PresentMon -> ETW` пройдено (`switch_counts=[329, 784, 560]`, `batches=[25, 63, 43]`, `empty_graph=0`, `max_gap_ms=329`, `within_50us=808/808`, ошибка `p95=3,10 мкс`, `console_launches=1`, `result=OK`).
- **Датчики CPU через PawnIO (`Test-Cpu.ps1`, 19 замеров):** `pawnio=ok` (со 2-го такта); без нагрузки `36–46 °C` (`58,5–89,6 Вт`, `4,3–15,0%`), под 4-поточной нагрузкой `43–57 °C` (`74,7–86,9 Вт`, `19,8–24,9%`), после нагрузки `39–55 °C` (`62,3–82,0 Вт`, `7,0–17,4%`, `result=OK`).

### FastestMon 0.16.0

17 декабря 2026 года на Windows 11 x64 (`Intel Arc B580`) выполнены модульные и UAC-проверки сборки `FastestMon.exe` (`SHA-256: FE8BAC6305BA44E2B63869F36C9E8FAA904C7631B31F9B14864DC94DAEDFC7D3`) и `FastestMon-Diagnostics.exe` (`SHA-256: FF990702888FFAF3EC59B134BD056538EBF7604255F471F51A285706345EEBF0`):

- **Тесты и линтер:** `cargo fmt --all -- --check`, `cargo test --locked --features bundle-presentmon` (70 тестов основного EXE и 40 тестов диагностики = 110 тестов пройдены) и `cargo clippy --locked --features bundle-presentmon --all-targets -- -D warnings`.
- **DirectX 11 с повышением прав (`Test-Dxgi.ps1 -Elevated -VerifySwitch`, 15 с):** контрольный FPS `117,11` (`2 109` кадров), монитор `117,08 FPS` (`8,541 мс`, `1 721` интервал). Переключение `ETW -> PresentMon -> ETW` пройдено (`switch_counts=[335, 777, 592]`, `batches=[26, 66, 45]`, `empty_graph=0`, `max_gap_ms=329`, `within_50us=794/794`, ошибка `p95=3,50 мкс`, `result=OK`).
- **Датчики CPU через PawnIO (`Test-Cpu.ps1`, 19 замеров):** `pawnio=ok` (со 2-го такта); без нагрузки `34–41 °C` (`49,7–70,0 Вт`, `1,5–8,1%`), под 4-поточной нагрузкой `38–45 °C` (`61,2–80,3 Вт`, `8,3–21,6%`), после нагрузки `33–44 °C` (`52,6–62,9 Вт`, `3,3–11,6%`, `result=OK`).
- **Фаза нагрузки в диагностике (`--load 4`, на коде `05bc25a` без UAC на `Arc B580`):** `5` сэмплов за `4,55 с`, `gpu_load_peak=27,49%`, `gpu_mhz_peak=3 000 МГц`, `vram_mhz_peak=2 406,25 МГц`, `gpu_w_peak=42,2 Вт`, `gpu_c_peak=34,0 °C`, вентиляторы `[1649, 1583, 1550] об/мин`, `cpu_load_peak=18,85%`, `[OK] Тест под нагрузкой (4 с)`.

### FastestMon 0.15.0

17 декабря 2026 года на Windows 11 x64 (`Intel Arc B580`) выполнены модульные, диагностические и UAC-проверки сборки `FastestMon.exe` (`SHA-256: 93FDA54A8495BD8AB4395194BFFE6A89687A682755168C3432ACA4AFF626B902`) и `FastestMon-Diagnostics.exe` (`SHA-256: 05B5175B5C1523DCB9B2C38A6AD92B7EDAE5A58FA0076E363D03F23776551F25`):

- **Тесты и линтер:** `cargo fmt --all -- --check`, `cargo test --locked --features bundle-presentmon` (70 тестов основного EXE и 40 тестов диагностики = 110 тестов пройдены) и `cargo clippy --locked --features bundle-presentmon --all-targets -- -D warnings`.
- **DirectX 11 с повышением прав (`Test-Dxgi.ps1 -Elevated -VerifySwitch`, 15 с):** контрольный FPS `116,57` (`2 099` кадров), монитор `116,66 FPS` (`8,572 мс`, `1 717` интервалов). Переключение `ETW -> PresentMon -> ETW` пройдено (`switch_counts=[333, 786, 596]`, `batches=[23, 75, 45]`, `empty_graph=0`, `max_gap_ms=329`, `within_50us=788/788`, ошибка `p95=3,20 мкс`, `result=OK`).
- **Датчики CPU через PawnIO (`Test-Cpu.ps1`, 19 замеров):** `pawnio=ok` (со 2-го такта); без нагрузки `34–42 °C` (`49,3–61,0 Вт`, `3,2–11,5%`), под 4-поточной нагрузкой `42–51 °C` (`63,1–78,1 Вт`, `14,5–21,5%`), после нагрузки `38–42 °C` (`47,2–60,3 Вт`, `2,4–11,6%`, `result=OK`).
- **Автодиагностика (`Test-Diagnostics.ps1 -Standalone`, 12 с, без UAC):** `116,78 FPS` против контрольных `116,75 FPS`; зафиксированы 2 монитора (`3840×2160 @ 150%` и `2880×1800 @ 150%`, `overlay_fit=true`), `remote_session=false`, `portable=true`, `backends={igcl:loaded, nvml:not_probed}`, `sample_count=6`, `sample_ms_max=47`, автоматические вердикты в `checks`, `summary.txt` и UI.
- **Сторонний стенд AMD Ryzen 7 PRO 3700 (8C/16T) + AMD Radeon RX 6700 XT (`v0.15.0`, Windows 10 22H2 `19045`, `1920×1080 @ 100%`, запуск от администратора с установленным PawnIO и без службы PresentMon):** автопроверка `7/7 [OK]` (`overall=pass`). Переключение `DXGI ETW -> PresentMon -> DXGI ETW` подтверждено (`74,89` против контрольных `74,89 FPS`, `phase_intervals=[292, 311, 274]`, `rejected_overlap=0`, внутри источника `152 мс`, переход `342 мс`, возраст события `p50/p95` `10,07 / 93,11 мс`, `mean_frame_ms=13,35 мс`). Впервые на реальном AMD подтверждён `PawnIO` (`pawnio=ok`, `amd_tctl=true`): `CPU Tctl 50,4 °C` (`50,375`), `Package Power 46,4 Вт`, загрузка CPU `8,6%`, частоты 8 ядер `3 771–4 247 МГц`, `effective_mhz=366,4`. Телеметрия GPU `RX 6700 XT` (`WDDM`/`D3DKMT`): `34,0 °C`, `1 702 об/мин`, `962 мВ`, `gpu_load=2,22%` (`gpu_load_peak=2,79%`), `power_percent=0,7%`, `VRAM PDH == WDDM = 2 494 791 680` байт (`2,323 ГиБ`), композиторы `DWM`/`CSRSS` `above_adapter_total=false`, `RAM 3000 МТ/с`, `sample_ms_max=41 мс`, нагрузка диагностики `0,225%` CPU и `19,24 МиБ` рабочий набор (`overlay_fit=true`).
- **Сторонний стенд AMD Ryzen 5 7500F (6C/12T, DDR5 6000 MT/s) + NVIDIA GeForce RTX 3060 (драйвер `32.0.16.2124`, `v0.15.0`, Windows 11 `26H2 26300`, 2 монитора `1920×1080 @ 100%`, запуск от администратора с установленным PawnIO и без службы PresentMon):** автопроверка `7/7 [OK]` (`overall=pass`, оба экрана `overlay_fit=true`). Переключение `DXGI ETW -> PresentMon -> DXGI ETW` подтверждено (`119,42` против контрольных `119,41 FPS`, `1 401` интервал, `8,37 мс`, `phase_intervals=[455, 498, 448]`, `rejected_overlap=0`, внутри источника `151 мс`, переход `312 мс`, возраст события `p50/p95` `6,54 / 75,98 мс`). Впервые на реальной видеокарте NVIDIA подтверждён `NVML` (`backends.nvml=loaded`, `source=NVML`): `51,0 °C` (WDDM `51,4 °C`), `18,8 Вт` (WDDM `11,5%`), `210 / 405 МГц`, `fans_rpm=[0, 0]`, загрузка `gpu_load=3,22%` (`D3DKMT`), `VRAM PDH = 1 399 541 760` Б (`1,303 ГиБ`) против `WDDM = 1 399 279 616` Б (`1,303 ГиБ`, расхождение `0,02%`), композиторы `above_adapter_total=false`. Также подтверждён `AMD Zen 4 PawnIO` (`pawnio=ok`, `amd_tctl=true`): `CPU Tctl 50,1 °C`, `38,0 Вт`, 6 ядер `3 534–4 854 МГц`, `sample_ms_max=76 мс`, нагрузка диагностики `0,298%` CPU и `44,13 МиБ` рабочий набор.

### FastestMon 0.14.0

17 декабря 2026 года на Windows 11 x64 (`Intel Arc B580`) выполнены модульные и UAC-проверки сборки `FastestMon.exe` (`SHA-256: 42B62A06D0425A31FFC5BA60318D11FA3F7F49DA7D3F55E8FBBE8DC591F839CB`):

- **Тесты и линтер:** `cargo fmt --all -- --check`, `cargo test --locked --features bundle-presentmon` (68 тестов основного EXE и 38 тестов диагностики = 106 тестов пройдены) и `cargo clippy --locked --features bundle-presentmon --all-targets -- -D warnings`.
- **Новые покрытия:** проверены `frame_view` без Win32-зависимостей, привязка профиля к приложению и откат (`Config::profile_for` / `cycle_for`), а также матрица 5 разрешений (`1280×720`–`3840×2160`) × 4 масштабов DPI (`100–200%`) для всех макетов.
- **DirectX 11 с повышением прав (`Test-Dxgi.ps1 -Elevated -VerifySwitch`, 15 с):** контрольный FPS `116,61` (`2 100` кадров), монитор `116,59 FPS` (`8,577 мс`, `1 680` интервалов). Переключение `ETW -> PresentMon -> ETW` пройдено (`switch_counts=[322, 773, 578]`, `batches=[25, 64, 46]`, `empty_graph=0`, `max_gap_ms=328`, `within_50us=780/780`, ошибка `p95=2,80 мкс`, `result=OK`).
- **Датчики CPU через PawnIO (`Test-Cpu.ps1`, 19 замеров):** `pawnio=ok`; без нагрузки `42–48 °C` (`70,2–74,9 Вт`, `12,9–22,2%`), под нагрузкой `46–61 °C` (`76,4–85,0 Вт`, `21,2–32,3%`), после нагрузки `44–51 °C` (`68,7–78,3 Вт`, `result=OK`).

### FastestMon 0.13.0

17 декабря 2026 года на Windows 11 x64 (`Intel Arc B580`) выполнены модульные, CLI-, сборочные и UAC-проверки сборки `FastestMon.exe` (`SHA-256: F257E8AF0C87924B0567A994D2844C2FCCA29B390D707189834A479A48F78A11`):

- **Тесты и линтер:** `cargo fmt --all -- --check`, `cargo test --locked --features bundle-presentmon` (66 тестов основного EXE и 38 тестов диагностики = 104 теста пройдены) и `cargo clippy --locked --features bundle-presentmon --all-targets -- -D warnings`.
- **Чистая пересборка `source.zip`:** распаковка `FastestMon-0.13.0-source.zip` в отдельный пустой каталог и запуск `cargo test --locked` (65 + 37 = 102 теста без встроенной консоли PresentMon) + `cargo build --locked --release` (26,90 с).
- **Сравнение CSV `--compare`:** прогон `FastestMon.exe --compare` на синтетической паре по 1 000 интервалов (`99,70 -> 124,73 FPS`, `1% Low 76,92 -> 103,09`, `0,1% Low 25,00 -> 40,00`, среднее `10,030 -> 8,017 мс`).
- **Отрисовка интерфейса:** проверка PNG-превью профилей и расширенного раздела «Общие» с переключателями акцента, порога °C и порядка блоков без перекрытий.
- **DirectX 11 с повышением прав (`Test-Dxgi.ps1 -Elevated -VerifySwitch`, 15 с):** контрольный FPS `116,66` (`2 100` кадров), монитор `116,71 FPS` (`8,568 мс`, `1 710` интервалов). Переключение `ETW -> PresentMon -> ETW` пройдено (`switch_counts=[336, 778, 586]`, `batches=[25, 64, 45]`, `empty_graph=0`, `max_gap_ms=344`, `within_50us=788/788`, ошибка `p95=1,70 мкс`, `result=OK`).
- **Датчики CPU через PawnIO (`Test-Cpu.ps1`, 19 замеров):** `pawnio=ok`; без нагрузки `39–45 °C` (`66,7–68,6 Вт`, загрузка `11,4–16,9%`), под 4-поточной нагрузкой `46–56 °C` (`70,8–82,8 Вт`, загрузка `22,5–29,5%`), после нагрузки `40–46 °C` (`70,5–73,8 Вт`, `result=OK`).
- **Игра Megabonk с повышением прав (`Test-Game.ps1 -Cycles 3 -Backup Both`, 90 с):** все 6 циклов прошли сравнение с DXGI (`6 653 / 6 653` интервалов в допуске `50 мкс`, ошибка `p95` `0,40–2,90 мкс`, `backup_fps == dxgi_fps` до `0,001 FPS` при `153,075–172,027 FPS`, `empty_graph=0`, `14 261` интервал, `161,56 FPS`). Циклы 1–3 (`PresentMon Console`: переход `342–344 мс`, возврат `51–105 мс`) без пауз `>= 500 мс`. В циклах 4–6 (`PresentMon SDK`: переход `296–389 мс`, возврат `109–111 мс`) зафиксированы три паузы доставки службы PresentMon по одному разу на фазу (`544`, `551` и `671 мс` с последующей пачкой из `95–114` кадров; итог скрипта `gaps_500ms=3`, `ETW / PresentMon / ETW verification failed`).
- **Сторонний стенд AMD Radeon RX 6700 XT + Ryzen 7 PRO 3700 (Windows 10 22H2 `19045`, `1920×1080`, обычный запуск без UAC и без службы PresentMon):** `FastestMon-Diagnostics` подтвердил `DXGI ETW -> PresentMon -> DXGI ETW` без повышения прав (`73,48` против контрольных `73,52 FPS`, `phase_intervals=[284, 304, 274]`, `rejected_overlap=2`, внутри источника `102 мс`, переход `341 мс`, возраст события `p50/p95` `10,15 / 97,39 мс`, `status=ok`). Телеметрия WDDM и D3DKMT показала `35,0 °C`, `1 703 об/мин`, `962 мВ`, `136 МГц` (ядро), `158 МГц` (память), мощность `0,9%`, загрузку `gpu_load=4,77%`; `VRAM PDH` и `wddm_resident_non_aperture_bytes` совпали точно (`2 811 179 008` байт / `2,618 ГиБ`), композиторы `DWM`/`CSRSS` разделены (`above_adapter_total=false`), RAM `3000 МТ/с`, `commit_rows=111`, нагрузка диагностики `0,225%` CPU и `19,32 МиБ` рабочий набор (`pawnio=missing`).

### FastestMon 0.12.0

17 декабря 2026 года на Windows 11 x64 (`Intel Arc B580`, обычная учётная запись с работающей службой PresentMon без повышения прав) проведены парные замеры `0.11.1` и `0.12.0` (`--smoke` 8 с с включёнными таблицами процессов), а также контрольные прогоны `Test-Dxgi.ps1` и `Test-Diagnostics.ps1 -Standalone`.

#### Производительность сбора данных (`--smoke` 8 с, таблица процессов включена)

| Метрика | 0.11.1 (до) | 0.12.0 (после) | Примечание |
|---|---:|---:|---|
| Загрузка GPU (`Get-Counter '\GPU Engine(*)'`) | 840 экз. / 3 745 мс | Заменено на WDDM `D3DKMT` | Счётчик PDH GPU Engine полностью исключён |
| Рабочий набор (`WorkingSet64`), МБ | 25,89–26,23 | 25,14–25,38 | При отключённых таблицах процессы PDH/Toolhelp32 не опрашиваются |
| Время CPU за 4 с окна (`t+1,5s → t+5,5s`) | +0,391 с | +0,313 с | Прогон `--smoke` со включёнными таблицами процессов и рендером |
| Шаг опроса `cpu_sample_ms`, мс | 1 011–1 106 | 1 008–1 067 | На Arc B580 `gpu_busy` через WDDM node 91,59–92,48% с 1-го такта (373 мс) |

#### DirectX 11 и диагностика без повышения прав (`etw_error=Some(5)`, PresentMon SDK)

| Проверка | Контрольный FPS | Измеренный FPS | Интервалы | Макс. пауза окна, мс | Макс. пауза SDK, мс | Итог |
|---|---:|---:|---:|---:|---:|---|
| `Test-Dxgi.ps1` Sync=1 | 116,76 | 116,81 | 799 | 141 | 62 | `OK` (`gaps_500ms=0`) |
| `Test-Dxgi.ps1` Sync=4 | 58,12 | 60,50 | 412 | 138 | 62 | `OK` (`gaps_500ms=0`) |
| Диагностика (`-Standalone`, 12 с) | 115,6 | 115,62 | 1 382 | 101 | 63 | `ok` |

- Возраст события при чтении SDK `p50`/`p95`: 77,33 / 98,02 мс (Sync=1), 137,88 / 162,68 мс (Sync=4) и 70,71 / 88,88 мс (диагностика), `sdk_max_call_us` 84–113 мкс, `sdk_queue_drops=0`. Переключение источников на данном запуске не проверялось (`switch_status=no_primary` из-за `etw_error=5`).
- Проверки проведены на одной машине с Intel Arc B580; замеры NVIDIA/AMD и игровые циклы с UAC для `0.12.0` требуют отдельного запуска владельцем.

### FastestMon 0.11.1

17 декабря 2026 года на Windows x64 и Intel Arc B580 проведены контрольные замеры тестовой сборки (`FastestMon.exe`, `FastestMon-Diagnostics.exe`).

#### Игра Megabonk (6 циклов с повышением прав)

Прогон 90 с по `./scripts/Test-Game.ps1 -ProcessName Megabonk -Cycles 3 -Backup Both` с правами администратора (игровая сцена без боя; для проверки резерва приём собственного ETW внутри FastestMon временно отключается на 3–10 с каждого 15-секундного цикла, при этом отдельный поток DXGI сохраняется для сверки парных интервалов). Служба Windows не останавливалась.

| Резерв | Переход на резерв, мс | Возврат к ETW, мс | Совпало с DXGI в допуске 50 мкс |
|---|---:|---:|---:|
| PresentMon Console | 295, 342, 326 | 51, 58, 104 | 2 989 / 2 989 |
| PresentMon SDK | 292, 281, 281 | 113, 113, 111 | 2 958 / 2 958 |

- Пройдено 12 переходов, 828 пакетов, 1 101 отрисовка, 12 814 интервалов (`144,89 FPS`, `6,902 мс`). График обновлялся во всех 18 фазах, `empty_graph=0`, `gaps_500ms=0`, `max_gap_ms=342`, `result=OK`.
- Максимум между соседними пакетами внутри одного источника: 186 мс (DXGI), 142 мс (Console) и 125 мс (SDK).
- Средний FPS резерва совпал с DXGI во всех шести окнах до 0,001 FPS; у 5 947 пар p95 ошибки длительности ≤ 0,70 мкс (побитового совпадения меток нет).
- p95 возраста последнего события при чтении: 70,43 мс (DXGI), 152,58 мс (Console) и 89,96 мс (SDK). Это характеристика доставки, не задержка ввода и не замер границ переключения.
- Результаты относятся к одной системе с Intel Arc B580 с правами администратора и не заменяют проверку боя, AMD и NVIDIA.

#### DirectX 11 без повышения прав (активный экран, без нагрузки игры)

В трёх последовательных запусках `Test-Diagnostics.ps1 -Standalone` и двух запусках `Test-Dxgi.ps1` (SyncInterval 1 и 4) при ошибке прямого ETW `5` оба инструмента подключались к установленной службе через PresentMon SDK (`sdk_flush_rc=0`, `sdk_prestart=0`, `sdk_queue_drops=0`).

| Проверка | Контрольный FPS | Измеренный FPS | Интервалы | Макс. пауза окна, мс | Макс. пауза SDK, мс | Итог |
|---|---:|---:|---:|---:|---:|---|
| Диагностика #1 (12 с) | 116,82 | 116,85 | 1 397 | 1 007 | 993 | `delivery_gap` |
| Диагностика #2 (12 с) | 116,78 | 116,81 | 1 398 | 1 005 | 997 | `delivery_gap` |
| Диагностика #3 (12 с) | 116,85 | 116,88 | 1 398 | 1 006 | 996 | `delivery_gap` |
| `Test-Dxgi.ps1` Sync=1 | 116,78 | 116,86 | 737 | 1 041 | 1 026 | `OK` (`gaps_500ms=3`) |
| `Test-Dxgi.ps1` Sync=4 | 60,35 | 60,49 | 410 | 935 | 996 | `OK` (`gaps_500ms=2`) |

- В диагностике `p50`/`p95` возраста последнего события составили 69,4–71,7 мс и 85,9–91,5 мс (`1 402–1 403` вызова Present), в `Test-Dxgi.ps1` — 82,6 / 176,0 мс (Sync=1) и 142,9 / 171,2 мс (Sync=4). Переключение источников не проверялось (`switch_status=no_primary` из-за `etw_error=5`).
- Расхождение FPS из 0.11.0 устранено: средний FPS совпал с контролем в пределах 0,03–0,23 %. Сами вызовы `pmConsumeFrames` завершались за `118–217 мкс` при нулевых потерях очереди, однако со стороны службы PresentMon на лёгком окне DX11 без прав администратора сохраняются периодические паузы около 1 с между непустыми ответами (`sdk_max_gap_ms` 993–1 026 мс).

### FastestMon 0.11.0

17 декабря 2026 года на Intel Arc B580 проверены два пути захвата при активном экране.

| Проверка | Контрольный FPS | Измеренный FPS | Среднее время кадра |
|---|---:|---:|---:|
| Диагностика, PresentMon SDK без повышения | 115,72 | 115,74 | 8,64 мс |
| DirectX 11, видимая панель ETW → PresentMon → ETW | 116,23 | 116,26 | 8,60 мс |

Во втором тесте получено 1 705 интервалов. Видимая панель обновилась со свежими данными ожидаемого источника 25, 65 и 42 раза по фазам. Пустых графиков после начала измерений не было. Между последним пакетом ETW и первым пакетом PresentMon прошло 342 мс, при возврате 138 мс. Внутри одного источника максимум составил 185 мс. Смена источника не гарантирует захват каждого игрового кадра. При активном резерве для возврата требуется повторная порция ETW через 40–169 мс. Одиночный запоздалый пакет не заменяет работающий резерв. Период запроса сброса буферов активной консоли PresentMon сокращён до 50 мс после запуска.

Одна пара контрольных показаний видеопамяти составила 2 814 660 608 байт по PDH и столько же по D3DKMTQueryStatistics. Поле hardware.wddm_resident_non_aperture_bytes отражает сумму резидентных байтов сегментов без апертуры всего логического адаптера. На встроенных и связанных адаптерах смысл метрик может отличаться. Значения могут меняться между замерами. Этот показатель не определяет частное владение памятью DWM.

### FastestMon 0.10.0

При сравнении с Get-Counter в Windows на Intel Arc B580 монитор и системные счётчики вернули одинаковые значения. На адаптере было занято 2 890 215 424 байта, а процессу DWM приписано 4 324 073 472 байта выделенной и 4 128 768 байт системной памяти. Превышение у одного процесса нельзя объяснить одним лишь повторным учётом при сложении разных процессов. Такое показание помечается как недостоверное. Microsoft описывает [известную проблему счётчиков процессов в Windows 10](https://learn.microsoft.com/en-us/troubleshoot/windows-client/performance/gpu-process-memory-counters-report-wrong-value). Причину именно этого расхождения на Windows 11 ещё нужно проверить трассировкой WPR и WPA.

В диагностике сравнивайте интервал поступления пакетов с другими пакетами. Надпись «Нет пакета» появляется после 500 мс ожидания. График отражает интервалы кадров, а строка ≥ 25 мс показывает количество медленных кадров из общего числа. При выборе порога в настройках число меняется.

На контрольном окне DXGI в сеансе с приглушённым экраном 0.9.2 и 0.10.0 подключились к SDK, но обе получили ноль интервалов при ошибке доступа ETW 5. Генератор выполнил 1 863 успешных Present, DXGI_FRAME_STATISTICS.PresentCount остался нулевым. Причина отсутствия данных SDK не установлена. Тест требует повтора при активном экране. Массив hardware.desktop_compositors содержит отдельные значения Dedicated Usage и Shared Usage без имён и PID. Поля frames.display.state, off_seen и dxgi_present_count теперь помогают отличать такие сеансы. Недоступная статистика DXGI сохраняется как null. Контрольный FPS генератора не подставляется в измерения монитора.

### FastestMon 0.9.2

Локальная проверка на Intel Family 6 Model 183 с PawnIO 2.2.0. Вызов `pwsh -File scripts/Test-Cpu.ps1` открывает один запрос UAC для собранного FastestMon, собирает 19 секунд данных и на шесть секунд запускает нагрузку на четыре потока. Показаны медианы парных замеров по времени их завершения. Первый замер без мощности исключён.

| Фаза | Парных замеров | CPU Package | Мощность | Загрузка |
|---|---:|---:|---:|---:|
| До нагрузки | 5 | 33 °C | 49,0 Вт | 7,7% |
| Нагрузка | 6 | 44 °C | 62,1 Вт | 17,3% |
| После | 7 | 42 °C | 52,6 Вт | 7,4% |

Проверена реакция датчиков на изменение нагрузки. Сравнения с независимым измерителем не проводилось. Без повышения прав на этой машине получен access_denied. Для AMD требуется отдельная проверка.

### FastestMon 0.9.1

Контрольный прогон на Direct3D 11 с повышенными правами и встроенной консолью Intel показал 116,34 FPS у генератора и монитора. Получены 325, 764 и 600 интервалов на трёх фазах ETW → PresentMon → ETW. Максимальный перерыв 438 мс. График не опустел. Наличие консоли не гарантирует такие же результаты в каждой игре.

### FastestMon 0.9.0

На стенде Intel Arc B580 оба источника показали 31 °C и 3000 МГц. WDDM сообщил частоту видеопамяти 2070,13 МГц, IGCL — 2406,25 МГц. Для RAM прошивка и Win32_PhysicalMemory сообщили 3600 МТ/с. В двух проверках Direct3D 11 через PresentMon SDK без повышения прав максимальный промежуток между пакетами составил 101 мс. Опрос датчиков в диагностике вынесен в отдельный поток.

### FastestMon 0.8.1

В локальной проверке Direct3D 11 с повышенными правами контрольное окно выполнило 115,72 успешного Present в секунду. Монитор получил 115,74 FPS и 8,64 мс на интервал. На этапах ETW → PresentMon → ETW зафиксированы 335, 754 и 595 интервалов. Максимальная пауза между пакетами 326 мс, опустошений графика 0. Один запуск не гарантирует таких же результатов на другом оборудовании.

Для проверки диагностического ZIP после сборки запустите в PowerShell 7 отдельными процессами `pwsh -File scripts/Test-Diagnostics.ps1` и `pwsh -File scripts/Test-Diagnostics.ps1 -Standalone`. Требуется интерактивный рабочий стол с DirectX 11.

### FastestMon 0.8.0

16 декабря 2026 года в Megabonk на Intel Arc B580 без повышения прав при выключенном дисплее не поступило ни одного интервала за 5 секунд. Windows сообщила display=off, тест отклонён. После включения дисплея на том же PID за 25 секунд получено 3 364 интервала. Средняя частота 135,26 FPS, среднее время кадра 7,393 мс. В 33 пакетах наблюдалось 24 перерыва от 500 мс, максимальный перерыв 1 098 мс. У SDK сохраняется задержка доставки. Переходы с повышением прав в этой версии в игре пока не подтверждены.

### FastestMon 0.7.0

Проверка от 16 декабря 2026 года на Intel Arc B580 без повышения прав через PresentMon SDK. В Megabonk за 25 секунд получено 3 187 интервалов, 132,59 FPS в среднем, 7,542 мс, максимальная пауза между порциями 1 111 мс. Сравнение с независимым генератором Direct3D показало 115,84 FPS при 115,38 у генератора и 60,41 при 60,28. В отдельном 45-секундном прогоне Megabonk с повышением прав пройдены три цикла DXGI ETW → PresentMon 2.6.1 → DXGI ETW. Собрано 5 973 интервала, средняя частота 136,98 FPS, среднее время кадра 7,301 мс. Выполнено 427 отрисовок, после первого кадра не зафиксировано пустых графиков. Счётчики потерь ETW за время проверки равны нулю.

| Цикл | Переход на PresentMon | Возврат к ETW | Максимальный интервал между пакетами внутри фазы PresentMon |
|---|---:|---:|---:|
| 1 | 349 мс | 121 мс | 112 мс |
| 2 | 330 мс | 121 мс | 113 мс |
| 3 | 330 мс | 120 мс | 112 мс |

Тест приостанавливает приём событий первичного источника внутри программы. При запуске резервного процесса возможны пропуски отдельных кадров. Эти результаты относятся к одной машине, а время переключения не является задержкой ввода.

Выполните `./scripts/Test-Release.ps1` после сборки обоих архивов и установщика, чтобы проверить контрольные суммы и portable. Для проверки установки, обновления и удаления в отдельном профиле Windows без существующей установки предусмотрен режим `-Install -UpgradeFrom 0.6.2`. В dist должны быть оба установщика.

Для локального выпуска сохраните SHA-256 исполняемого файла до проверки в игре командой `$hash = (Get-FileHash ./target/release/FastestMon.exe).Hash`. После проверки запустите `./scripts/Finalize-Release.ps1 -TestedHash $hash`. Скрипт проверяет версию и хеш программы, пакует файлы, запускает тесты и создаёт отдельную папку версии в dist. Указание `-Install -UpgradeFrom 0.6.2` добавляет проверку обновления и удаления. Существующий выпуск не перезаписывается.

### FastestMon 0.6.2

При запуске консоли FastestMon проверяет первый пакет каждые 20 мс в течение максимум 350 мс. После первого пакета интервал опроса снова составляет 100 мс. В журнале console_start_ms отмечает начало запуска консоли. Test-Game.ps1 показывает время обнаружения паузы и время запуска отдельно.

В повторной проверке Megabonk за 45 секунд получен 6 251 интервал. Средняя частота составила 143,45 FPS при среднем интервале 6,971 мс. В этом запуске не было потерь ETW и пустых графиков после первого кадра.

| Цикл | Обнаружение паузы | Запуск и получение данных | Весь переход на PresentMon | Возврат на ETW |
|---|---:|---:|---:|---:|
| 1 | 171 мс | 157 мс | 328 мс | 121 мс |
| 2 | 173 мс | 252 мс | 425 мс | 120 мс |
| 3 | 171 мс | 156 мс | 327 мс | 113 мс |

Интервалы между пакетами внутри трёх фаз PresentMon не превышали 114 мс. Эти цифры описывают один прогон с правами администратора и не характеризуют задержку SDK без повышения прав.

### FastestMon 0.6.1

В версии 0.6.1 в контрольном запуске Megabonk 15 декабря 2026 года с правами администратора и консолью PresentMon 2.6.1 пройдено три цикла за 45 секунд. Получено 6 174 интервала, среднее 7,016 мс. Панель отрисована 416 раз, пропусков истории после первого кадра не зарегистрировано. На входе в резервный режим перерыв между порциями составлял 647–658 мс, на возврате 114–123 мс. Внутри трёх резервных фаз максимальный интервал между порциями составил 112 мс. Длительность перерыва при переключении включает запуск резервного процесса, отдельные игровые кадры в это время могут не попасть в запись. Первичный источник при тесте отключается только внутри FastestMon. Системная потеря событий ETW может затронуть и PresentMon. Эти измерения относятся к одной игре и одной конфигурации. При отдельном запуске через SDK без повышения прав зарегистрирована пауза в 2,073 секунды.
