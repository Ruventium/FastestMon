[English](README.md) · **Русский**

# FastestMon

[![Windows CI](https://github.com/Ruventium/FastestMon/actions/workflows/ci.yml/badge.svg)](https://github.com/Ruventium/FastestMon/actions/workflows/ci.yml) [![Release](https://img.shields.io/github/v/release/Ruventium/FastestMon?label=release&color=6d28d9)](https://github.com/Ruventium/FastestMon/releases/latest) [![Platform](https://img.shields.io/badge/platform-Windows%20x64-334155)](https://github.com/Ruventium/FastestMon/releases/tag/v1.5.0) [![License: MIT](https://img.shields.io/badge/license-MIT-0ea5e9)](LICENSE)

Лёгкий игровой оверлей производительности для Windows x64 на Rust без инжекта DLL в процесс игры. Показывает FPS, время кадра, графический API (`DX12` / `Vulkan` / `DX11` / `DX10` / `OpenGL` / `DX9`), скользящие 1% и 0,1% Low, живой график кадра, датчики CPU и GPU (`IGCL`, `NVML` + `DRS`, `ADL2`, `WDDM`, `PawnIO`), ваттность и прогноз батареи, расход RAM и VRAM по процессам (с отделением `DWM` / `CSRSS`), три профиля макетов, перетаскиваемые настройки, встроенный анализатор CSV-замеров с графиками (`FPS`, `Нагрев`, `Питание · Вт`) и сравнением `A vs B`, привязку к приложениям, проверку обновлений, русский/английский интерфейс и 5 тем.

**Захват** · Служба FastestMon Capture позволяет получать ETW без повышения прав интерфейса. При переходе на резервный SDK график иногда запаздывает примерно на секунду. Для PawnIO могут потребоваться права администратора.

**1.5.0** · [Анализ замеров](docs/GUIDE.md#анализ-замеров-в-15) с графиками FPS, среднего и максимального времени кадра и фиксацией курсора.

**Настройка оверлея** · F10 → Датчики → [Конструктор блоков](docs/GUIDE.md#конструктор-блоков).

В 1.3.0 появились [порядок датчиков и выбор источников](docs/GUIDE.md#порядок-и-источники), сравнение FPS под курсором и тема «Слива».

В 1.2.0 добавлена вкладка «Датчики» с индивидуальным выбором показателей, ширины и цветов профиля, уведомления о состоянии железа, 6 порядков блоков и выбор шрифта. Доступны отдельные измерения задержки кадра и ввода через SDK при наличии данных.

При наличии меток XeFG или AFMF в локальном PresentMon SDK оверлей показывает общий FPS и в скобках FPS игры. Например, `110 (55)` означает 110 показанных кадров в секунду, включая 55 кадров игры. Расчётные значения отмечены ≈FG. [Как настроить FG](docs/GUIDE.md#генерация-кадров).

В F10 рядом с VRAM выберите «+ ОЗУ» для просмотра общей нагрузки и бюджета игры. Alt+F11 записывает показатели и вытеснения памяти в CSV. [Как читать результаты](docs/GUIDE.md#запас-видеопамяти).

Встроенная диагностика (`FastestMon-Diagnostics.exe`) автоматически выполняет 12-секундный тест DirectX 11 и 4-секундную фазу нагрузки GPU+CPU (`--load`), проверяя переключение `ETW → PresentMon → ETW`, вместимость оверлея на всех мониторах с DPI, согласованность `RAM / VRAM / WDDM`, `PawnIO` и датчики GPU. Работа подтверждена на Intel (`Arc B580`), AMD (`RX 6700 XT`, `Ryzen 7 PRO 3700`, `Ryzen 5 7500F`) и NVIDIA (`RTX 3060`). [Замеры по версиям](docs/RESULTS.md).

## Скачать [1.5.0](https://github.com/Ruventium/FastestMon/releases/tag/v1.5.0)

| Задача | Файл |
|---|---|
| Установить для одного или всех пользователей | [Установщик](https://github.com/Ruventium/FastestMon/releases/download/v1.5.0/FastestMon-1.5.0-windows-x64-setup.exe) |
| Запустить без установки | [Portable ZIP](https://github.com/Ruventium/FastestMon/releases/download/v1.5.0/FastestMon-1.5.0-windows-x64-portable.zip) |
| Проверить ПК одним файлом | [Диагностика](https://github.com/Ruventium/FastestMon/releases/download/v1.5.0/FastestMon-Diagnostics.exe) |
| Проверить загрузку через Get-FileHash | [SHA-256](https://github.com/Ruventium/FastestMon/releases/download/v1.5.0/SHA256SUMS.txt) |

> Текущие сборки без цифровой подписи. Статус описан в [SECURITY.md](SECURITY.md) (сверяйте загрузки с `SHA256SUMS.txt`). Рекомендуется оконный или безрамочный режим. Эксклюзивный полный экран может скрывать оверлей.

## Быстрый старт

1. Установите программу или распакуйте ZIP в доступную для записи папку. Запустите `FastestMon.exe` и откройте игру.
2. Если панель не появилась, в трее выберите недавнее приложение и «Показывать в приложении».
3. **F10** открывает настройки, **Alt+F7** применяет или переключает профили, **Alt+F8** скрывает панель (все 6 сочетаний, тема и язык настраиваются в F10).
4. Для отчёта нажмите «Диагностика», затем «Показать ZIP». Проверьте содержимое перед передачей. Автоматической отправки нет.

## Документация

| Пользователям | Разработчикам |
|---|---|
| [Настройки, клавиши, датчики и DWM](docs/GUIDE.md) | [Архитектура, сборка и выпуск](docs/DEVELOPMENT.md) |
| [Инструкция тестера](docs/TESTING.md) | [План развития](docs/ROADMAP.md) |
| [Замеры по версиям](docs/RESULTS.md) | [Участие в проекте](CONTRIBUTING.md) |
| [Что изменилось](CHANGELOG.md) | [Лицензии компонентов](THIRD-PARTY-NOTICES.txt) |
| [Матрица возможностей](docs/FEATURE_MATRIX.md) | [Политика безопасности](SECURITY.md) |
