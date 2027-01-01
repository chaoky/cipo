//! Everything a key can make the window do, each with the name that `config.lua` calls it by.
//!
//! A command is what's done, whoever asks for it: a key, through `Keybinds`, or a button that does the same.
//! Where each one can run is in `scopes.rs`.

/// Writes the enum, the list of all of them, their names and what they do, from one table.
macro_rules! window_commands {
    ($($command:ident => $name:literal, $does:literal;)*) => {
        /// Something the user can ask the window to do, by name.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum WindowCommand {
            $(#[doc = $does] $command,)*
        }

        impl WindowCommand {
            /// In the order the default config lists them.
            pub const ALL: &[WindowCommand] = &[$(WindowCommand::$command,)*];

            /// How `config.lua` names it, as in `"search.focus_field"`.
            pub fn config_name(self) -> &'static str {
                match self {
                    $(WindowCommand::$command => $name,)*
                }
            }

            /// What it does, for the default config and the list in the settings.
            pub fn what_it_does(self) -> &'static str {
                match self {
                    $(WindowCommand::$command => $does,)*
                }
            }
        }
    };
}

window_commands! {
    SwitchMapAndFocus => "view.switch_map_and_focus", "Switch between the map and Focus.";
    ToggleEdgesTable => "edges_table.toggle", "Open the table of edges, or close it from inside.";
    FocusSearchField => "search.focus_field", "Put the cursor in the search, showing the sidebar if it's hidden.";
    ToggleSettings => "settings.toggle", "Open the settings, or close them.";
    ToggleCommandPalette => "command_palette.toggle", "Open the command palette, which finds a command by its name and runs it, or close it.";
    CancelCardDotDrag => "map.cancel_card_dot_drag", "Stop dragging a new edge from a card's dot.";
    CancelTreeRowDrag => "tree.cancel_row_drag", "Stop dragging a tree row, leaving it where it was.";
    CloseMenu => "menu.close", "Close the open menu or dialog.";
    RenameNode => "node.rename", "Rename the node whose row, card or title has the keyboard, or else the selected one.";
    UndoLastChange => "undo.last_change", "Undo the change that the toast names.";
    MoveTreeRowUp => "tree.move_row_up", "Move the tree row above the one before it.";
    MoveTreeRowDown => "tree.move_row_down", "Move the tree row below the one after it.";
    MoveTreeRowIntoRowAbove => "tree.move_row_into_row_above", "Put the tree row inside the row above it.";
    MoveTreeRowOutOfParent => "tree.move_row_out_of_parent", "Take the tree row out of the row it's in.";
    GoToNextSearchMatch => "search.next_match", "Go to the next match of the search.";
    GoToPreviousSearchMatch => "search.previous_match", "Go to the match before.";
    ClearOrLeaveSearch => "search.clear_or_leave", "Empty the search, or leave it when it's empty.";
    StartEditingNote => "note.start_editing", "Start editing the note in Focus.";
    StopEditingNote => "note.stop_editing", "Stop editing the note, which is saved.";
    ContinueNoteList => "note_editor.continue_list", "In a list item of the note's source, start the next item; in an empty one, move it out a level or end the list.";
    IndentNoteListItems => "note_editor.indent_list_items", "Move the list items that the selection touches in a level.";
    OutdentNoteListItems => "note_editor.outdent_list_items", "Move the list items that the selection touches out a level.";
    CancelNoteBlockDrag => "note.cancel_block_drag", "Leave the block of the note that's being dragged where it was.";
    ConfirmName => "name.confirm", "Keep the name being typed.";
    CancelName => "name.cancel", "Go back to the name from before.";
    MoveToEdgeRowAbove => "edges_table.move_to_row_above", "Go to the row above in the table of edges.";
    MoveToEdgeRowBelow => "edges_table.move_to_row_below", "Go to the row below in the table of edges.";
    RenameEdgeKind => "edges_table.rename_kind", "Rename the kind of edge whose name has the keyboard.";
    CloseEdgesTable => "edges_table.close", "Close the table of edges.";
    MarkNextEdgeChoice => "edge_picker.mark_next_choice", "Mark the next choice in the list, opening it if it's closed.";
    MarkPreviousEdgeChoice => "edge_picker.mark_previous_choice", "Mark the choice before, opening the list if it's closed.";
    ChooseMarkedEdgeChoiceOrAddEdge => "edge_picker.choose_marked_or_add_edge", "Pick the marked choice, or add the edge when no list is open.";
    ChooseMarkedEdgeChoice => "edge_picker.choose_marked", "Pick the marked choice, only while the list is open.";
    CloseEdgeChoicesOrTable => "edge_picker.close_list_or_table", "Close the list of choices, or the table when no list is open.";
    MarkNextMenuItem => "menu.mark_next_item", "Mark the next item of the menu.";
    MarkPreviousMenuItem => "menu.mark_previous_item", "Mark the item before.";
    MarkFirstMenuItem => "menu.mark_first_item", "Mark the first item.";
    MarkLastMenuItem => "menu.mark_last_item", "Mark the last item.";
    ChooseMarkedMenuItem => "menu.choose_marked_item", "Choose the marked item.";
    PressButton => "button.press", "Press the button, row or card that has the keyboard, as a click does.";
    CopyTerminalSelection => "terminal.copy_selection", "Copy what's selected in the terminal.";
    PasteIntoTerminal => "terminal.paste", "Paste into the terminal.";
    ListTerminalLinks => "terminal.list_links", "Number the links on the terminal's screen, to open one by its number.";
    SearchTerminal => "terminal.search", "Search the terminal's history.";
    ScrollTerminalPageUp => "terminal.scroll_page_up", "Scroll the history up by a screen, unless a full-screen program runs.";
    ScrollTerminalPageDown => "terminal.scroll_page_down", "Scroll the history down by a screen, unless a full-screen program runs.";
    GoToOlderTerminalMatch => "terminal_search.older_match", "Go to the next older match.";
    GoToNewerTerminalMatch => "terminal_search.newer_match", "Go to the next newer match.";
    CloseTerminalSearch => "terminal_search.close", "Stop searching the terminal.";
    OpenTerminalLinkAnyway => "terminal_links.open_anyway", "Open the link that was asked about, though it goes elsewhere than it says.";
    CloseTerminalLinks => "terminal_links.close", "Stop numbering the links.";
    StartTerminalProgramAgain => "terminal.start_again", "Start the program again after it has ended.";
    MarkNextCommandInPalette => "command_palette.mark_next", "Mark the next command in the palette's list.";
    MarkPreviousCommandInPalette => "command_palette.mark_previous", "Mark the command before in the palette's list.";
    RunMarkedCommandInPalette => "command_palette.run_marked", "Close the palette and run the marked command.";
}

impl WindowCommand {
    pub fn from_config_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|command| command.config_name() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_command_has_a_name_of_its_own() {
        let names: BTreeSet<_> = WindowCommand::ALL.iter().map(|c| c.config_name()).collect();
        assert_eq!(names.len(), WindowCommand::ALL.len());
        let back = WindowCommand::ALL.iter().all(|&command| {
            WindowCommand::from_config_name(command.config_name()) == Some(command)
        });
        assert!(back);
    }

    #[test]
    fn names_are_a_group_and_an_action_in_lower_case() {
        for command in WindowCommand::ALL {
            let name = command.config_name();
            let (group, action) = name.split_once('.').expect(name);
            let fits = |part: &str| {
                !part.is_empty() && part.chars().all(|c| c.is_ascii_lowercase() || c == '_')
            };
            assert!(fits(group) && fits(action), "{name}");
        }
    }
}
