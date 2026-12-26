//! Self-contained test workload. Counts successful Present calls independently of FastestMon.
#[path = "../src/display.rs"]
pub(crate) mod display;
use std::{
    ptr::null_mut,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HMODULE, HWND},
    Graphics::{
        Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN},
        Direct3D11::*,
        Dxgi::{Common::*, *},
    },
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

unsafe extern "system" fn probe_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    w: usize,
    l: isize,
) -> isize {
    unsafe {
        if msg == WM_POWERBROADCAST && w == PBT_POWERSETTINGCHANGE as usize && l != 0 {
            display::receive(l);
            return 1;
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
}
pub fn main() -> Result<(), Box<dyn std::error::Error>> {
    let duration = std::env::args()
        .nth(2)
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(10)
        .clamp(1, 90);
    let arg = std::env::args_os().nth(3);
    let drain = std::env::args_os().skip(3).any(|arg| arg == "--drain");
    if let Some(gate) = arg.filter(|a| a != "--drain" && a != "--trace-present") {
        let deadline = Instant::now() + Duration::from_secs(310);
        while !std::path::Path::new(&gate).exists() {
            if Instant::now() > deadline {
                return Err("Gate timeout".into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let foreground = std::env::args_os().any(|arg| arg == "--foreground");
    // A small normally non-activating swap chain that runs for a fixed time. No hooks,
    // shared counters, or messages to the monitor are involved.
    unsafe {
        let class = windows_sys::core::w!("FastestMonProbe");
        let module = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null_mut());
        let wc = WNDCLASSW {
            hInstance: module,
            lpszClassName: class,
            lpfnWndProc: Some(probe_proc),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW | if foreground { 0 } else { WS_EX_NOACTIVATE },
            class,
            windows_sys::core::w!("FastestMon DXGI probe"),
            WS_POPUP,
            40,
            40,
            320,
            180,
            null_mut(),
            null_mut(),
            module,
            null_mut(),
        );
        if window.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        let desc = DXGI_SWAP_CHAIN_DESC {
            BufferDesc: DXGI_MODE_DESC {
                Width: 320,
                Height: 180,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ..Default::default()
            },
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            OutputWindow: HWND(window),
            Windowed: true.into(),
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            ..Default::default()
        };
        let (mut swap, mut device, mut context) = (None, None, None);
        D3D11CreateDeviceAndSwapChain(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG::default(),
            None,
            D3D11_SDK_VERSION,
            Some(&desc),
            Some(&mut swap),
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let (Some(swap), Some(device), Some(context)) = (swap, device, context) else {
            return Err("D3D11 initialization failed".into());
        };
        let texture: ID3D11Texture2D = swap.GetBuffer(0)?;
        let mut target = None;
        device.CreateRenderTargetView(&texture, None, Some(&mut target))?;
        let target = target.ok_or("No render target")?;
        SetWindowPos(
            window,
            HWND_TOPMOST,
            40,
            40,
            320,
            180,
            SWP_SHOWWINDOW | SWP_NOACTIVATE,
        );
        if foreground {
            ShowWindow(window, SW_SHOW);
            SetForegroundWindow(window);
        } else {
            ShowWindow(window, SW_SHOWNOACTIVATE);
        }
        let display = display::DisplayWatch::new(window);
        let mut off_seen = false;
        let mut msg = MSG::default();
        let sync = std::env::args()
            .nth(1)
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(1)
            .clamp(1, 4);
        let _ = swap.GetFrameStatistics(&mut DXGI_FRAME_STATISTICS::default());
        // Optional timing evidence for the standalone workload. No file I/O
        // during rendering, and no timestamps are sent to the monitor.
        let trace = std::env::args_os().any(|arg| arg == "--trace-present");
        let mut calls = Vec::new();
        let mut occluded = 0u64;
        let mut other = 0u64;
        let start = Instant::now();
        let mut count = 0u64;
        while start.elapsed() < Duration::from_secs(duration) && IsWindow(window) != 0 {
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            off_seen |= display.off();
            let t = start.elapsed().as_secs_f32();
            context.ClearRenderTargetView(&target, &[0.04, 0.15 + 0.04 * t.sin(), 0.19, 1.]);
            let mut before = 0;
            if trace {
                windows_sys::Win32::System::Performance::QueryPerformanceCounter(&mut before);
            }
            let status = swap.Present(sync, DXGI_PRESENT::default());
            if trace {
                let mut after = 0;
                windows_sys::Win32::System::Performance::QueryPerformanceCounter(&mut after);
                calls.push((before, after, status.0));
            }
            status.ok()?;
            match status.0 {
                0 => count += 1,
                windows_sys::Win32::Foundation::DXGI_STATUS_OCCLUDED => occluded += 1,
                _ => other += 1,
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        let elapsed = start.elapsed();
        let mut stats = DXGI_FRAME_STATISTICS::default();
        let result = swap.GetFrameStatistics(&mut stats).map_err(|e| e.code());
        println!(
            "display={} display_off_seen={} stats_valid={}",
            display.status(),
            off_seen,
            result.is_ok()
        );
        drop(display);
        println!(
            "visible={} present_count={:?} displayed_stats={:?} displayed_count={}",
            IsWindowVisible(window),
            swap.GetLastPresentCount(),
            result,
            stats.PresentCount
        );
        println!(
            "pid={} presentations={} elapsed_ms={} fps={:.2}",
            std::process::id(),
            count,
            elapsed.as_millis(),
            count as f64 / elapsed.as_secs_f64()
        );
        println!("present_occluded={occluded} present_other_status={other}");
        for (before, after, status) in calls {
            println!("present_qpc={before} end_qpc={after} status={status}");
        }
        // Keep the tracked PID alive for a late SDK batch. This grace
        // period must never enter the independent Present rate.
        if drain {
            let deadline = Instant::now() + Duration::from_millis(1200);
            while Instant::now() < deadline && IsWindow(window) != 0 {
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        DestroyWindow(window);
        if count < 2 {
            return Err("No successful DXGI presents".into());
        }
    }
    Ok(())
}

#[allow(dead_code)]
pub fn load(seconds: u64, target: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let seconds = seconds.clamp(1, 10);
    let stop = Arc::new(AtomicBool::new(false));
    let workers: Vec<_> = (0..4)
        .map(|seed| {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                let mut x = (seed as u64).wrapping_add(1);
                while !stop.load(Ordering::Relaxed) {
                    for _ in 0..10_000 {
                        x = x
                            .wrapping_mul(6364136223846793005)
                            .wrapping_add(1442695040888963407);
                    }
                    std::hint::black_box(x);
                }
            })
        })
        .collect();
    let result = (|| unsafe {
        let (mut device, mut context) = (None, None);
        // The default DXGI adapter can differ from the one selected by
        // telemetry. Never credit another device for the measured response.
        let mut selected: Option<IDXGIAdapter> = None;
        if let Some(target) = target {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            for n in 0..64 {
                let Ok(adapter) = factory.EnumAdapters(n) else {
                    break;
                };
                let id = adapter.GetDesc()?.AdapterLuid;
                if target == format!("luid_0x{:08x}_0x{:08x}_phys_0", id.HighPart, id.LowPart) {
                    selected = Some(adapter);
                    break;
                }
            }
            if selected.is_none() {
                return Err("Selected DXGI adapter unavailable".into());
            }
        }
        D3D11CreateDevice(
            selected.as_ref(),
            if selected.is_some() {
                D3D_DRIVER_TYPE_UNKNOWN
            } else {
                D3D_DRIVER_TYPE_HARDWARE
            },
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG::default(),
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let (Some(device), Some(context)) = (device, context) else {
            return Err("D3D11 load device failed".into());
        };
        let desc = D3D11_TEXTURE2D_DESC {
            Width: 2048,
            Height: 2048,
            MipLevels: 0,
            ArraySize: 1,
            Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
        };
        let mut texture: Option<ID3D11Texture2D> = None;
        device.CreateTexture2D(&desc, None, Some(&mut texture))?;
        let texture = texture.ok_or("Load texture failed")?;
        let mut rtv = None;
        device.CreateRenderTargetView(&texture, None, Some(&mut rtv))?;
        let rtv = rtv.ok_or("Load RTV failed")?;
        let mut srv = None;
        device.CreateShaderResourceView(&texture, None, Some(&mut srv))?;
        let srv = srv.ok_or("Load SRV failed")?;
        let mut query = None;
        device.CreateQuery(
            &D3D11_QUERY_DESC {
                Query: D3D11_QUERY_EVENT,
                MiscFlags: 0,
            },
            Some(&mut query),
        )?;
        let query = query.ok_or("Load query failed")?;
        let start = Instant::now();
        let mut step = 0usize;
        while start.elapsed() < Duration::from_secs(seconds) {
            for _ in 0..4 {
                let c = ((step % 100) as f32) * 0.01;
                context.ClearRenderTargetView(&rtv, &[0.1 + c * 0.5, 0.2, 0.6 - c * 0.3, 1.0]);
                context.GenerateMips(&srv);
                step = step.wrapping_add(1);
            }
            context.End(&query);
            context.Flush();
            let wait = Instant::now();
            loop {
                let mut done: i32 = 0;
                context.GetData(&query, Some(std::ptr::from_mut(&mut done).cast()), 4, 0)?;
                if done != 0 {
                    break;
                }
                if wait.elapsed() >= Duration::from_millis(500) {
                    return Err("GPU query timed out".into());
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    })();
    stop.store(true, Ordering::Relaxed);
    for w in workers {
        let _ = w.join();
    }
    result
}
