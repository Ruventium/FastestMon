# Разработка FastestMon

## Карта исходников

| Начать с | Что проследить |
|---|---|
| [main.rs](https://github.com/Ruventium/FastestMon/blob/main/src/main.rs) | run связывает трей, настройки, выбор окна, опрос и отрисовку |
| [config.rs](https://github.com/Ruventium/FastestMon/blob/main/src/config.rs), [visibility.rs](https://github.com/Ruventium/FastestMon/blob/main/src/visibility.rs), [startup.rs](https://github.com/Ruventium/FastestMon/blob/main/src/startup.rs) | Профили, правила EXE, автозагрузка и согласие Windows |
| [frames.rs](https://github.com/Ruventium/FastestMon/blob/main/src/frames.rs), [service.rs](https://github.com/Ruventium/FastestMon/blob/main/src/service.rs), [console.rs](https://github.com/Ruventium/FastestMon/blob/main/src/console.rs) | Capture::poll выбирает поток интервалов. При живом резерве два пакета ETW с разрывом от 40 до менее 170 мс подтверждают возврат |
| [metrics.rs](https://github.com/Ruventium/FastestMon/blob/main/src/metrics.rs) | Sampler собирает Snapshot в фоновом потоке. Адаптеры и CPU обслуживают intel, nvidia, wddm и pawn |
| [editor.rs](https://github.com/Ruventium/FastestMon/blob/main/src/editor.rs) | Боковое меню, размеры и области клика, обзор ресурсов, горячие клавиши, правила игр и переключение источника предпросмотра |
| [ui.rs](https://github.com/Ruventium/FastestMon/blob/main/src/ui.rs), [frame_view.rs](https://github.com/Ruventium/FastestMon/blob/main/src/frame_view.rs), [viewport.rs](https://github.com/Ruventium/FastestMon/blob/main/src/viewport.rs) | FrameView ведёт историю без Win32. Настройки и оверлей используют общую отрисовку с разными данными |
| [benchmark.rs](https://github.com/Ruventium/FastestMon/blob/main/src/benchmark.rs) | Новые интервалы идут в статистику и CSV. При смене источника учитывается разрыв |
| [diagnostic_ui.rs](https://github.com/Ruventium/FastestMon/blob/main/src/diagnostic_ui.rs), [checks.rs](https://github.com/Ruventium/FastestMon/blob/main/src/checks.rs), [report_zip.rs](https://github.com/Ruventium/FastestMon/blob/main/src/report_zip.rs) | Оба EXE используют общую проверку, отдельный процесс DirectX и локальный ZIP |

В исходном архиве эти файлы лежат в src/. [Открыть на GitHub](https://github.com/Ruventium/FastestMon/tree/main/src).

## Сборка и проверка

Windows x64, стабильная версия Rust с поддержкой edition 2024 и подходящий линкер. Для встраивания значка и версии в EXE используйте windres для GNU или rc.exe для MSVC. Переменная RC позволяет задать полный путь к компилятору ресурсов. Для установщика нужен Inno Setup 6 с русскими сообщениями. Команды для PowerShell 7

```powershell
./scripts/Prepare-PresentMon.ps1
cargo fmt --all -- --check
cargo test --locked --features bundle-presentmon
cargo clippy --locked --features bundle-presentmon --all-targets -- -D warnings
cargo build --locked --release --features bundle-presentmon
./scripts/Package-Portable.ps1
./scripts/Test-Panel.ps1
./scripts/Build-Installer.ps1
./scripts/Package-Source.ps1
./scripts/Test-Docs.ps1 -Archives
Start-Process ./target/release/FastestMon.exe -ArgumentList '--smoke check.log --seconds 8' -Wait -PassThru
```

Проверка --smoke запускает скрытое окно без регистрации горячих клавиш, перебирает все виды, пишет локальный отчёт и завершается. Код 0 подтверждает получение данных памяти. Для проверки кадров добавьте --require-frames и укажите --pid. Нужны как минимум две отдельные порции интервалов и активный поток на момент окончания теста. Среднее по всему тесту хранится в avg_fps и avg_ms, число новых интервалов в intervals. Значение first_batch_ms включает запуск источника и не измеряет задержку ввода. Модульные тесты используют синтетические данные для проверки перехода между источниками.

Исходный код проекта распространяется по MIT. Смотрите LICENSE и THIRD-PARTY-NOTICES.txt. Скрипт Prepare-PresentMon.ps1 загружает официальный EXE и проверяет закреплённый SHA-256. Для локального файла доступен параметр -LocalFile. Сборка без этой консоли возможна без скрипта и без флага --features bundle-presentmon. Тогда для резерва нужны доступные компоненты на ПК.

## Проверка на Direct3D 11

В отдельном тестовом окне на 10 секунд создаётся аппаратная цепочка DXGI. Тест сравнивает частоту успешных Present с замером FastestMon за 7 секунд. Порог расхождения составляет 15%, также проверяется объём данных. Журналы остаются в target/dxgi-*. Перед запуском убедитесь, что переменная FASTESTMON_PRESENTMON не задана.

```powershell
cargo build --release --locked --features bundle-presentmon --bin FastestMon --example dxgi_probe
./scripts/Test-Dxgi.ps1
```

Для проверки с другим интервалом синхронизации используйте ./scripts/Test-Dxgi.ps1 -SyncInterval 4. Поля newest_age_p50_ms и newest_age_p95_ms показывают возраст последнего события Present при отрисовке свежей порции данных SDK. Они не включают паузы без новых данных. Максимальный интервал между порциями записывается отдельно в max_gap_ms. Все эти значения относятся к мониторингу и не измеряют задержку ввода.

Результат на Intel Arc B580 под обычной учётной записью Windows с PresentMon 2.6.1 неоднородный. При работающей службе на контрольных прогонах получено 115,72 FPS при 115,85 FPS у генератора и 60,02 при 60,33. Возраст последнего кадра при обновлении составлял в медиане 41 и 106 мс соответственно, но паузы между обновлениями достигали 1,03 секунды. В других запусках служба принимала запрос, но не выдавала кадров и Windows отказывала в прямом доступе к ETW. При отсутствии новых кадров после 1,8 секунды график и показания очищаются. Возможны пропуски при системных потерях ETW. Для повторного теста с правами администратора достаточно разового подтверждения Windows, менять UAC не требуется.


### Проверка смены источника

Команда `./scripts/Test-Dxgi.ps1 -Elevated -VerifySwitch` запрашивает повышение прав только для FastestMon. Генератор остаётся обычным приложением. Тест на 15 секунд приостанавливает приём событий первичного источника внутри программы с 3-й до 10-й секунды. В каждой фазе требуется минимум 30 новых интервалов и минимум три обновления видимой панели от ожидаемого источника. График после первого пакета должен оставаться заполненным. В отчёте switch_counts содержит число интервалов до паузы, во время паузы и после неё. Счётчики etw_total_target_present означают все события, события выбранного PID, DXGI Present_Start и успешные DxgKrnl Present. Два теста с правами администратора показали пропуски. При 116,13 FPS тестового процесса не удалось получить интервалы из DXGI и PresentMon. В следующем тесте при 60,17 FPS получено 1 084 успешных вызова Present, а ETW сообщила о 4 695 потерянных событиях. В отдельном тесте SDK без повышения прав измерено 115,66 FPS при контрольных 115,44 FPS. Модульная проверка декодирования не подтверждает работу на конкретной игровой системе.


### Проверка в запущенной игре

После сборки release и запуска игры выполните в PowerShell 7

```powershell
./scripts/Test-Game.ps1 -ProcessName Megabonk -Cycles 3 -Backup Both
```

Один запрос UAC для FastestMon. Профиль «Игра» виден во время проверки, сохранённые настройки не меняются. Режим Both проводит три цикла с консолью, затем три со службой SDK, всего 90 секунд. Для второй части нужна работающая служба Intel. Режим Sdk проверяет только SDK. Без параметра используется обычный выбор источника.

В каждом 15-секундном цикле с 3-й до 10-й секунды ETW исключён из расчёта показателей. События DXGI идут в отдельный буфер проверки. На живой график, в статистику и CSV из него ничего не передаётся. Такой тест воспроизводит потерю первичного потока внутри приложения. Системный сбой ETW может затронуть оба источника.

- В каждой фазе нужны минимум 30 интервалов и три перерисовки с новыми данными ожидаемого источника. После первого кадра график должен оставаться видимым и заполненным. Перерыв в доставке от 500 мс считается ошибкой.
- При наличии DXGI [сравнение](https://github.com/Ruventium/FastestMon/blob/main/src/verification.rs) выбирает одну цепочку обмена за тот же промежуток QPC. Требуется совпадение минимум 99 % интервалов с допуском 50 мкс одновременно по концу и длительности. Расхождение средних FPS не должно превышать 1 %. В отчёте отдельно показаны точные совпадения и ошибки p95.
- `dxgi_comparison=unavailable` означает отсутствие сравнения. Для игр только с DxgKrnl остаётся проверка переключения и графика. Совпадение двух потребителей событий Present не доказывает физический вывод каждого кадра.

## Выпуск

1. Сверьте версию Cargo, CHANGELOG, README и ссылки на артефакты. Выполните проверки выше. Зафиксируйте SHA-256 проверенного FastestMon.exe до игровых замеров.
2. Запустите `./scripts/Finalize-Release.ps1 -TestedHash $hash` с сохранённым хешем. Для проверки обновления в тестовой учётной записи добавьте `-Install -UpgradeFrom '0.11.0'`. Не переиспользуйте каталог выпущенной версии.
3. Скрипт запускает отдельный диагностический EXE и проверяет ZIP отчёта. Он помещает portable, setup, source, FastestMon-Diagnostics.exe и SHA256SUMS.txt в каталог версии. Предупреждение о результате замера требует разбора до стабильного выпуска. Целостность комплекта проверяется независимо от качества захвата.
4. Пересоберите source.zip в пустом каталоге. Проверьте установку, обновление, перенос профиля и удаление. После загрузки скачайте файлы из черновика и сверьте четыре хеша командой `./scripts/Test-Distribution.ps1 -Directory $download` из дерева той же версии. В папке должны лежать только пять скачанных файлов. Запишите результаты в [журнал](RESULTS.md).
5. Сверьте [условия выпуска](ROADMAP.md). При открытых блокерах используйте статус Pre-release и перечислите ограничения.
