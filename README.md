# FastestMon

[![Windows CI](https://github.com/Ruventium/FastestMon/actions/workflows/ci.yml/badge.svg)](https://github.com/Ruventium/FastestMon/actions/workflows/ci.yml) · **0.15.0 · тестовая сборка · Windows x64** · [MIT](LICENSE)

Игровой оверлей на Rust. Показывает FPS, время кадра, AVG и Low, загрузку и датчики CPU и GPU, расход RAM и VRAM по процессам. Поддерживает три профиля, индивидуальную привязку профиля к приложению и сравнение CSV (`--compare`).

В ветке 0.15.0 `FastestMon-Diagnostics.exe` автоматически проверяет все ключевые узлы (FPS, `ETW → PresentMon → ETW`, `gpu_load_peak` и датчики GPU, `RAM / VRAM / DWM`, `CPU / PawnIO`, мониторы и DPI, длительность опроса `sample_ms_max`, RDP и бэкенды `IGCL / NVML`) и выводит готовую сводку `[OK] / [ПРОПУСК] / [ВНИМАНИЕ] / [ОШИБКА]` без ручного осмотра. Сохранены привязка профиля к приложению (`0.14.0`) и оптимизации `0.13.0` (`D3DKMT` GPU load, 250 мс swapchain handoff, акценты, порог °C и `--compare`). [Замеры по версиям](RESULTS.md).

## Скачать [0.15.0](https://github.com/Ruventium/FastestMon/releases/tag/v0.15.0)

| Задача | Файл |
|---|---|
| Установить для текущего пользователя | [Установщик](https://github.com/Ruventium/FastestMon/releases/download/v0.15.0/FastestMon-0.15.0-windows-x64-setup.exe) |
| Запустить без установки | [Portable ZIP](https://github.com/Ruventium/FastestMon/releases/download/v0.15.0/FastestMon-0.15.0-windows-x64-portable.zip) |
| Проверить ПК одним файлом | [Диагностика](https://github.com/Ruventium/FastestMon/releases/download/v0.15.0/FastestMon-Diagnostics.exe) |
| Проверить загрузку через Get-FileHash | [SHA-256](https://github.com/Ruventium/FastestMon/releases/download/v0.15.0/SHA256SUMS.txt) |

Сборка без цифровой подписи. Рекомендуется оконный или безрамочный режим. Эксклюзивный полный экран может скрывать оверлей.

## Быстрый старт

1. Установите программу или распакуйте ZIP в доступную для записи папку. Запустите FastestMon.exe и откройте игру.
2. Если панель не появилась, в трее выберите недавнее приложение и «Показывать в приложении».
3. **F10** открывает настройки. **Alt+F7** применяет выбранный профиль в меню и переключает профили в игре. **Alt+F8** скрывает панель. В настройках можно выбрать Page Up или Page Down.
4. Для отчёта нажмите «Диагностика», затем «Показать ZIP». Проверьте содержимое перед передачей. Автоматической отправки нет.

Для FPS нужен доступ к событиям Windows через ETW или PresentMon. Для температуры и мощности CPU может понадобиться PawnIO. Начните с обычного запуска. Недоступные показания обозначаются прочерком.

## Документация

| Пользователям | Разработчикам |
|---|---|
| [Настройки, клавиши, датчики и DWM](GUIDE.md) | [Архитектура, сборка и выпуск](DEVELOPMENT.md) |
| [Инструкция тестера](TESTING.md) | [План до 1.0](ROADMAP.md) |
| [Замеры по версиям](RESULTS.md) | [Участие в проекте](CONTRIBUTING.md) |
| [Что изменилось](CHANGELOG.md) | [Лицензии компонентов](THIRD-PARTY-NOTICES.txt) |
| [Матрица функций](FEATURE_MATRIX.md) | [Политика безопасности](SECURITY.md) |
