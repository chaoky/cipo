//! A key with the modifiers held down, as `config.lua` writes it (`"ctrl+shift+e"`), as the window shows it
//! (`Ctrl+Shift+E`), and as it arrives from the keyboard.

use std::fmt;

/// A key with modifiers. Two presses are the same chord when they should do the same thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyChord {
    pub key: ChordKey,
    pub modifiers: Modifiers,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Modifiers {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    /// The Super or Windows key.
    pub meta: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChordKey {
    Named(NamedKey),
    /// A letter in lower case, or the symbol a key types, such as `,` or `<`.
    Character(char),
}

/// Keys that type nothing, and Space, whose character can't be seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NamedKey {
    Escape,
    Return,
    Tab,
    Space,
    Backspace,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
    /// F1 to F24.
    Function(u8),
}

/// What's wrong with a chord in the config.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownKey(pub String);

impl fmt::Display for UnknownKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(text) = self;
        write!(
            f,
            "\"{text}\" isn't a key. Write one like \"ctrl+shift+e\", \"alt+up\", \"f2\" or \"escape\""
        )
    }
}

impl KeyChord {
    /// What the keyboard sent. A symbol is what Shift made it, so Shift isn't counted for it twice:
    /// Ctrl+Shift+, types `<` and is the chord `ctrl+<`. A letter counts Shift, and is the same in either case.
    pub fn pressed(key: ChordKey, modifiers: Modifiers) -> Self {
        Self::normalized(key, modifiers)
    }

    /// From the config's way of writing it, as in `"ctrl+shift+e"`. Case doesn't matter.
    pub fn parse(text: &str) -> Result<Self, UnknownKey> {
        let unknown = || UnknownKey(text.to_owned());
        let lower = text.trim().to_lowercase();
        // `+` joins the parts, so the key `+` itself comes last as an empty part: "ctrl++".
        let (modifiers_text, key_text) = match lower.strip_suffix("++") {
            Some(before) => (before, "+"),
            None if lower == "+" => ("", "+"),
            None => lower.rsplit_once('+').unwrap_or(("", &lower)),
        };
        let mut modifiers = Modifiers::default();
        for name in modifiers_text.split('+').filter(|name| !name.is_empty()) {
            let held = match name {
                "ctrl" | "control" => &mut modifiers.control,
                "alt" => &mut modifiers.alt,
                "shift" => &mut modifiers.shift,
                "super" | "meta" => &mut modifiers.meta,
                _ => return Err(unknown()),
            };
            *held = true;
        }
        let key = parse_key(key_text).ok_or_else(unknown)?;
        Ok(Self::normalized(key, modifiers))
    }

    /// How `config.lua` writes it, as `parse` reads it.
    pub fn config_text(self) -> String {
        let mut parts: Vec<String> = self.held_names(["ctrl", "alt", "shift", "super"]);
        parts.push(match self.key {
            ChordKey::Named(named) => named.config_name(),
            ChordKey::Character(c) => c.to_string(),
        });
        parts.join("+")
    }

    fn normalized(key: ChordKey, mut modifiers: Modifiers) -> Self {
        let key = match key {
            ChordKey::Character(' ') => ChordKey::Named(NamedKey::Space),
            ChordKey::Character(c) if c.is_alphabetic() => {
                ChordKey::Character(c.to_lowercase().next().unwrap_or(c))
            }
            ChordKey::Character(c) => {
                modifiers.shift = false;
                ChordKey::Character(c)
            }
            named => named,
        };
        Self { key, modifiers }
    }

    fn held_names(self, names: [&str; 4]) -> Vec<String> {
        let Modifiers {
            control,
            alt,
            shift,
            meta,
        } = self.modifiers;
        [control, alt, shift, meta]
            .into_iter()
            .zip(names)
            .filter(|(held, _)| *held)
            .map(|(_, name)| name.to_owned())
            .collect()
    }
}

/// As the window shows it, in tips: `Ctrl+Shift+E`.
impl fmt::Display for KeyChord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = self.held_names(["Ctrl", "Alt", "Shift", "Super"]);
        parts.push(match self.key {
            ChordKey::Named(named) => named.label(),
            ChordKey::Character(c) => c.to_uppercase().collect(),
        });
        write!(f, "{}", parts.join("+"))
    }
}

/// The names in the config, with the other ways people write them.
const NAMED_KEYS: &[(&str, NamedKey)] = &[
    ("escape", NamedKey::Escape),
    ("esc", NamedKey::Escape),
    ("return", NamedKey::Return),
    ("enter", NamedKey::Return),
    ("tab", NamedKey::Tab),
    ("space", NamedKey::Space),
    ("backspace", NamedKey::Backspace),
    ("delete", NamedKey::Delete),
    ("del", NamedKey::Delete),
    ("insert", NamedKey::Insert),
    ("ins", NamedKey::Insert),
    ("home", NamedKey::Home),
    ("end", NamedKey::End),
    ("page_up", NamedKey::PageUp),
    ("pageup", NamedKey::PageUp),
    ("page_down", NamedKey::PageDown),
    ("pagedown", NamedKey::PageDown),
    ("up", NamedKey::Up),
    ("down", NamedKey::Down),
    ("left", NamedKey::Left),
    ("right", NamedKey::Right),
];

fn parse_key(text: &str) -> Option<ChordKey> {
    if let Some(&(_, named)) = NAMED_KEYS.iter().find(|(name, _)| *name == text) {
        return Some(ChordKey::Named(named));
    }
    let symbol = match text {
        "plus" => Some('+'),
        "comma" => Some(','),
        _ => None,
    };
    if let Some(symbol) = symbol {
        return Some(ChordKey::Character(symbol));
    }
    if let Some(number) = text.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
        return (1..=24)
            .contains(&number)
            .then_some(ChordKey::Named(NamedKey::Function(number)));
    }
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if !c.is_control() => Some(ChordKey::Character(c)),
        _ => None,
    }
}

impl NamedKey {
    /// The first of its names in `NAMED_KEYS`.
    fn config_name(self) -> String {
        if let NamedKey::Function(number) = self {
            return format!("f{number}");
        }
        let (name, _) = NAMED_KEYS
            .iter()
            .find(|(_, named)| *named == self)
            .expect("every named key has a name");
        (*name).to_owned()
    }

    fn label(self) -> String {
        let label = match self {
            NamedKey::Escape => "Escape",
            NamedKey::Return => "Enter",
            NamedKey::Tab => "Tab",
            NamedKey::Space => "Space",
            NamedKey::Backspace => "Backspace",
            NamedKey::Delete => "Delete",
            NamedKey::Insert => "Insert",
            NamedKey::Home => "Home",
            NamedKey::End => "End",
            NamedKey::PageUp => "Page Up",
            NamedKey::PageDown => "Page Down",
            NamedKey::Up => "Up",
            NamedKey::Down => "Down",
            NamedKey::Left => "Left",
            NamedKey::Right => "Right",
            NamedKey::Function(number) => return format!("F{number}"),
        };
        label.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(text: &str) -> KeyChord {
        KeyChord::parse(text).unwrap()
    }

    #[test]
    fn reads_modifiers_and_keys_in_any_case() {
        let expected = KeyChord {
            key: ChordKey::Character('e'),
            modifiers: Modifiers {
                control: true,
                shift: true,
                ..Modifiers::default()
            },
        };
        assert_eq!(chord("ctrl+shift+e"), expected);
        assert_eq!(chord("Control+Shift+E"), expected);
        assert_eq!(chord("shift+ctrl+e"), expected);
    }

    #[test]
    fn reads_named_keys_and_their_other_names() {
        assert_eq!(chord("enter"), chord("return"));
        assert_eq!(chord("esc").key, ChordKey::Named(NamedKey::Escape));
        assert_eq!(chord("f2").key, ChordKey::Named(NamedKey::Function(2)));
        assert_eq!(chord("shift+pageup"), chord("shift+page_up"));
        assert_eq!(
            chord("ctrl+shift+space").key,
            ChordKey::Named(NamedKey::Space)
        );
    }

    #[test]
    fn reads_symbols_plus_and_comma() {
        assert_eq!(chord("ctrl+,"), chord("ctrl+comma"));
        assert_eq!(chord("ctrl++").key, ChordKey::Character('+'));
        assert_eq!(chord("ctrl+plus"), chord("ctrl++"));
    }

    #[test]
    fn refuses_what_is_not_a_key() {
        for text in ["", "ctrl+", "hyper+k", "ctrl+kk", "f25", "f0"] {
            assert_eq!(
                KeyChord::parse(text),
                Err(UnknownKey(text.into())),
                "{text}"
            );
        }
    }

    #[test]
    fn a_symbol_already_says_shift() {
        let typed = KeyChord::pressed(
            ChordKey::Character('<'),
            Modifiers {
                control: true,
                shift: true,
                ..Modifiers::default()
            },
        );
        assert_eq!(typed, chord("ctrl+<"));
        assert_eq!(chord("ctrl+shift+<"), chord("ctrl+<"));
    }

    #[test]
    fn a_letter_typed_with_shift_is_the_chord_with_shift() {
        let typed = KeyChord::pressed(
            ChordKey::Character('E'),
            Modifiers {
                control: true,
                shift: true,
                ..Modifiers::default()
            },
        );
        assert_eq!(typed, chord("ctrl+shift+e"));
        assert_ne!(typed, chord("ctrl+e"));
    }

    #[test]
    fn written_back_as_read_and_shown_for_people() {
        for text in [
            "ctrl+shift+e",
            "alt+up",
            "f2",
            "escape",
            "ctrl+,",
            "shift+page_up",
            "ctrl+shift+space",
        ] {
            assert_eq!(chord(text).config_text(), text);
        }
        assert_eq!(chord("ctrl+shift+e").to_string(), "Ctrl+Shift+E");
        assert_eq!(chord("return").to_string(), "Enter");
        assert_eq!(chord("shift+page_down").to_string(), "Shift+Page Down");
        assert_eq!(chord("ctrl+,").to_string(), "Ctrl+,");
    }
}
