**English** · [Русский](README.ru.md)

# FastestMon

[![Windows CI](https://github.com/Ruventium/FastestMon/actions/workflows/ci.yml/badge.svg)](https://github.com/Ruventium/FastestMon/actions/workflows/ci.yml) · **0.16.0 · Pre-release · Windows x64** · [MIT](LICENSE)

Lightweight native Windows x64 gaming performance overlay written in Rust with zero game DLL injection. Displays FPS, frame time, rolling 1% / 0.1% lows, live frame-time graph, CPU & GPU sensors, per-process RAM/VRAM usage (with compositor separation for DWM/CSRSS), three customizable layout profiles, per-app profile bindings, bilingual UI (English / Russian), customizable themes and hotkeys, and CSV recording comparison (`--compare`).

Built-in diagnostics (`FastestMon-Diagnostics.exe`) automatically run a 12-second DirectX 11 frame test plus a 4-second GPU+CPU load check (`--load`), verifying `ETW → PresentMon → ETW` switching, multi-monitor DPI fit, `RAM / VRAM / WDDM` consistency, `PawnIO`, and GPU telemetry (`IGCL`, `NVML`, `WDDM / D3DKMT`). Baseline frame capture and sensors have been verified on Intel (`Arc B580`), AMD (`RX 6700 XT`, `Ryzen 7 PRO 3700` / `Ryzen 5 7500F`), and NVIDIA (`RTX 3060`). [Measurements log](RESULTS.md).

## Download [0.16.0](https://github.com/Ruventium/FastestMon/releases/tag/v0.16.0)

| Purpose | File |
|---|---|
| Per-user installer | [Installer](https://github.com/Ruventium/FastestMon/releases/download/v0.16.0/FastestMon-0.16.0-windows-x64-setup.exe) |
| Run without installation | [Portable ZIP](https://github.com/Ruventium/FastestMon/releases/download/v0.16.0/FastestMon-0.16.0-windows-x64-portable.zip) |
| Single-file PC diagnostics | [Diagnostics](https://github.com/Ruventium/FastestMon/releases/download/v0.16.0/FastestMon-Diagnostics.exe) |
| Verify downloads (`Get-FileHash`) | [SHA-256](https://github.com/Ruventium/FastestMon/releases/download/v0.16.0/SHA256SUMS.txt) |

Builds are currently unsigned. Windowed or borderless fullscreen is recommended; exclusive fullscreen may hide desktop overlays.

## Quick Start

1. Run the installer or extract the Portable ZIP into a writable folder. Launch `FastestMon.exe` and start a game.
2. If the overlay does not appear automatically, right-click the tray icon, pick the recent app, and enable showing in that app.
3. Press **F10** to open Settings, **Alt+F7** to apply or cycle layout profiles, and **Alt+F8** to toggle visibility (customizable in Settings alongside themes and UI language).
4. To collect a diagnostic ZIP, run Diagnostics (`FastestMon-Diagnostics.exe` or via Settings/Tray) and inspect `summary.txt` and `report.json` before sharing. No data is uploaded automatically.

FPS capture uses Windows ETW events (recommended with admin rights or PresentMon fallback). CPU package temperature and power require optional PawnIO support; unavailable sensors always display `—` (`null`) rather than synthetic values.

## Documentation

| Users (RU) | Developers (RU) |
|---|---|
| [Guide: settings, hotkeys, sensors & DWM](GUIDE.md) | [Development & build guide](DEVELOPMENT.md) |
| [Tester instructions](TESTING.md) | [Roadmap to 1.0](ROADMAP.md) |
| [Benchmarks & test results](RESULTS.md) | [Contributing](CONTRIBUTING.md) |
| [Changelog](CHANGELOG.md) | [Third-party notices](THIRD-PARTY-NOTICES.txt) |
| [Feature & verification matrix](FEATURE_MATRIX.md) | [Security policy](SECURITY.md) |
