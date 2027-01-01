//! The command palette: a list of the commands that can run from anywhere in the window, found by typing part of
//! their names, with the keys that call them now. Running one does what its key does.
//!
//! 1. `COMMANDS_IN_PALETTE` says which commands it lists, by what title, and from which scope it shows their keys.
//! 2. `command_palette_rows` puts them in order for what's typed: the best match first, and with nothing typed, the
//!    ones run most recently.
//! 3. `how_well_typed_text_matches` scores one title or config name against what's typed.
//!
//! Whether a command can run now, and running it, is the window's job, the same as for its key.

use crate::{KeyChord, KeyScope, Keybinds, WindowCommand};

/// A command that the palette lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandInPalette {
    pub command: WindowCommand,
    /// What the palette calls it: short, and what the user would type to find it.
    pub title: &'static str,
    /// Its keys are shown as they are here, where the key would be pressed.
    pub keys_shown_from: KeyScope,
}

/// A line of the palette, as it's shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandPaletteRow {
    pub command: WindowCommand,
    pub title: &'static str,
    /// As `config.lua` names it, so that it can be bound to a key there.
    pub config_name: &'static str,
    /// Every key that calls it now, from `config.lua` or the defaults. Empty when no key does.
    pub keys: Vec<KeyChord>,
}

use KeyScope::*;
use WindowCommand::*;

/// The commands that make sense without a particular place having the keyboard: they act on the window or on the
/// selected node. The others, like moving through a menu, only mean something where their key is pressed.
pub const COMMANDS_IN_PALETTE: &[CommandInPalette] = &[
    listed(
        SwitchMapAndFocus,
        "Switch between the map and Focus",
        Everywhere,
    ),
    listed(FocusSearchField, "Search the nodes", Everywhere),
    listed(
        ToggleEdgesTable,
        "Open or close the table of edges",
        Everywhere,
    ),
    listed(ToggleSettings, "Open the settings", Everywhere),
    listed(RenameNode, "Rename the selected node", OutsideFields),
    listed(UndoLastChange, "Undo the last change", OutsideFields),
    listed(StartEditingNote, "Edit the note in Focus", Note),
    listed(
        MoveTreeRowUp,
        "Move the selected node up in the tree",
        TreeRow,
    ),
    listed(
        MoveTreeRowDown,
        "Move the selected node down in the tree",
        TreeRow,
    ),
    listed(
        MoveTreeRowIntoRowAbove,
        "Put the selected node inside the node above it",
        TreeRow,
    ),
    listed(
        MoveTreeRowOutOfParent,
        "Take the selected node out of its parent",
        TreeRow,
    ),
];

const fn listed(
    command: WindowCommand,
    title: &'static str,
    keys_shown_from: KeyScope,
) -> CommandInPalette {
    CommandInPalette {
        command,
        title,
        keys_shown_from,
    }
}

/// With nothing typed, the ones run most recently come first, then the rest in the palette's own order. Otherwise only
/// the ones that match, the best first, and among equals the one run most recently. `recently_run` is newest first.
pub fn command_palette_rows(
    typed: &str,
    keybinds: &Keybinds,
    recently_run: &[WindowCommand],
) -> Vec<CommandPaletteRow> {
    let recency = |command: WindowCommand| {
        recently_run
            .iter()
            .position(|&run| run == command)
            .unwrap_or(usize::MAX)
    };
    let mut scored: Vec<_> = COMMANDS_IN_PALETTE
        .iter()
        .enumerate()
        .filter_map(|(order, listed)| {
            let score = how_well_command_matches(typed, listed)?;
            Some((score, recency(listed.command), order, listed))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    scored
        .into_iter()
        .map(|(_, _, _, listed)| row_as_shown(listed, keybinds))
        .collect()
}

fn row_as_shown(listed: &CommandInPalette, keybinds: &Keybinds) -> CommandPaletteRow {
    CommandPaletteRow {
        command: listed.command,
        title: listed.title,
        config_name: listed.command.config_name(),
        keys: keybinds.keys_for(listed.keys_shown_from, listed.command),
    }
}

/// The better of its title and its config name. Nothing typed matches every command equally.
fn how_well_command_matches(typed: &str, listed: &CommandInPalette) -> Option<u32> {
    let title = how_well_typed_text_matches(typed, listed.title);
    let config_name = how_well_typed_text_matches(typed, listed.command.config_name());
    title.max(config_name)
}

/// How well a text matches what's typed, higher being better, or none when it doesn't. Each word typed has to be
/// found in the text, in any order, either whole or as letters in order with others between them, as in "swmap" for
/// "Switch between the map". A word found whole, at the start of one of the text's words, counts for the most.
/// Case doesn't matter, and `_` and `.` part words as spaces do, so "edges table" finds `edges_table.toggle`.
fn how_well_typed_text_matches(typed: &str, text: &str) -> Option<u32> {
    let text = words_of(text);
    words_of(typed)
        .split_whitespace()
        .map(|word| how_well_word_matches(word, &text))
        .sum()
}

/// Lower case, with `_` and `.` as spaces.
fn words_of(text: &str) -> String {
    text.chars()
        .map(|c| if c == '_' || c == '.' { ' ' } else { c })
        .flat_map(char::to_lowercase)
        .collect()
}

const FOUND_AT_START_OF_A_WORD: u32 = 100;
const FOUND_WHOLE_INSIDE_A_WORD: u32 = 60;
const FOUND_AS_LETTERS_IN_ORDER: u32 = 20;

fn how_well_word_matches(word: &str, text: &str) -> Option<u32> {
    let starts_a_word = |at: usize| at == 0 || text[..at].ends_with(' ');
    let mut found_whole = text.match_indices(word).map(|(at, _)| at).peekable();
    if found_whole.peek().is_some() {
        let score = if found_whole.any(starts_a_word) {
            FOUND_AT_START_OF_A_WORD
        } else {
            FOUND_WHOLE_INSIDE_A_WORD
        };
        return Some(score + word.chars().count() as u32);
    }
    letters_in_order(word, text).then(|| FOUND_AS_LETTERS_IN_ORDER + word.chars().count() as u32)
}

fn letters_in_order(word: &str, text: &str) -> bool {
    let mut rest = text.chars();
    word.chars().all(|letter| rest.any(|c| c == letter))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(rows: &[CommandPaletteRow]) -> Vec<&str> {
        rows.iter().map(|row| row.title).collect()
    }

    #[test]
    fn every_listed_command_runs_where_its_keys_are_shown_from() {
        for listed in COMMANDS_IN_PALETTE {
            assert!(
                listed.keys_shown_from.runs().contains(&listed.command),
                "{:?}",
                listed.command
            );
        }
    }

    #[test]
    fn each_command_is_listed_once_and_the_palette_not_at_all() {
        let mut commands: Vec<_> = COMMANDS_IN_PALETTE.iter().map(|l| l.command).collect();
        commands.sort();
        commands.dedup();
        assert_eq!(commands.len(), COMMANDS_IN_PALETTE.len());
        assert!(!commands.contains(&ToggleCommandPalette));
        assert!(!commands.contains(&RunMarkedCommandInPalette));
    }

    #[test]
    fn with_nothing_typed_it_lists_everything_in_its_order() {
        let rows = command_palette_rows("", &Keybinds::default(), &[]);
        assert_eq!(rows.len(), COMMANDS_IN_PALETTE.len());
        assert_eq!(rows[0].command, SwitchMapAndFocus);
    }

    #[test]
    fn with_nothing_typed_the_ones_run_last_come_first() {
        let recently_run = [UndoLastChange, ToggleSettings];
        let rows = command_palette_rows("", &Keybinds::default(), &recently_run);
        assert_eq!(rows[0].command, UndoLastChange);
        assert_eq!(rows[1].command, ToggleSettings);
        assert_eq!(rows[2].command, SwitchMapAndFocus);
    }

    #[test]
    fn a_word_at_the_start_of_a_title_comes_before_letters_in_order() {
        let rows = command_palette_rows("set", &Keybinds::default(), &[]);
        assert_eq!(rows[0].command, ToggleSettings);
    }

    #[test]
    fn words_match_in_any_order_and_all_of_them_must() {
        let rows = command_palette_rows("tree down", &Keybinds::default(), &[]);
        assert_eq!(titles(&rows), ["Move the selected node down in the tree"]);
        assert!(command_palette_rows("tree zebra", &Keybinds::default(), &[]).is_empty());
    }

    #[test]
    fn the_config_name_finds_a_command_too() {
        let rows = command_palette_rows("edges_table", &Keybinds::default(), &[]);
        assert_eq!(rows[0].command, ToggleEdgesTable);
        let rows = command_palette_rows("node.rename", &Keybinds::default(), &[]);
        assert_eq!(rows[0].command, RenameNode);
    }

    #[test]
    fn letters_in_order_find_a_title() {
        assert!(how_well_typed_text_matches("swmap", "Switch between the map").is_some());
        assert!(how_well_typed_text_matches("mpaws", "Switch between the map").is_none());
        assert!(how_well_typed_text_matches("UNDO", "Undo the last change").is_some());
    }

    #[test]
    fn rows_show_the_keys_that_config_lua_gave() {
        let mut keybinds = Keybinds::default();
        keybinds
            .bind_by_name("everywhere", "ctrl+alt+s", "settings.toggle")
            .unwrap();
        keybinds.unbind_by_name("everywhere", "ctrl+,").unwrap();
        let rows = command_palette_rows("settings", &keybinds, &[]);
        let keys: Vec<_> = rows[0].keys.iter().map(ToString::to_string).collect();
        assert_eq!(keys, ["Ctrl+Alt+S"]);
    }

    #[test]
    fn a_command_with_no_key_is_still_listed() {
        let mut keybinds = Keybinds::default();
        keybinds.clear(None);
        let rows = command_palette_rows("rename", &keybinds, &[]);
        assert_eq!(rows[0].command, RenameNode);
        assert!(rows[0].keys.is_empty());
    }
}
