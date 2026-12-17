//! Small, opaque controls drawn directly on the final display grid.
//! Only curved edges need coverage sampling. Text stays on the native GDI path.
use std::cell::RefCell;
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::*,
};

thread_local! {
    static PIXELS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

// RGB packed as 0xRRGGBB, the byte order expected by a 32-bit BI_RGB DIB.
pub fn mix(background: u32, foreground: u32, coverage: u32) -> u32 {
    let channel = |shift: u32| {
        let a = (background >> shift) & 255;
        let b = (foreground >> shift) & 255;
        ((a * (64 - coverage) + b * coverage + 32) / 64) << shift
    };
    channel(16) | channel(8) | channel(0)
}

fn raster(pixels: &mut Vec<u32>, w: usize, h: usize, diameter: usize, fill: u32, bg: u32) {
    let d = diameter.min(w).min(h);
    pixels.clear();
    pixels.resize(w * h, fill);
    // Mirror one corner. Use 1/16 px units for the centres of an 8x8 grid.
    // Fully covered pixels need no work, even in the largest setting cards.
    let r = (d * 8) as i32;
    for y in 0..d / 2 {
        for x in 0..d / 2 {
            let dx = r - 16 * x as i32;
            let dy = r - 16 * y as i32;
            if dx * dx + dy * dy <= r * r {
                break;
            }
            let mut count = 0;
            if (dx - 16).pow(2) + (dy - 16).pow(2) < r * r {
                for sy in (1..16).step_by(2) {
                    for sx in (1..16).step_by(2) {
                        count += u32::from((dx - sx).pow(2) + (dy - sy).pow(2) <= r * r);
                    }
                }
            }
            let color = mix(bg, fill, count);
            for row in [y, h - 1 - y] {
                pixels[row * w + x] = color;
                pixels[(row + 1) * w - 1 - x] = color;
            }
        }
    }
}

/// The caller supplies the opaque surface behind the control, including the
/// track beneath a switch thumb. No screen copy or GDI readback is needed.
pub fn rounded(dc: HDC, rect: RECT, diameter: i32, fill: u32, bg: u32) {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    if w <= 0 || h <= 0 {
        return;
    }
    let mut pts = [
        POINT {
            x: rect.left,
            y: rect.top,
        },
        POINT {
            x: rect.right,
            y: rect.bottom,
        },
    ];
    // The HDC may also have a translated/scaled preview inside the settings.
    if unsafe { LPtoDP(dc, pts.as_mut_ptr(), 2) } == 0 {
        return;
    }
    let pw = pts[1].x - pts[0].x;
    let ph = pts[1].y - pts[0].y;
    if pw <= 0 || ph <= 0 || i64::from(pw) * i64::from(ph) > 4_194_304 {
        return;
    }
    let d = ((diameter * ph + h / 2) / h).clamp(0, 1024);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: pw,
            biHeight: -ph,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    PIXELS.with_borrow_mut(|pixels| {
        raster(pixels, pw as usize, ph as usize, d as usize, fill, bg);
        // Destination units are logical. The source already has exactly the
        // corresponding physical width and height, so GDI copies at 1:1.
        unsafe {
            StretchDIBits(
                dc,
                rect.left,
                rect.top,
                w,
                h,
                0,
                0,
                pw,
                ph,
                pixels.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
    });
}

#[test]
fn controls_have_symmetric_soft_edges_and_opaque_centres() {
    let (bg, fill) = (0x10111b, 0xbb9aff);
    let mut image = Vec::new();
    for dpi in [96, 120, 144, 192] {
        for (width, height) in [(36, 20), (14, 14), (192, 36)] {
            let w = (width * dpi + 48) / 96;
            let h = (height * dpi + 48) / 96;
            raster(&mut image, w, h, h, fill, bg);
            assert_eq!(image[0], bg);
            assert_eq!(image[h / 2 * w + w / 2], fill);
            assert!(image.iter().filter(|&&c| c != fill && c != bg).count() >= h);
            for row in image.chunks_exact(w) {
                assert!(row.iter().eq(row.iter().rev()));
            }
            assert!(image.iter().eq(image.iter().rev()));
        }
    }
}
