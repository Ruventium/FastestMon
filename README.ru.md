[English](README.md) · **Русский**

# FastestMon

[![Windows CI](https://github.com/Ruventium/FastestMon/actions/workflows/ci.yml/badge.svg)](https://github.com/Ruventium/FastestMon/actions/workflows/ci.yml) · **0.16.0 · тестовая сборка · Windows x64** · [MIT](LICENSE)

Игровой оверлей на Rust. Показывает FPS, время кадра, AVG и Low, загрузку и датчики CPU и GPU, расход RAM и VRAM по процессам. Поддерживает три профиля, привязку профиля к приложению, переназначение горячих клавиш, выбор темы, русский/английский интерфейс и сравнение CSV (`--compare`).

В ветке 0.16.0 `FastestMon-Diagnostics.exe` дополнительно к автопроверкам `0.15.0` (FPS, `ETW → PresentMon → ETW`, мониторы/DPI, `RAM/VRAM/DWM`, `CPU/PawnIO`, RDP и `IGCL/NVML`) выполняет 4-секундную фазу нагрузки GPU+CPU (`load_test`) для проверки отклика частот, температуры, мощности и вентиляторов. Работа базовых датчиков и захвата подтверждена на Intel (`Arc B580`), AMD (`RX 6700 XT`, `Ryzen 7 PRO 3700` / `Ryzen 5 7500F`) и NVIDIA (`RTX 3060`). [Замеры по версиям](RESULTS.md).

## Скачать [0.16.0](https://github.com/Ruventium/FastestMon/releases/tag/v0.16.0)

| Задача | Файл |
|---|---|
| Установить для текущего пользователя | [Установщик](https://github.com/Ruventium/FastestMon/releases/download/v0.16.0/FastestMon-0.16.0-windows-x64-setup.exe) |
| Запустить без установки | [Portable ZIP](https://github.com/Ruventium/FastestMon/releases/download/v0.16.0/FastestMon-0.16.0-windows-x64-portable.zip) |
| Проверить ПК одним файлом | [Диагностика](https://github.com/Ruventium/FastestMon/releases/download/v0.16.0/FastestMon-Diagnostics.exe) |
| Проверить загрузку через Get-FileHash | [SHA-256](https://github.com/Ruventium/FastestMon/releases/download/v0.16.0/SHA256SUMS.txt) |

Сборка без цифровой подписи. Рекомендуется оконный или безрамочный режим. Эксклюзивный полный экран может скрывать оверлей.

## Быстрый старт

1. Установите программу или распакуйте ZIP в доступную для записи папку. Запустите `FastestMon.exe` и откройте игру.
2. Если панель не появилась, в трее выберите недавнее приложение и «Показывать в приложении».
3. **F10** открывает настройки. **Alt+F7** применяет выбранный профиль в меню и переключает профили в игре. **Alt+F8** скрывает панель. В настройках можно переназначить горячие клавиши, выбрать тему и язык.
4. Для отчёта нажмите «Диагностика», затем «Показать ZIP». Проверьте содержимое перед передачей. Автоматической отправки нет.

Для FPS нужен доступ к событиям Windows через ETW или PresentMon. Для температуры и мощности CPU может понадобиться PawnIO. Начните с обычного запуска. Недоступные показания обозначаются прочерком.

## Документация

| Пользователям | Разработчикам |
|---|---|
| [Настройки, клавиши, датчики и DWM](GUIDE.md) | [Архитектура, сборка и выпуск](DEVELOPMENT.md) |
| [Инструкция тестера](TESTING.md) | [План до 1.0](ROADMAP.md) |
| [Замеры по версиям](RESULTS.md) | [Участие в проекте](CONTRIBUTING.md) |
| [Что изменилось](CHANGELOG.md) | [Лицензии компонентов](THIRD-PARTY-NOTICES.txt) |
| [Матрица возможностей](FEATURE_MATRIX.md) | [Политика безопасности](SECURITY.md) |
