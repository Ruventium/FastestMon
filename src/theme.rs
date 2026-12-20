//! All surfaces share semantic colors. Colors are RGB until a GDI call
//! requires COLORREF. Light themes use darker accents for readable text.
use crate::locale::tr;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Midnight,
    Graphite,
    Ocean,
    Paper,
    Plum,
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub bg: u32,
    pub panel: u32,
    pub tile: u32,
    pub ink: u32,
    pub muted: u32,
    pub off: u32,
    pub accent: u32,
    pub gpu: u32,
    pub memory: u32,
    pub warning: u32,
    pub danger: u32,
    pub highlight: u32,
}

impl Theme {
    pub fn next(self) -> Self {
        match self {
            Self::Midnight => Self::Graphite,
            Self::Graphite => Self::Ocean,
            Self::Ocean => Self::Paper,
            Self::Paper => Self::Plum,
            Self::Plum => Self::Midnight,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Midnight => tr("Midnight", "Полночь"),
            Self::Graphite => tr("Graphite", "Графит"),
            Self::Ocean => tr("Ocean", "Океан"),
            Self::Plum => tr("Plum", "Слива"),
            Self::Paper => tr("Paper", "Бумага"),
        }
    }
    pub fn code(self) -> &'static str {
        match self {
            Self::Midnight => "midnight",
            Self::Graphite => "graphite",
            Self::Ocean => "ocean",
            Self::Paper => "paper",
            Self::Plum => "plum",
        }
    }
    pub fn from_code(code: &str) -> Self {
        match code {
            "graphite" => Self::Graphite,
            "ocean" => Self::Ocean,
            "paper" => Self::Paper,
            "plum" => Self::Plum,
            _ => Self::Midnight,
        }
    }
    pub fn palette(self, id: u8) -> Palette {
        let [bg, panel, tile, ink, muted, off, gpu, memory] = match self {
            Self::Midnight => [
                0x10111b, 0x191b2a, 0x222437, 0xf0f4fb, 0xaab7c9, 0x414b60, 0x81baff, 0x7ee5c7,
            ],
            Self::Graphite => [
                0x0c0d0f, 0x17181b, 0x242629, 0xf7f8fa, 0xbabdca, 0x49505a, 0x9dc4f1, 0x9ce0b4,
            ],
            Self::Ocean => [
                0x081921, 0x102631, 0x173441, 0xedfaff, 0xb0c8d5, 0x445e6a, 0x71d3ff, 0x7ff2ce,
            ],
            Self::Plum => [
                0x160f1c, 0x211728, 0x302138, 0xfff6fd, 0xcab6cf, 0x594760, 0xf5a8d1, 0x83e3d2,
            ],
            Self::Paper => [
                0xf9fafc, 0xeceef6, 0xe3e7f2, 0x1a2234, 0x4c5871, 0xb6c0d3, 0x0058a4, 0x00694e,
            ],
        };
        let (accents, warning, danger) = if self == Self::Paper {
            (
                [0x5f36b7, 0x006660, 0x884400, 0x16612f, 0x1d2539],
                0x934400,
                0xa01836,
            )
        } else {
            (
                [0xbb9aff, 0x5eead4, 0xffca51, 0x74e496, 0xf0f4fb],
                0xffc47e,
                0xff8083,
            )
        };
        let accent = *accents.get(id as usize).unwrap_or(&accents[0]);
        Palette {
            bg,
            panel,
            tile,
            ink,
            muted,
            off,
            accent,
            gpu,
            memory,
            warning,
            danger,
            highlight: crate::shape::mix(bg, accent, 8),
        }
    }
}

pub fn rgb(c: u32) -> u32 {
    c.swap_bytes() >> 8
}

#[test]
fn every_theme_and_accent_has_readable_text() {
    fn luma(c: u32) -> f64 {
        let component = |n: u32| {
            let x = f64::from((c >> n) & 255) / 255.;
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        component(16) * 0.2126 + component(8) * 0.7152 + component(0) * 0.0722
    }
    let mut theme = Theme::default();
    for _ in 0..5 {
        assert_eq!(Theme::from_code(theme.code()), theme);
        assert!(!theme.name().is_empty());
        for i in 0..5 {
            let p = theme.palette(i);
            for text in [
                p.ink, p.muted, p.accent, p.gpu, p.memory, p.warning, p.danger,
            ] {
                for surface in [p.bg, p.tile, p.panel, p.highlight] {
                    let (a, b) = (luma(text), luma(surface));
                    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(
                        ratio >= 4.5,
                        "{theme:?} {text:06x} on {surface:06x} = {ratio}"
                    );
                }
            }
            assert_ne!(p.off, p.tile);
        }
        theme = theme.next();
    }
    assert_eq!(theme, Theme::default());
}
