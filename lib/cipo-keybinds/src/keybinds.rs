//! The keybind layer: which command each key calls, in each scope. It only finds the command. Running it is
//! the window's job, which does the same as a button for that command would.

use crate::{KeyChord, KeyScope, WindowCommand};
use std::{collections::BTreeMap, fmt};

/// Every key that calls a command, by scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keybinds {
    commands: BTreeMap<(KeyScope, KeyChord), WindowCommand>,
}

/// What's wrong with a keybind in the config.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeybindMistake {
    UnknownScope(String),
    UnknownCommand(String),
    UnknownKey(crate::chord::UnknownKey),
    CommandDoesNotRunInScope {
        command: WindowCommand,
        scope: KeyScope,
    },
}

impl Default for Keybinds {
    fn default() -> Self {
        let commands = DEFAULT_KEYBINDS
            .iter()
            .map(|&(scope, keys, command)| {
                let chord = KeyChord::parse(keys).expect("the default keys are keys");
                ((scope, chord), command)
            })
            .collect();
        Self { commands }
    }
}

impl Keybinds {
    /// The command that the key calls here, if any.
    pub fn command_for(&self, scope: KeyScope, chord: KeyChord) -> Option<WindowCommand> {
        self.commands.get(&(scope, chord)).copied()
    }

    /// The keys that call the command here, for the window to show in tips. Empty when none does.
    pub fn keys_for(&self, scope: KeyScope, command: WindowCommand) -> Vec<KeyChord> {
        self.commands
            .iter()
            .filter(|((bound_scope, _), bound)| *bound_scope == scope && **bound == command)
            .map(|((_, chord), _)| *chord)
            .collect()
    }

    /// In the order of the scopes, for the default config and the settings.
    pub fn all(&self) -> impl Iterator<Item = (KeyScope, KeyChord, WindowCommand)> + '_ {
        self.commands
            .iter()
            .map(|(&(scope, chord), &command)| (scope, chord, command))
    }

    /// Makes the key call the command in that scope, in place of what it called before.
    pub fn bind(
        &mut self,
        scope: KeyScope,
        chord: KeyChord,
        command: WindowCommand,
    ) -> Result<(), KeybindMistake> {
        if !scope.runs().contains(&command) {
            return Err(KeybindMistake::CommandDoesNotRunInScope { command, scope });
        }
        self.commands.insert((scope, chord), command);
        Ok(())
    }

    /// The key does nothing there any more, so it goes on to what's below it, such as a text field.
    pub fn unbind(&mut self, scope: KeyScope, chord: KeyChord) {
        self.commands.remove(&(scope, chord));
    }

    /// No key calls anything in that scope, or anywhere at all.
    pub fn clear(&mut self, scope: Option<KeyScope>) {
        self.commands
            .retain(|(bound_scope, _), _| scope.is_some_and(|scope| scope != *bound_scope));
    }

    /// `bind` with the config's names.
    pub fn bind_by_name(
        &mut self,
        scope: &str,
        keys: &str,
        command: &str,
    ) -> Result<(), KeybindMistake> {
        let scope = scope_named(scope)?;
        let chord = KeyChord::parse(keys).map_err(KeybindMistake::UnknownKey)?;
        let command = WindowCommand::from_config_name(command)
            .ok_or_else(|| KeybindMistake::UnknownCommand(command.to_owned()))?;
        self.bind(scope, chord, command)
    }

    /// `unbind` with the config's names.
    pub fn unbind_by_name(&mut self, scope: &str, keys: &str) -> Result<(), KeybindMistake> {
        let scope = scope_named(scope)?;
        let chord = KeyChord::parse(keys).map_err(KeybindMistake::UnknownKey)?;
        self.unbind(scope, chord);
        Ok(())
    }

    /// `clear` with the config's name, or none for every scope.
    pub fn clear_by_name(&mut self, scope: Option<&str>) -> Result<(), KeybindMistake> {
        let scope = scope.map(scope_named).transpose()?;
        self.clear(scope);
        Ok(())
    }
}

fn scope_named(name: &str) -> Result<KeyScope, KeybindMistake> {
    KeyScope::from_config_name(name).ok_or_else(|| KeybindMistake::UnknownScope(name.to_owned()))
}

impl fmt::Display for KeybindMistake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeybindMistake::UnknownScope(name) => {
                let names: Vec<_> = KeyScope::ALL.iter().map(|s| s.config_name()).collect();
                write!(
                    f,
                    "\"{name}\" isn't a scope. The scopes are {}",
                    names.join(", ")
                )
            }
            KeybindMistake::UnknownCommand(name) => write!(
                f,
                "\"{name}\" isn't a command. `cipo default-config` lists them all"
            ),
            KeybindMistake::UnknownKey(unknown) => write!(f, "{unknown}"),
            KeybindMistake::CommandDoesNotRunInScope { command, scope } => {
                let runs: Vec<_> = scope.runs().iter().map(|c| c.config_name()).collect();
                write!(
                    f,
                    "\"{}\" doesn't run in \"{}\", which runs {}",
                    command.config_name(),
                    scope.config_name(),
                    runs.join(", ")
                )
            }
        }
    }
}

use KeyScope::*;
use WindowCommand::*;

/// The keys before `config.lua` changes them: the ones Cipó has always had.
const DEFAULT_KEYBINDS: &[(KeyScope, &str, WindowCommand)] = &[
    (Everywhere, "ctrl+shift+space", SwitchMapAndFocus),
    (Everywhere, "ctrl+shift+e", ToggleEdgesTable),
    (Everywhere, "ctrl+k", FocusSearchField),
    (Everywhere, "ctrl+,", ToggleSettings),
    // Not Ctrl+P, which `everywhere` would take from the terminal, where it goes back through the shell's history.
    (Everywhere, "ctrl+shift+p", ToggleCommandPalette),
    (WhileDraggingCardDot, "escape", CancelCardDotDrag),
    (WhileDraggingTreeRow, "escape", CancelTreeRowDrag),
    (WhileMenuOpen, "escape", CloseMenu),
    (OutsideFields, "f2", RenameNode),
    (OutsideFields, "ctrl+z", UndoLastChange),
    (TreeRow, "f2", RenameNode),
    (TreeRow, "alt+up", MoveTreeRowUp),
    (TreeRow, "alt+down", MoveTreeRowDown),
    (TreeRow, "alt+right", MoveTreeRowIntoRowAbove),
    (TreeRow, "alt+left", MoveTreeRowOutOfParent),
    (MapCard, "f2", RenameNode),
    (SearchField, "return", GoToNextSearchMatch),
    (SearchField, "shift+return", GoToPreviousSearchMatch),
    (SearchField, "escape", ClearOrLeaveSearch),
    (SearchField, "ctrl+z", UndoLastChange),
    (Note, "return", StartEditingNote),
    (Note, "f2", StartEditingNote),
    (NoteEditor, "escape", StopEditingNote),
    // Without a list item there, each does what the key always does in a field.
    (NoteEditor, "return", ContinueNoteList),
    (NoteEditor, "tab", IndentNoteListItems),
    (NoteEditor, "shift+tab", OutdentNoteListItems),
    (WhileDraggingNoteBlock, "escape", CancelNoteBlockDrag),
    (NameField, "return", ConfirmName),
    (NameField, "escape", CancelName),
    (EdgesTable, "up", MoveToEdgeRowAbove),
    (EdgesTable, "down", MoveToEdgeRowBelow),
    (EdgesTable, "f2", RenameEdgeKind),
    (EdgesTable, "escape", CloseEdgesTable),
    (EdgePicker, "down", MarkNextEdgeChoice),
    (EdgePicker, "up", MarkPreviousEdgeChoice),
    (EdgePicker, "return", ChooseMarkedEdgeChoiceOrAddEdge),
    (EdgePicker, "tab", ChooseMarkedEdgeChoice),
    (EdgePicker, "escape", CloseEdgeChoicesOrTable),
    (EdgePicker, "ctrl+z", UndoLastChange),
    (MenuItems, "down", MarkNextMenuItem),
    (MenuItems, "up", MarkPreviousMenuItem),
    (MenuItems, "home", MarkFirstMenuItem),
    (MenuItems, "end", MarkLastMenuItem),
    (MenuItems, "return", ChooseMarkedMenuItem),
    (MenuItems, "space", ChooseMarkedMenuItem),
    (MenuItems, "tab", CloseMenu),
    (MenuItems, "shift+tab", CloseMenu),
    (Button, "return", PressButton),
    (Button, "space", PressButton),
    (Terminal, "ctrl+shift+c", CopyTerminalSelection),
    (Terminal, "ctrl+shift+v", PasteIntoTerminal),
    (Terminal, "shift+insert", PasteIntoTerminal),
    (Terminal, "ctrl+shift+o", ListTerminalLinks),
    (Terminal, "ctrl+shift+f", SearchTerminal),
    (Terminal, "shift+page_up", ScrollTerminalPageUp),
    (Terminal, "shift+page_down", ScrollTerminalPageDown),
    (TerminalSearch, "return", GoToOlderTerminalMatch),
    (TerminalSearch, "shift+return", GoToNewerTerminalMatch),
    (TerminalSearch, "escape", CloseTerminalSearch),
    (TerminalLinks, "return", OpenTerminalLinkAnyway),
    (TerminalLinks, "escape", CloseTerminalLinks),
    (EndedTerminal, "return", StartTerminalProgramAgain),
    (CommandPaletteField, "down", MarkNextCommandInPalette),
    (CommandPaletteField, "up", MarkPreviousCommandInPalette),
    (CommandPaletteField, "return", RunMarkedCommandInPalette),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(text: &str) -> KeyChord {
        KeyChord::parse(text).unwrap()
    }

    #[test]
    fn every_default_runs_where_it_is() {
        for &(scope, keys, command) in DEFAULT_KEYBINDS {
            assert!(scope.runs().contains(&command), "{keys} in {scope:?}");
        }
    }

    #[test]
    fn no_default_key_is_bound_twice_in_a_scope() {
        assert_eq!(Keybinds::default().all().count(), DEFAULT_KEYBINDS.len());
    }

    #[test]
    fn the_same_key_does_what_its_scope_says() {
        let keybinds = Keybinds::default();
        let escape = chord("escape");
        assert_eq!(keybinds.command_for(WhileMenuOpen, escape), Some(CloseMenu));
        assert_eq!(
            keybinds.command_for(SearchField, escape),
            Some(ClearOrLeaveSearch)
        );
        assert_eq!(keybinds.command_for(Everywhere, escape), None);
    }

    #[test]
    fn a_new_key_takes_the_place_of_the_old_meaning() {
        let mut keybinds = Keybinds::default();
        keybinds
            .bind_by_name("everywhere", "ctrl+k", "settings.toggle")
            .unwrap();
        keybinds
            .bind_by_name("everywhere", "ctrl+p", "search.focus_field")
            .unwrap();
        assert_eq!(
            keybinds.command_for(Everywhere, chord("ctrl+k")),
            Some(ToggleSettings)
        );
        assert_eq!(
            keybinds.keys_for(Everywhere, FocusSearchField),
            [chord("ctrl+p")]
        );
        assert_eq!(
            keybinds.keys_for(Everywhere, ToggleSettings),
            [chord("ctrl+,"), chord("ctrl+k")]
        );
    }

    #[test]
    fn an_unbound_key_calls_nothing() {
        let mut keybinds = Keybinds::default();
        keybinds.unbind_by_name("outside_fields", "ctrl+z").unwrap();
        assert_eq!(keybinds.command_for(OutsideFields, chord("ctrl+z")), None);
        assert_eq!(
            keybinds.command_for(SearchField, chord("ctrl+z")),
            Some(UndoLastChange)
        );
    }

    #[test]
    fn clearing_a_scope_leaves_the_others() {
        let mut keybinds = Keybinds::default();
        keybinds.clear_by_name(Some("terminal")).unwrap();
        assert!(keybinds.all().all(|(scope, _, _)| scope != Terminal));
        assert!(keybinds.command_for(Everywhere, chord("ctrl+k")).is_some());
        keybinds.clear_by_name(None).unwrap();
        assert_eq!(keybinds.all().count(), 0);
    }

    #[test]
    fn says_what_is_wrong_with_a_keybind() {
        let mut keybinds = Keybinds::default();
        let mistake = |result: Result<(), KeybindMistake>| result.unwrap_err().to_string();
        assert!(
            mistake(keybinds.bind_by_name("tree", "f2", "node.rename"))
                .starts_with("\"tree\" isn't a scope")
        );
        assert!(
            mistake(keybinds.bind_by_name("tree_row", "f2", "node.renam"))
                .starts_with("\"node.renam\" isn't a command")
        );
        assert!(
            mistake(keybinds.bind_by_name("tree_row", "ctrl+", "node.rename"))
                .starts_with("\"ctrl+\" isn't a key")
        );
        assert_eq!(
            mistake(keybinds.bind_by_name("terminal", "ctrl+z", "undo.last_change")),
            "\"undo.last_change\" doesn't run in \"terminal\", which runs terminal.copy_selection, \
             terminal.paste, terminal.list_links, terminal.search, terminal.scroll_page_up, \
             terminal.scroll_page_down"
        );
        assert_eq!(keybinds, Keybinds::default());
    }
}
