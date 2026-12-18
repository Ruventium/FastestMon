//! Private, in-memory GDI fonts. Registration lives as long as the UI.
//! No system installation or temporary font files are needed.
use std::ptr::null;
use windows_sys::Win32::{Foundation::HANDLE, Graphics::Gdi::*};

const FACES: [&[u8]; 3] = [
    include_bytes!("../third_party/plex/IBMPlexSans-Medium.ttf"),
    include_bytes!("../third_party/plex/IBMPlexSans-SemiBold.ttf"),
    include_bytes!("../third_party/plex/IBMPlexSans-Bold.ttf"),
];

pub struct Registration([HANDLE; 3]);
impl Registration {
    pub fn load() -> Self {
        Self(FACES.map(|data| {
            let mut count = 0;
            // windows-sys declares the output count as const. Give GDI a
            // writable pointer; the font data itself is copied by Windows.
            unsafe {
                AddFontMemResourceEx(
                    data.as_ptr().cast(),
                    data.len() as u32,
                    null(),
                    &raw mut count,
                )
            }
        }))
    }

    pub fn available(&self) -> bool {
        self.0.iter().all(|handle| !handle.is_null())
    }
}
impl Drop for Registration {
    fn drop(&mut self) {
        for handle in self.0 {
            if !handle.is_null() {
                unsafe { RemoveFontMemResourceEx(handle) };
            }
        }
    }
}

fn create_raw(height: i32, style: usize, family: &str, weights: [i32; 3]) -> HFONT {
    unsafe {
        CreateFontW(
            -height,
            0,
            0,
            0,
            weights[style % 3],
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            ANTIALIASED_QUALITY as u32,
            0,
            crate::metrics::wide(family).as_ptr(),
        )
    }
}

// GDI uses the legacy family names in the TTF name table. Plex's default
// digits have equal advances, including the narrow-looking digit 1.
pub fn create(height: i32, style: usize, system: bool) -> HFONT {
    if system {
        create_raw(height, style, "Segoe UI", [400, 600, 700])
    } else {
        let faces = [
            ("IBM Plex Sans Medm", 500),
            ("IBM Plex Sans SmBld", 600),
            ("IBM Plex Sans", 700),
        ];
        let (name, w) = faces[style % 3];
        create_raw(height, style, name, [w, w, w])
    }
}

#[allow(dead_code)] // Used by the main overlay and settings canvas, not standalone diagnostics.
pub fn create_named(height: i32, style: usize, family: &str) -> HFONT {
    create_raw(height, style, family, [400, 600, 700])
}
