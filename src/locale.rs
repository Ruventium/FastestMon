//! The OS language is read once at startup. Drawing only needs a flag,
//! including on background threads generating reports and battery labels.
use serde::{Deserialize, Serialize};
#[cfg(not(test))]
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    Auto,
    English,
    Russian,
}

// Parallel rendering tests set different languages in the same process.
#[cfg(test)]
thread_local! { static RUSSIAN: std::cell::Cell<bool> = const {std::cell::Cell::new(false)}; }
#[cfg(not(test))]
static RUSSIAN: AtomicBool = AtomicBool::new(false);

impl Language {
    fn resolve(self, ui: u16) -> bool {
        match self {
            Self::Auto => ui & 0x03ff == 0x19,
            Self::English => false,
            Self::Russian => true,
        }
    }
    pub fn activate(self) {
        let russian = self.resolve(unsafe { GetUserDefaultUILanguage() });
        #[cfg(test)]
        RUSSIAN.set(russian);
        #[cfg(not(test))]
        RUSSIAN.store(russian, Ordering::Relaxed);
    }
    pub fn alternative() -> Self {
        if russian() {
            Self::English
        } else {
            Self::Russian
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::English,
            Self::English => Self::Russian,
            Self::Russian => Self::Auto,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => tr("System", "Система"),
            Self::English => "English",
            Self::Russian => "Русский",
        }
    }
}
pub fn russian() -> bool {
    #[cfg(test)]
    {
        RUSSIAN.get()
    }
    #[cfg(not(test))]
    {
        RUSSIAN.load(Ordering::Relaxed)
    }
}
pub fn tr<'a>(en: &'a str, ru: &'a str) -> &'a str {
    if russian() { ru } else { en }
}

// Keep both format strings checked by rustc, including named captures.
#[macro_export]
macro_rules! local_format {
    ($en:literal, $ru:literal $(, $arg:expr)* $(,)?) => {
        if $crate::locale::russian() { format!($ru $(,$arg)*) } else { format!($en $(,$arg)*) }
    };
}

#[macro_export]
macro_rules! local_line {
    ($out:expr, $en:literal, $ru:literal $(, $arg:expr)* $(,)?) => {
        if $crate::locale::russian() { writeln!($out, $ru $(,$arg)*) } else { writeln!($out, $en $(,$arg)*) }
    };
}

#[test]
fn explicit_language_overrides_windows_and_unknown_locales_use_english() {
    assert!(Language::Auto.resolve(0x419));
    assert!(!Language::Auto.resolve(0x409));
    assert!(!Language::Auto.resolve(0x407));
    assert!(!Language::English.resolve(0x419));
    assert!(Language::Russian.resolve(0x409));
    assert_eq!(Language::Auto.next().next().next(), Language::Auto);
}
