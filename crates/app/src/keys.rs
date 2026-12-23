//! From Slint's key events to Rex's.

use rex::input::{Action, Mods, key};
use serde_json::Value;
use slint::platform::Key;

/// Rex's name for a key that types nothing.
fn name(c: char) -> Option<&'static str> {
    const NAMES: &[(Key, &str)] = &[
        (Key::Return, "enter"),
        (Key::Backspace, "backspace"),
        (Key::Tab, "tab"),
        (Key::Backtab, "tab"),
        (Key::Escape, "escape"),
        (Key::Delete, "delete"),
        (Key::Insert, "insert"),
        (Key::UpArrow, "arrow_up"),
        (Key::DownArrow, "arrow_down"),
        (Key::LeftArrow, "arrow_left"),
        (Key::RightArrow, "arrow_right"),
        (Key::Home, "home"),
        (Key::End, "end"),
        (Key::PageUp, "page_up"),
        (Key::PageDown, "page_down"),
        (Key::F1, "f1"),
        (Key::F2, "f2"),
        (Key::F3, "f3"),
        (Key::F4, "f4"),
        (Key::F5, "f5"),
        (Key::F6, "f6"),
        (Key::F7, "f7"),
        (Key::F8, "f8"),
        (Key::F9, "f9"),
        (Key::F10, "f10"),
        (Key::F11, "f11"),
        (Key::F12, "f12"),
    ];
    NAMES
        .iter()
        .find(|(key, _)| char::from(*key) == c)
        .map(|(_, name)| *name)
}

/// Rex's event for a key, or `None` for keys that mean nothing by themselves, such as Shift.
pub fn event(text: &str, mut mods: Mods, action: Action) -> Option<Value> {
    let first = text.chars().next()?;
    if let Some(name) = name(first) {
        // Slint has a key of its own for this one.
        mods.shift |= first == char::from(Key::Backtab);
        return Some(key(Some(name), "", mods, action));
    }
    // Slint keeps the keys it can't name in Unicode's private area and among the control codes.
    if first.is_control() || ('\u{f700}'..='\u{f8ff}').contains(&first) {
        return None;
    }
    // Text put together from several keys has no single key to release.
    if text.chars().nth(1).is_some() && action == Action::Release {
        return None;
    }
    Some(key(None, text, mods, action))
}

pub fn is(text: &str, key: Key) -> bool {
    text.chars().eq([char::from(key)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(key: Key) -> Option<Value> {
        let text = char::from(key).to_string();
        event(&text, Mods::default(), Action::Press)
    }

    #[test]
    fn special_keys_have_names() {
        let up = named(Key::UpArrow).unwrap();
        assert_eq!(up["payload"]["key"], "arrow_up");
        assert_eq!(up["payload"]["text"], "");
        let backtab = named(Key::Backtab).unwrap();
        assert_eq!(backtab["payload"]["key"], "tab");
        assert_eq!(backtab["payload"]["mods"], "shift");
    }

    #[test]
    fn modifiers_alone_send_nothing() {
        for key in [
            Key::Shift,
            Key::Control,
            Key::Alt,
            Key::AltGr,
            Key::Meta,
            Key::CapsLock,
        ] {
            assert_eq!(named(key), None);
        }
    }

    #[test]
    fn text_is_typed() {
        for text in ["a", "é", "€", "日本"] {
            let event = event(text, Mods::default(), Action::Press).unwrap();
            assert_eq!(event["payload"]["text"], text);
        }
    }
}
