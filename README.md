**English** · [Русский](README.ru.md)

# FastestMon

[![Windows CI](https://github.com/Ruventium/FastestMon/actions/workflows/ci.yml/badge.svg)](https://github.com/Ruventium/FastestMon/actions/workflows/ci.yml) [![Release](https://img.shields.io/github/v/release/Ruventium/FastestMon?label=stable&color=6d28d9)](https://github.com/Ruventium/FastestMon/releases/latest) [![Platform](https://img.shields.io/badge/platform-Windows%20x64-334155)](https://github.com/Ruventium/FastestMon/releases/tag/v1.6.3) [![License: MIT](https://img.shields.io/badge/license-MIT-0ea5e9)](LICENSE)

Lightweight native Windows x64 gaming performance overlay written in Rust with zero game DLL injection.

**1.6.3** · Auto mode can detect repeated pairs of frame submissions even when the short interval exceeds 0.85 ms. In `55 (27) FPS · ≈FG ×2`, 55 is the submission rate and 27 is the estimated base FPS. The overlay and CSV label estimates. [See the test results](docs/RESULTS.md).

**Capture** · The optional FastestMon Capture service enables ETW for standard accounts. The backup SDK can delay updates and undercount FPS in the background. Keep the game focused during benchmarks. PawnIO may require administrator rights.

**Charts** · Switch between FPS, mean and peak frame time. Click to pin a point on both charts and use the arrow keys to inspect adjacent samples.

**Settings** · Open Overview for live hardware readings. Switch the preview between Sample and Live. Use App profiles to assign layouts and visibility per game. Apply saves your edits without closing the window. In 1.6.4, use **To tray** or **Save and close** to keep monitoring. **Quit FastestMon** in the tray menu stops the app.

**Layout editor** · Open F10 → Layout. Drag the seven blocks, use arrows for fine adjustments, then apply.

## Highlights

- **New in 1.3** — open Sensors → Order and sources to rearrange GPU and CPU metrics or override six overlay readings with WDDM. Hover over a chart to inspect both runs at the same relative position. Try the Plum theme in General.

- **Zero-injection capture & API badge:** DXGI / DxgKrnl ETW frame tracking with automatic PresentMon fallback, active swapchain selection across multi-window titles, active Graphics API detection (`DX12` / `Vulkan` / `DX11` / `DX10` / `OpenGL` / `DX9`), and rolling 1% / 0.1% lows preserved across handoffs.
- **Hardware telemetry & FPS limiter:** Intel Arc (`IGCL`), NVIDIA (`NVML`, including `THM`/`PWR`/`HW` throttle flags, plus driver-level `NVIDIA DRS` FPS limit without injection), AMD Radeon (`ADL2` read-only telemetry with `WDDM` fallback), optional Intel/AMD `PawnIO` (`CPU Package / Tctl`, package power, Intel `THROT` bit), per-core `P/E/LPE` clocks, DDR/MT/s rate, and battery discharge watts/runtime (`CallNtPowerInformation`).
- **Frame generation** — `110 (55) FPS` means 110 displayed frames/s including 55 application frames/s. Supports XeFG and AFMF tags from the local PresentMon SDK. Approximate readings based on simulation markers, presentation cadence or manual ratios are marked ≈FG. Automatic detection depends on the game and driver.
- **Profile sensor controls** (1.2.0) — choose individual GPU/CPU readings, overlay width, section colors, alerts, block order, and fonts. Optional SDK display and input latency is recorded when available.
- **GPU memory budget** — select + RAM next to VRAM in F10 for dedicated usage, free VRAM, shared memory, the combined total, estimated evictions per sample and the app budget. Select + DWM next to VRAM by process to include desktop compositors. Alt+F11 records these counters and cumulative process evictions when available.
- **Process memory clarity & Benchmarks analyzer:** per-process RAM (`Commit` / working set) and VRAM (`Shared` / `Dedicated`, separating `DWM` / `CSRSS`), plus 30-column telemetry CSV recording and built-in interactive **Benchmarks** viewer (`A vs B` compare, smoothed FPS, Temp/Load, Power/Battery and Latency charts, and moment diagnosis).
- **Configurable UI:** movable non-topmost Settings (`F10`), three independent layouts, active-game profile binding, English / Russian UI, 5 accessible themes with 5 accents, pixel-crisp DPI scaling (`100–200%`), 6 remappable shortcuts, and non-blocking themed tray menu.
- **One-click diagnostics:** standalone `FastestMon-Diagnostics.exe` runs a 12s DirectX 11 frame test + 4s GPU/CPU load test (`--load`), checks multi-monitor DPI fit and sensor consistency, and exports a privacy-safe local ZIP.

Verified across Intel (`Arc B580`), AMD (`RX 6700 XT`, `Ryzen 7 PRO 3700` Zen 2, `Ryzen 5 7500F` Zen 4), and NVIDIA (`RTX 3060`). [Measurements log](docs/RESULTS.md).

## Download [1.6.3](https://github.com/Ruventium/FastestMon/releases/tag/v1.6.3)

| Purpose | File |
|---|---|
| Per-user or all-users installer | [Installer](https://github.com/Ruventium/FastestMon/releases/download/v1.6.3/FastestMon-1.6.3-windows-x64-setup.exe) |
| Run without installation | [Portable ZIP](https://github.com/Ruventium/FastestMon/releases/download/v1.6.3/FastestMon-1.6.3-windows-x64-portable.zip) |
| Single-file PC diagnostics | [Diagnostics](https://github.com/Ruventium/FastestMon/releases/download/v1.6.3/FastestMon-Diagnostics.exe) |
| Verify downloads (`Get-FileHash`) | [SHA-256](https://github.com/Ruventium/FastestMon/releases/download/v1.6.3/SHA256SUMS.txt) |

> Current builds are unsigned. The code signing status is documented in [SECURITY.md](SECURITY.md) (verify `v1.6.3` against `SHA256SUMS.txt`). Windowed or borderless fullscreen is recommended; exclusive fullscreen may hide desktop overlays.

## Quick Start

1. Run the installer or extract the Portable ZIP into a writable folder. Launch `FastestMon.exe` and open a game.
2. If the overlay does not appear automatically, right-click the tray icon, pick the recent app, and enable showing in that app.
3. Press **F10** for Settings, **Alt+F7** to apply or cycle profiles, and **Alt+F8** to toggle visibility (all 6 shortcuts, themes, and language can be customized in Settings).
4. To generate a diagnostic ZIP, run Diagnostics (`FastestMon-Diagnostics.exe` or from Settings/Tray) and inspect `summary.txt` and `report.json` before sharing. No telemetry is ever uploaded automatically.

## Documentation

| Users | Developers |
|---|---|
| [Guide: settings, hotkeys, sensors & DWM (RU)](docs/GUIDE.md) | [Development & build guide (RU)](docs/DEVELOPMENT.md) |
| [Tester instructions (RU)](docs/TESTING.md) | [Roadmap (RU)](docs/ROADMAP.md) |
| [Benchmarks & test results (RU)](docs/RESULTS.md) | [Contributing (RU)](CONTRIBUTING.md) |
| [Changelog (RU)](CHANGELOG.md) | [Third-party notices](THIRD-PARTY-NOTICES.txt) |
| [Feature & verification matrix (RU)](docs/FEATURE_MATRIX.md) | [Security policy](SECURITY.md) |
