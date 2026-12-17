//! Six global shortcuts. Keep Windows registration and saved preferences
//! separate: another process may already own the requested combination.
use crate::{config::Config, locale::tr};
use serde::{Deserialize, Serialize};
use std::rc::Rc;
use windows_sys::Win32::{Foundation::HWND, UI::Input::KeyboardAndMouse::*};

pub const COUNT: usize = 6;
pub fn titles() -> [&'static str; COUNT] {
    [
        tr("Profile", "Профиль"),
        tr("Overlay", "Оверлей"),
        tr("Settings", "Настройки"),
        tr("Exit", "Выход"),
        tr("Record CSV", "Запись CSV"),
        tr("Reset stats", "Сброс статистики"),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    key: u16,
    modifiers: u32,
}
impl Binding {
    pub fn valid(self) -> bool {
        let m = self.modifiers;
        let k = self.key;
        if m & !(MOD_ALT | MOD_CONTROL | MOD_SHIFT) != 0 || (k == VK_F4 && m == MOD_ALT) {
            return false;
        }
        (VK_F1..=VK_F24).contains(&k)
            || matches!(
                k,
                VK_PRIOR | VK_NEXT | VK_HOME | VK_END | VK_INSERT | VK_PAUSE
            )
            || ((matches!(k,0x30..=0x39|0x41..=0x5a)) && (m & (MOD_ALT | MOD_CONTROL)) != 0)
    }
    pub fn label(self) -> String {
        let mut s = String::new();
        for (bit, prefix) in [
            (MOD_CONTROL, "Ctrl+"),
            (MOD_ALT, "Alt+"),
            (MOD_SHIFT, "Shift+"),
        ] {
            if self.modifiers & bit != 0 {
                s.push_str(prefix);
            }
        }
        match self.key {
            VK_PRIOR => s.push_str("Page Up"),
            VK_NEXT => s.push_str("Page Down"),
            VK_HOME => s.push_str("Home"),
            VK_END => s.push_str("End"),
            VK_INSERT => s.push_str("Insert"),
            VK_PAUSE => s.push_str("Pause"),
            VK_F1..=VK_F24 => s.push_str(&format!("F{}", self.key - VK_F1 + 1)),
            _ => s.push(char::from(self.key as u8)),
        }
        s
    }
}
fn default_key(i: usize, hide_key: u8) -> Binding {
    let (key, modifiers) = match (i, hide_key) {
        (0, _) => (VK_F7, MOD_ALT),
        (1, 1) => (VK_PRIOR, 0),
        (1, 2) => (VK_NEXT, 0),
        (1, _) => (VK_F8, MOD_ALT),
        (2, _) => (VK_F10, 0),
        (3, _) => (VK_F12, MOD_ALT),
        (4, _) => (VK_F11, MOD_ALT),
        _ => (VK_F5, MOD_ALT),
    };
    Binding { key, modifiers }
}
pub fn requested(cfg: &Config, i: usize) -> Binding {
    cfg.bindings[i].unwrap_or_else(|| default_key(i, cfg.hide_key))
}
pub fn valid(cfg: &Config) -> bool {
    (0..COUNT).all(|i| {
        let key = requested(cfg, i);
        key.valid() && !(0..i).any(|j| requested(cfg, j) == key)
    })
}

fn capture(cfg: &mut Config, i: usize, b: Binding) -> Result<(), String> {
    if b.key == VK_ESCAPE {
        cfg.listening = None;
        return Ok(());
    }
    let reset = b.key == VK_BACK && b.modifiers == 0;
    let key = if reset { default_key(i, 0) } else { b };
    if !key.valid() {
        return Err(tr(
            "Use F1–F24, a navigation key, or Ctrl/Alt with a letter or digit.",
            "Нажмите F1–F24, клавишу навигации или Ctrl/Alt с буквой или цифрой.",
        )
        .into());
    }
    if let Some(j) = (0..COUNT).find(|&j| j != i && requested(cfg, j) == key) {
        return Err(crate::local_format!(
            "Already used for {}",
            "Уже назначено для «{}»",
            titles()[j]
        ));
    }
    if i == 1 {
        cfg.hide_key = (0..=2).find(|&id| default_key(1, id) == key).unwrap_or(0);
    }
    cfg.bindings[i] = (key != default_key(i, cfg.hide_key)).then_some(key);
    cfg.listening = None;
    Ok(())
}

// Read the key state only while the user is editing a shortcut in our window.
pub fn key_down(cfg: &mut Config, i: usize, key: u16) -> Result<(), String> {
    if matches!(key, VK_CONTROL | VK_MENU | VK_SHIFT | VK_LWIN | VK_RWIN) {
        return Ok(());
    }
    let mut modifiers = 0;
    for (vk, bit) in [
        (VK_CONTROL, MOD_CONTROL),
        (VK_MENU, MOD_ALT),
        (VK_SHIFT, MOD_SHIFT),
        (VK_LWIN, MOD_WIN),
        (VK_RWIN, MOD_WIN),
    ] {
        if unsafe { GetKeyState(i32::from(vk)) } < 0 {
            modifiers |= bit;
        }
    }
    capture(cfg, i, Binding { key, modifiers })
}

struct Registration {
    window: HWND,
    id: usize,
    binding: Binding,
}
impl Drop for Registration {
    fn drop(&mut self) {
        unsafe {
            UnregisterHotKey(self.window, self.id as i32);
        }
    }
}
impl Registration {
    fn register(window: HWND, id: usize, binding: Binding) -> Option<Rc<Self>> {
        let ok = unsafe {
            RegisterHotKey(
                window,
                id as i32,
                binding.modifiers | MOD_NOREPEAT,
                u32::from(binding.key),
            )
        };
        (ok != 0).then(|| {
            Rc::new(Self {
                window,
                id,
                binding,
            })
        })
    }
}

#[derive(Default, Clone)]
pub struct Shortcuts([Option<Rc<Registration>>; COUNT]);
impl Shortcuts {
    pub fn start(window: HWND, cfg: &Config) -> (Self, bool) {
        let mut keys = Self::default();
        let mut conflict = false;
        // Give all preferred bindings priority before trying alternatives.
        for (i, entry) in keys.0.iter_mut().enumerate() {
            *entry = Registration::register(window, i + 1, requested(cfg, i));
        }
        for (i, entry) in keys.0.iter_mut().enumerate() {
            if entry.is_some() {
                continue;
            }
            conflict = true;
            let fallback = default_key(i, 0);
            for modifiers in [
                fallback.modifiers,
                MOD_CONTROL | MOD_ALT,
                MOD_CONTROL | MOD_SHIFT,
            ] {
                if let Some(slot) = Registration::register(
                    window,
                    i + 1,
                    Binding {
                        modifiers,
                        ..fallback
                    },
                ) {
                    *entry = Some(slot);
                    break;
                }
            }
        }
        (keys, conflict)
    }
    pub fn slot(&self, id: usize) -> Option<usize> {
        self.0
            .iter()
            .position(|v| v.as_ref().is_some_and(|s| s.id == id))
    }
    pub fn capture_registered(&self, cfg: &mut Config, i: usize, id: usize) -> Result<(), String> {
        if let Some(slot) = self.slot(id) {
            capture(cfg, i, self.0[slot].as_ref().unwrap().binding)?;
        }
        Ok(())
    }
    pub fn labels(&self, cfg: &Config, draft: &Config) -> [String; COUNT] {
        std::array::from_fn(|i| {
            let desired = requested(draft, i);
            if desired != requested(cfg, i) {
                desired.label()
            } else if let Some(reg) = &self.0[i] {
                reg.binding.label()
            } else {
                tr("In use", "Занято").into()
            }
        })
    }
    // An uncommitted set shares the old registrations. Dropping it on any
    // error releases only the new ones, leaving the working shortcuts intact.
    pub fn stage(&self, window: HWND, cfg: &Config, draft: &Config) -> Result<Self, String> {
        if !valid(draft) {
            return Err(tr(
                "Choose a different shortcut for each action.",
                "Для каждого действия нужна своя клавиша.",
            )
            .into());
        }
        let mut next = self.clone();
        for (i, entry) in next.0.iter_mut().enumerate() {
            if requested(cfg, i) != requested(draft, i) {
                *entry = None;
            }
        }
        for i in 0..COUNT {
            let key = requested(draft, i);
            if requested(cfg, i) == key {
                continue;
            }
            let label = key.label();
            let fail = || {
                crate::local_format!(
                    "{label} is in use. Choose another shortcut.",
                    "{label} занята. Выберите другую клавишу."
                )
            };
            if next.0.iter().flatten().any(|r| r.binding == key) {
                return Err(fail());
            }
            if let Some(old) = self.0.iter().flatten().find(|r| r.binding == key) {
                next.0[i] = Some(old.clone());
            } else {
                let free = |id: &usize| self.slot(*id).is_none() && next.slot(*id).is_none();
                let id = std::iter::once(i + 1)
                    .chain(COUNT + 1..=COUNT * 2)
                    .find(free)
                    .ok_or_else(fail)?;
                next.0[i] = Some(Registration::register(window, id, key).ok_or_else(fail)?);
            }
        }
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capture_validates_conflicts_and_legacy_navigation_keys() {
        let mut c = Config::default();
        assert!(valid(&c));
        c.listening = Some(1);
        assert!(capture(&mut c, 1, requested(&Config::default(), 0)).is_err());
        assert_eq!(c.listening, Some(1));
        capture(
            &mut c,
            1,
            Binding {
                key: VK_NEXT,
                modifiers: 0,
            },
        )
        .unwrap();
        assert_eq!(c.hide_key, 2);
        assert_eq!(c.listening, None);
        assert_eq!(c.bindings[1], None);
        let letter = Binding {
            key: 0x52,
            modifiers: 0,
        };
        assert!(!letter.valid());
        let combo = Binding {
            modifiers: MOD_CONTROL | MOD_SHIFT,
            ..letter
        };
        assert_eq!(combo.label(), "Ctrl+Shift+R");
        capture(&mut c, 1, combo).unwrap();
        assert_eq!(c.hide_key, 0);
        assert_eq!(c.bindings[1], Some(combo));
        assert!(valid(&c));
        capture(
            &mut c,
            1,
            Binding {
                key: VK_BACK,
                modifiers: 0,
            },
        )
        .unwrap();
        assert_eq!(c, Config::default());
    }
    #[test]
    fn rejects_reserved_shortcuts_and_malformed_bindings() {
        for b in [
            Binding {
                key: VK_F4,
                modifiers: MOD_ALT,
            },
            Binding {
                key: 0,
                modifiers: MOD_SHIFT,
            },
            Binding {
                key: VK_F1,
                modifiers: MOD_WIN,
            },
            Binding {
                key: VK_RETURN,
                modifiers: 0,
            },
        ] {
            assert!(!b.valid());
        }
    }
}
