//! From Slint's keys to Rex's.

use rex_client::{Action, Key, Modifiers};
use slint::platform::Key as Named;

/// Rex's version of a key, or `None` for keys that mean nothing by themselves, such as Shift.
pub(super) fn key(text: &str, mods: Modifiers, action: Action) -> Option<Key> {
    let first = text.chars().next()?;
    if let Some(name) = name(first) {
        // Slint has a key of its own for this one.
        let backtab = is(text, Named::Backtab);
        return Some(Key {
            name: Some(name),
            text: String::new(),
            mods: Modifiers {
                shift: mods.shift || backtab,
                ..mods
            },
            action,
        });
    }
    // Text put together from several keys has no single key to release.
    let composed = text.chars().nth(1).is_some();
    if is_unnamed(first) || (composed && action == Action::Release) {
        return None;
    }
    Some(Key {
        name: None,
        text: text.into(),
        mods,
        action,
    })
}

pub(super) fn is(text: &str, key: Named) -> bool {
    text.chars().eq([char::from(key)])
}

/// Slint keeps the keys it can't name in Unicode's private area and among the control codes.
pub(super) fn is_unnamed(c: char) -> bool {
    c.is_control() || ('\u{f700}'..='\u{f8ff}').contains(&c)
}

/// Rex's name for a key that types nothing.
fn name(c: char) -> Option<&'static str> {
    const NAMES: &[(Named, &str)] = &[
        (Named::Return, "enter"),
        (Named::Backspace, "backspace"),
        (Named::Tab, "tab"),
        (Named::Backtab, "tab"),
        (Named::Escape, "escape"),
        (Named::Delete, "delete"),
        (Named::Insert, "insert"),
        (Named::UpArrow, "arrow_up"),
        (Named::DownArrow, "arrow_down"),
        (Named::LeftArrow, "arrow_left"),
        (Named::RightArrow, "arrow_right"),
        (Named::Home, "home"),
        (Named::End, "end"),
        (Named::PageUp, "page_up"),
        (Named::PageDown, "page_down"),
        (Named::F1, "f1"),
        (Named::F2, "f2"),
        (Named::F3, "f3"),
        (Named::F4, "f4"),
        (Named::F5, "f5"),
        (Named::F6, "f6"),
        (Named::F7, "f7"),
        (Named::F8, "f8"),
        (Named::F9, "f9"),
        (Named::F10, "f10"),
        (Named::F11, "f11"),
        (Named::F12, "f12"),
    ];
    NAMES
        .iter()
        .find(|(key, _)| char::from(*key) == c)
        .map(|(_, name)| *name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(key: Named) -> Option<Key> {
        let text = char::from(key).to_string();
        super::key(&text, Modifiers::default(), Action::Press)
    }

    #[test]
    fn special_keys_have_names() {
        let up = named(Named::UpArrow).unwrap();
        assert_eq!((up.name, &up.text[..]), (Some("arrow_up"), ""));
        let backtab = named(Named::Backtab).unwrap();
        assert_eq!(backtab.name, Some("tab"));
        assert!(backtab.mods.shift);
    }

    #[test]
    fn modifiers_alone_send_nothing() {
        for key in [
            Named::Shift,
            Named::Control,
            Named::Alt,
            Named::AltGr,
            Named::Meta,
            Named::CapsLock,
        ] {
            assert_eq!(named(key), None);
        }
    }

    #[test]
    fn text_is_typed() {
        for text in ["a", "é", "€", "日本"] {
            let typed = key(text, Modifiers::default(), Action::Press).unwrap();
            assert_eq!((typed.name, &typed.text[..]), (None, text));
        }
    }
}
