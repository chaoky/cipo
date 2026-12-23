//! Events for [`Client::input`](crate::Client::input). Rex turns them into the bytes the running
//! program expects.

use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub logo: bool,
}

impl Mods {
    fn text(self) -> String {
        [
            (self.shift, "shift"),
            (self.ctrl, "ctrl"),
            (self.alt, "alt"),
            (self.logo, "super"),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, name)| *name)
        .collect::<Vec<_>>()
        .join("+")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Press,
    Repeat,
    Release,
}

impl Action {
    fn name(self) -> &'static str {
        match self {
            Self::Press => "press",
            Self::Repeat => "repeat",
            Self::Release => "release",
        }
    }
}

/// `name` is Rex's name for a key that types nothing, such as `arrow_up`. For the rest, it's found
/// from the text.
pub fn key(name: Option<&str>, text: &str, mods: Mods, action: Action) -> Value {
    let plain = text.chars().next().filter(|_| text.chars().count() == 1);
    // The key without Shift. Only letters are the same on every keyboard layout.
    let base = plain.map(|c| c.to_lowercase().next().unwrap_or(c));
    let name = match (name, base) {
        (Some(name), _) => name.to_owned(),
        // Rex needs the name of a letter's key, or Ctrl+C does nothing.
        (None, Some(c @ 'a'..='z')) => format!("key_{c}"),
        (None, Some(c @ '0'..='9')) => format!("digit_{c}"),
        (None, Some(' ')) => "space".into(),
        _ => "unidentified".into(),
    };
    let types = action != Action::Release && !mods.ctrl && !mods.logo;
    // Shift is already part of the text, as in "A", unless the key types nothing.
    let used_shift = mods.shift && types && !text.is_empty();
    json!({ "type": "key", "payload": {
        "key": name,
        "mods": mods.text(),
        "consumed_mods": if used_shift { "shift" } else { "" },
        "text": if types { text } else { "" },
        "unshifted_codepoint": base.map_or(0, |c| c as u32),
        "composing": false,
        "action": action.name(),
    }})
}

pub fn paste(text: &str) -> Value {
    json!({ "type": "paste", "payload": { "text": text } })
}

pub fn focus(focused: bool) -> Value {
    json!({ "type": "focus", "payload": { "action": if focused { "in" } else { "out" } } })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

impl Button {
    fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Middle => "middle",
            Self::Right => "right",
        }
    }
}

/// A place in the terminal: the cell, and the pixel within the whole screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub cell: (u16, u16),
    pub pixel: (u32, u32),
}

/// `button` is the one pressed or released, or the one held down while moving.
pub fn mouse(action: &str, button: Option<Button>, place: Place, mods: Mods) -> Value {
    let mut payload = json!({
        "action": action,
        "x": place.cell.0,
        "y": place.cell.1,
        "pixel": { "x": place.pixel.0, "y": place.pixel.1 },
        "mods": mods.text(),
    });
    if let Some(button) = button {
        payload["button"] = button.name().into();
        payload["buttons"] = json!({ button.name(): action != "release" });
    }
    json!({ "type": "mouse", "payload": payload })
}

/// One step of the wheel. Rex counts events and ignores the distance.
pub fn wheel(down: bool, place: Place, mods: Mods) -> Value {
    json!({ "type": "wheel", "payload": {
        "delta_y": if down { 1 } else { -1 },
        "delta_mode": "line",
        "x": place.cell.0,
        "y": place.cell.1,
        "mods": mods.text(),
    }})
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: Mods = Mods {
        shift: false,
        ctrl: true,
        alt: false,
        logo: false,
    };
    const SHIFT: Mods = Mods {
        shift: true,
        ctrl: false,
        alt: false,
        logo: false,
    };

    #[test]
    fn ctrl_c_names_the_key_and_types_nothing() {
        let event = key(None, "c", CTRL, Action::Press);
        assert_eq!(event["payload"]["key"], "key_c");
        assert_eq!(event["payload"]["mods"], "ctrl");
        assert_eq!(event["payload"]["text"], "");
        assert_eq!(event["payload"]["unshifted_codepoint"], 99);
    }

    #[test]
    fn a_capital_uses_up_its_shift() {
        let event = key(None, "A", SHIFT, Action::Press);
        assert_eq!(event["payload"]["key"], "key_a");
        assert_eq!(event["payload"]["text"], "A");
        assert_eq!(event["payload"]["consumed_mods"], "shift");
    }

    #[test]
    fn shift_enter_keeps_its_shift() {
        let event = key(Some("enter"), "", SHIFT, Action::Press);
        assert_eq!(event["payload"]["key"], "enter");
        assert_eq!(event["payload"]["mods"], "shift");
        assert_eq!(event["payload"]["consumed_mods"], "");
    }

    #[test]
    fn accents_are_typed_as_text() {
        let event = key(None, "ã", Mods::default(), Action::Press);
        assert_eq!(event["payload"]["key"], "unidentified");
        assert_eq!(event["payload"]["text"], "ã");
    }
}
