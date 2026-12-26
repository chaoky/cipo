use serde_json::{Value, json};

/// What the user does in a terminal.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Key(Key),
    Paste(String),
    /// The terminal got or lost the keyboard.
    Focus(bool),
    Mouse(Mouse),
    /// One step. Rex counts events and ignores the distance.
    Wheel {
        down: bool,
        place: CellPosition,
        mods: Modifiers,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    /// Rex's name for a key that types nothing, such as `arrow_up`. For the rest, it's found from
    /// the text.
    pub name: Option<&'static str>,
    pub text: String,
    pub mods: Modifiers,
    pub action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mouse {
    Down(Button, CellPosition, Modifiers),
    Up(Button, CellPosition, Modifiers),
    /// With the button that's held down.
    Move(Option<Button>, CellPosition, Modifiers),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub logo: bool,
}

impl Modifiers {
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
pub struct CellPosition {
    pub cell: (u16, u16),
    pub pixel: (u32, u32),
}

impl Input {
    pub(crate) fn json(&self) -> Value {
        let (kind, payload) = match self {
            Self::Key(key) => ("key", key.json()),
            Self::Paste(text) => ("paste", json!({ "text": text })),
            Self::Focus(focused) => {
                let action = if *focused { "in" } else { "out" };
                ("focus", json!({ "action": action }))
            }
            Self::Mouse(mouse) => ("mouse", mouse.json()),
            Self::Wheel { down, place, mods } => ("wheel", wheel(*down, *place, *mods)),
        };
        json!({ "type": kind, "payload": payload })
    }
}

impl Key {
    fn json(&self) -> Value {
        let types = self.action != Action::Release && !self.mods.ctrl && !self.mods.logo;
        // Shift is already part of the text, as in "A", unless the key types nothing.
        let used_shift = self.mods.shift && types && !self.text.is_empty();
        json!({
            "key": self.rex_name(),
            "mods": self.mods.text(),
            "consumed_mods": if used_shift { "shift" } else { "" },
            "text": if types { &self.text } else { "" },
            "unshifted_codepoint": self.unshifted().map_or(0, |c| c as u32),
            "composing": false,
            "action": self.action.name(),
        })
    }

    fn rex_name(&self) -> String {
        match (self.name, self.unshifted()) {
            (Some(name), _) => name.into(),
            // Rex needs the name of a letter's key, or Ctrl+C does nothing.
            (None, Some(c @ 'a'..='z')) => format!("key_{c}"),
            (None, Some(c @ '0'..='9')) => format!("digit_{c}"),
            (None, Some(' ')) => "space".into(),
            _ => "unidentified".into(),
        }
    }

    /// The character without Shift. Only for letters is that the same on every keyboard layout.
    fn unshifted(&self) -> Option<char> {
        let mut chars = self.text.chars();
        match (chars.next(), chars.next()) {
            (Some(only), None) => only.to_lowercase().next(),
            _ => None,
        }
    }
}

impl Mouse {
    fn json(self) -> Value {
        let (action, button, place, mods) = match self {
            Self::Down(button, place, mods) => ("press", Some(button), place, mods),
            Self::Up(button, place, mods) => ("release", Some(button), place, mods),
            Self::Move(button, place, mods) => ("motion", button, place, mods),
        };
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
        payload
    }
}

fn wheel(down: bool, place: CellPosition, mods: Modifiers) -> Value {
    json!({
        "delta_y": if down { 1 } else { -1 },
        "delta_mode": "line",
        "x": place.cell.0,
        "y": place.cell.1,
        "mods": mods.text(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: Modifiers = Modifiers {
        shift: false,
        ctrl: true,
        alt: false,
        logo: false,
    };
    const SHIFT: Modifiers = Modifiers {
        shift: true,
        ctrl: false,
        alt: false,
        logo: false,
    };

    fn press(name: Option<&'static str>, text: &str, mods: Modifiers) -> Value {
        Input::Key(Key {
            name,
            text: text.into(),
            mods,
            action: Action::Press,
        })
        .json()
    }

    #[test]
    fn ctrl_c_names_the_key_and_types_nothing() {
        let event = press(None, "c", CTRL);
        assert_eq!(event["payload"]["key"], "key_c");
        assert_eq!(event["payload"]["mods"], "ctrl");
        assert_eq!(event["payload"]["text"], "");
        assert_eq!(event["payload"]["unshifted_codepoint"], 99);
    }

    #[test]
    fn a_capital_uses_up_its_shift() {
        let event = press(None, "A", SHIFT);
        assert_eq!(event["payload"]["key"], "key_a");
        assert_eq!(event["payload"]["text"], "A");
        assert_eq!(event["payload"]["consumed_mods"], "shift");
    }

    #[test]
    fn shift_enter_keeps_its_shift() {
        let event = press(Some("enter"), "", SHIFT);
        assert_eq!(event["payload"]["key"], "enter");
        assert_eq!(event["payload"]["mods"], "shift");
        assert_eq!(event["payload"]["consumed_mods"], "");
    }

    #[test]
    fn accents_are_typed_as_text() {
        let event = press(None, "ã", Modifiers::default());
        assert_eq!(event["payload"]["key"], "unidentified");
        assert_eq!(event["payload"]["text"], "ã");
    }
}
