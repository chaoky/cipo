//! Between Slint and the keybind layer in `cipo-keybinds`: Slint's keys become chords, and the window's enums
//! become the layer's. The window asks `Cipo.command-for-key` where a key was pressed and runs what comes back;
//! the terminal asks `KeybindsForWindow::command_for` itself.

use crate::ui::{self, Cipo};
use cipo_keybinds::{
    ChordKey, CommandPaletteRow, KeyChord, KeyScope, Keybinds, Modifiers, NamedKey, WindowCommand,
    command_palette_rows,
};
use slint::{ModelRc, SharedString, VecModel, language::KeyEvent, platform::Key as SlintKey};
use std::{cell::RefCell, rc::Rc};

/// The keys the window uses, from `config.lua` or the defaults, and what was wrong with the config.
#[derive(Clone, Debug, Default)]
pub struct KeybindsForWindow {
    pub keybinds: Rc<Keybinds>,
    /// Shown with the window's other problems.
    pub config_mistake: Option<String>,
}

impl KeybindsForWindow {
    /// From a `config.lua`, when Cipó can read Lua. None, or a file that isn't there, is the defaults.
    #[cfg(feature = "native")]
    pub fn from_config_file(path: Option<&std::path::Path>) -> Self {
        let loaded = cipo_keybinds::keybinds_from_config_file(path);
        Self {
            keybinds: Rc::new(loaded.keybinds),
            config_mistake: loaded.mistake,
        }
    }

    /// The command that the key calls there, if it's a key that can be bound at all.
    pub fn command_for(&self, scope: KeyScope, event: &KeyEvent) -> Option<WindowCommand> {
        let chord = chord_of_slint_key_event(event)?;
        self.keybinds.command_for(scope, chord)
    }
}

/// Answers the window's questions about keys.
pub(crate) fn answer_keys_in_window(cipo: &Cipo, keybinds: &KeybindsForWindow) {
    let asked = keybinds.clone();
    cipo.on_command_for_key(move |scope, event| {
        let command = scope_from_window(scope).and_then(|scope| asked.command_for(scope, &event));
        command.map_or(ui::WindowCommand::None, command_for_window)
    });
    let shown = keybinds.keybinds.clone();
    cipo.on_keys_for(move |scope, command| {
        let keys = scope_from_window(scope)
            .zip(command_from_window(command))
            .map(|(scope, command)| shown.keys_for(scope, command))
            .unwrap_or_default();
        keys_as_tips_show_them(&keys)
    });
    answer_command_palette(cipo, keybinds.keybinds.clone());
}

/// The palette's rows for what's typed, and which commands it ran, newest first, for as long as the window is open.
fn answer_command_palette(cipo: &Cipo, keybinds: Rc<Keybinds>) {
    let recently_run: Rc<RefCell<Vec<WindowCommand>>> = Rc::default();
    let ran = recently_run.clone();
    cipo.on_command_palette_ran(move |command| {
        if let Some(command) = command_from_window(command) {
            let mut ran = ran.borrow_mut();
            ran.retain(|&earlier| earlier != command);
            ran.insert(0, command);
        }
    });
    cipo.on_command_palette_rows(move |typed| {
        let rows = command_palette_rows(&typed, &keybinds, &recently_run.borrow());
        let rows: Vec<_> = rows.iter().map(command_palette_row_for_window).collect();
        ModelRc::from(Rc::new(VecModel::from(rows)))
    });
}

fn command_palette_row_for_window(row: &CommandPaletteRow) -> ui::CommandPaletteRow {
    let keys: Vec<SharedString> = row.keys.iter().map(|key| key.to_string().into()).collect();
    ui::CommandPaletteRow {
        command: command_for_window(row.command),
        title: row.title.into(),
        config_name: row.config_name.into(),
        keys: ModelRc::from(Rc::new(VecModel::from(keys))),
    }
}

/// The first of them, which is the one a tip has room for: "Ctrl+Shift+E".
fn keys_as_tips_show_them(keys: &[KeyChord]) -> SharedString {
    keys.first()
        .map(ToString::to_string)
        .unwrap_or_default()
        .into()
}

/// What Slint says was pressed, as a chord. Modifiers alone, and text that an input method put together, are
/// no chord.
pub(crate) fn chord_of_slint_key_event(event: &KeyEvent) -> Option<KeyChord> {
    let mut chars = event.text.chars();
    let (Some(typed), None) = (chars.next(), chars.next()) else {
        return None;
    };
    let mods = &event.modifiers;
    let mut modifiers = Modifiers {
        control: mods.control,
        alt: mods.alt,
        shift: mods.shift,
        meta: mods.meta,
    };
    // Slint has a key of its own for Shift+Tab.
    if typed == char::from(SlintKey::Backtab) {
        modifiers.shift = true;
        return Some(KeyChord::pressed(ChordKey::Named(NamedKey::Tab), modifiers));
    }
    let key = match named_key(typed) {
        Some(named) => ChordKey::Named(named),
        // Slint keeps the keys it can't name in Unicode's private area and among the control codes.
        None if typed.is_control() || ('\u{f700}'..='\u{f8ff}').contains(&typed) => return None,
        None => ChordKey::Character(typed),
    };
    Some(KeyChord::pressed(key, modifiers))
}

fn named_key(typed: char) -> Option<NamedKey> {
    const NAMED: &[(SlintKey, NamedKey)] = &[
        (SlintKey::Escape, NamedKey::Escape),
        (SlintKey::Return, NamedKey::Return),
        (SlintKey::Tab, NamedKey::Tab),
        (SlintKey::Space, NamedKey::Space),
        (SlintKey::Backspace, NamedKey::Backspace),
        (SlintKey::Delete, NamedKey::Delete),
        (SlintKey::Insert, NamedKey::Insert),
        (SlintKey::Home, NamedKey::Home),
        (SlintKey::End, NamedKey::End),
        (SlintKey::PageUp, NamedKey::PageUp),
        (SlintKey::PageDown, NamedKey::PageDown),
        (SlintKey::UpArrow, NamedKey::Up),
        (SlintKey::DownArrow, NamedKey::Down),
        (SlintKey::LeftArrow, NamedKey::Left),
        (SlintKey::RightArrow, NamedKey::Right),
    ];
    const FUNCTION_KEYS: [SlintKey; 24] = [
        SlintKey::F1,
        SlintKey::F2,
        SlintKey::F3,
        SlintKey::F4,
        SlintKey::F5,
        SlintKey::F6,
        SlintKey::F7,
        SlintKey::F8,
        SlintKey::F9,
        SlintKey::F10,
        SlintKey::F11,
        SlintKey::F12,
        SlintKey::F13,
        SlintKey::F14,
        SlintKey::F15,
        SlintKey::F16,
        SlintKey::F17,
        SlintKey::F18,
        SlintKey::F19,
        SlintKey::F20,
        SlintKey::F21,
        SlintKey::F22,
        SlintKey::F23,
        SlintKey::F24,
    ];
    let named = NAMED
        .iter()
        .find(|(key, _)| char::from(*key) == typed)
        .map(|(_, named)| *named);
    let function = || {
        let number = FUNCTION_KEYS
            .iter()
            .position(|key| char::from(*key) == typed)?;
        Some(NamedKey::Function(number as u8 + 1))
    };
    named.or_else(function)
}

/// Each variant is the other enum's variant with the same name, so both lists are written once, here.
macro_rules! same_variants {
    ($from_window:ident, $for_window:ident, $ui:ty, $ours:ty, [$($variant:ident),* $(,)?]) => {
        #[allow(dead_code)]
        fn $for_window(ours: $ours) -> $ui {
            match ours {
                $(<$ours>::$variant => <$ui>::$variant,)*
            }
        }

        #[allow(dead_code)]
        fn $from_window(ui: $ui) -> Option<$ours> {
            match ui {
                $(<$ui>::$variant => Some(<$ours>::$variant),)*
                #[allow(unreachable_patterns)]
                _ => None,
            }
        }
    };
}

same_variants!(
    scope_from_window,
    scope_for_window,
    ui::KeyScope,
    KeyScope,
    [
        Everywhere,
        WhileDraggingCardDot,
        WhileDraggingTreeRow,
        WhileMenuOpen,
        OutsideFields,
        TreeRow,
        MapCard,
        SearchField,
        Note,
        NoteEditor,
        WhileDraggingNoteBlock,
        NameField,
        EdgesTable,
        EdgePicker,
        MenuItems,
        Button,
        Terminal,
        TerminalSearch,
        TerminalLinks,
        EndedTerminal,
        CommandPaletteField,
    ]
);

same_variants!(
    command_from_window,
    command_for_window,
    ui::WindowCommand,
    WindowCommand,
    [
        SwitchMapAndFocus,
        ToggleEdgesTable,
        FocusSearchField,
        ToggleSettings,
        ToggleCommandPalette,
        CancelCardDotDrag,
        CancelTreeRowDrag,
        CloseMenu,
        RenameNode,
        UndoLastChange,
        MoveTreeRowUp,
        MoveTreeRowDown,
        MoveTreeRowIntoRowAbove,
        MoveTreeRowOutOfParent,
        GoToNextSearchMatch,
        GoToPreviousSearchMatch,
        ClearOrLeaveSearch,
        StartEditingNote,
        StopEditingNote,
        ContinueNoteList,
        IndentNoteListItems,
        OutdentNoteListItems,
        CancelNoteBlockDrag,
        ConfirmName,
        CancelName,
        MoveToEdgeRowAbove,
        MoveToEdgeRowBelow,
        RenameEdgeKind,
        CloseEdgesTable,
        MarkNextEdgeChoice,
        MarkPreviousEdgeChoice,
        ChooseMarkedEdgeChoiceOrAddEdge,
        ChooseMarkedEdgeChoice,
        CloseEdgeChoicesOrTable,
        MarkNextMenuItem,
        MarkPreviousMenuItem,
        MarkFirstMenuItem,
        MarkLastMenuItem,
        ChooseMarkedMenuItem,
        PressButton,
        CopyTerminalSelection,
        PasteIntoTerminal,
        ListTerminalLinks,
        SearchTerminal,
        ScrollTerminalPageUp,
        ScrollTerminalPageDown,
        GoToOlderTerminalMatch,
        GoToNewerTerminalMatch,
        CloseTerminalSearch,
        OpenTerminalLinkAnyway,
        CloseTerminalLinks,
        StartTerminalProgramAgain,
        MarkNextCommandInPalette,
        MarkPreviousCommandInPalette,
        RunMarkedCommandInPalette,
    ]
);

#[cfg(test)]
mod tests {
    use super::*;
    use slint::language::KeyboardModifiers;

    fn pressed(text: impl Into<SharedString>, control: bool, shift: bool) -> KeyEvent {
        let mut event = KeyEvent::default();
        event.text = text.into();
        event.modifiers = KeyboardModifiers::default();
        event.modifiers.control = control;
        event.modifiers.shift = shift;
        event
    }

    fn named(key: SlintKey) -> String {
        char::from(key).to_string()
    }

    fn chord(text: &str) -> KeyChord {
        KeyChord::parse(text).unwrap()
    }

    #[test]
    fn slint_keys_become_the_chords_the_config_writes() {
        let of = |event| chord_of_slint_key_event(&event);
        assert_eq!(of(pressed("E", true, true)), Some(chord("ctrl+shift+e")));
        assert_eq!(
            of(pressed(" ", true, true)),
            Some(chord("ctrl+shift+space"))
        );
        assert_eq!(of(pressed(",", true, false)), Some(chord("ctrl+,")));
        assert_eq!(
            of(pressed(named(SlintKey::F2), false, false)),
            Some(chord("f2"))
        );
        assert_eq!(
            of(pressed(named(SlintKey::Backtab), false, true)),
            Some(chord("shift+tab"))
        );
        assert_eq!(
            of(pressed(named(SlintKey::PageUp), false, true)),
            Some(chord("shift+page_up"))
        );
    }

    #[test]
    fn modifiers_alone_and_composed_text_are_no_chord() {
        assert_eq!(
            chord_of_slint_key_event(&pressed(named(SlintKey::Control), true, false)),
            None
        );
        assert_eq!(
            chord_of_slint_key_event(&pressed("日本", false, false)),
            None
        );
    }

    #[test]
    fn every_scope_and_command_is_in_the_window_too() {
        for &scope in KeyScope::ALL {
            assert_eq!(scope_from_window(scope_for_window(scope)), Some(scope));
        }
        for &command in WindowCommand::ALL {
            assert_eq!(
                command_from_window(command_for_window(command)),
                Some(command)
            );
        }
        assert_eq!(command_from_window(ui::WindowCommand::None), None);
    }
}
