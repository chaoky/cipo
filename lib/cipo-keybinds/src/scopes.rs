//! Where a key is pressed, which decides what it does: Escape closes a menu, empties the search or stops a
//! terminal's search. Each scope runs only the commands that make sense there.
//!
//! The window asks more than one scope for some keys. `everywhere` comes before anything else, also in text
//! fields and terminals. `outside_fields` comes last, for keys that whatever has the keyboard didn't use.

use crate::WindowCommand::{self, *};

/// Writes the enum, the list of all of them, their names and where they are, from one table.
macro_rules! key_scopes {
    ($($scope:ident => $name:literal, $where:literal;)*) => {
        /// Where a key was pressed.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum KeyScope {
            $(#[doc = $where] $scope,)*
        }

        impl KeyScope {
            pub const ALL: &[KeyScope] = &[$(KeyScope::$scope,)*];

            /// How `config.lua` names it, as in `"tree_row"`.
            pub fn config_name(self) -> &'static str {
                match self {
                    $(KeyScope::$scope => $name,)*
                }
            }

            /// For the default config and the list in the settings.
            pub fn where_keys_apply(self) -> &'static str {
                match self {
                    $(KeyScope::$scope => $where,)*
                }
            }
        }
    };
}

key_scopes! {
    Everywhere => "everywhere", "Wherever the keyboard is, before anything else gets the key, also while typing in a field or a terminal.";
    WhileDraggingCardDot => "while_dragging_card_dot", "While a new edge is dragged from a card's dot. Before `everywhere`.";
    WhileDraggingTreeRow => "while_dragging_tree_row", "While a row of the tree is dragged. Before `everywhere`.";
    WhileMenuOpen => "while_menu_open", "While a menu or a dialog such as the settings is open. Before `everywhere`.";
    OutsideFields => "outside_fields", "Keys that nothing else used: not while typing in a field or a terminal.";
    TreeRow => "tree_row", "A row in the tree has the keyboard.";
    MapCard => "map_card", "A card on the map has the keyboard.";
    SearchField => "search_field", "The search in the sidebar has the keyboard.";
    Note => "note", "A note in Focus has the keyboard, and isn't being edited.";
    NoteEditor => "note_editor", "A note is being edited.";
    WhileDraggingNoteBlock => "while_dragging_note_block", "While a block of a note is dragged by its handle.";
    NameField => "name_field", "A name is being typed, of a node or a kind of edge.";
    EdgesTable => "edges_table", "A row in the table of edges has the keyboard.";
    EdgePicker => "edge_picker", "The box for a new edge's kind or node has the keyboard.";
    MenuItems => "menu_items", "A menu is open, with its items to choose from.";
    Button => "button", "A button, a tree row or a card has the keyboard. Before the scope of the row or card.";
    Terminal => "terminal", "A terminal has the keyboard. Every other key goes to its program.";
    TerminalSearch => "terminal_search", "The terminal's search is open. Every other key changes what's searched for.";
    TerminalLinks => "terminal_links", "The terminal's links are numbered. A number opens its link.";
    EndedTerminal => "ended_terminal", "A terminal whose program has ended has the keyboard.";
    CommandPaletteField => "command_palette", "The command palette's field has the keyboard. Every other key changes what's looked for.";
}

impl KeyScope {
    pub fn from_config_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|scope| scope.config_name() == name)
    }

    /// The commands that work here. A key in this scope can only call one of these.
    pub fn runs(self) -> &'static [WindowCommand] {
        const WINDOW_WIDE: &[WindowCommand] = &[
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
        ];
        match self {
            KeyScope::Everywhere
            | KeyScope::WhileDraggingCardDot
            | KeyScope::WhileDraggingTreeRow
            | KeyScope::WhileMenuOpen
            | KeyScope::OutsideFields => WINDOW_WIDE,
            KeyScope::TreeRow => &[
                RenameNode,
                MoveTreeRowUp,
                MoveTreeRowDown,
                MoveTreeRowIntoRowAbove,
                MoveTreeRowOutOfParent,
            ],
            KeyScope::MapCard => &[RenameNode],
            KeyScope::SearchField => &[
                GoToNextSearchMatch,
                GoToPreviousSearchMatch,
                ClearOrLeaveSearch,
                UndoLastChange,
            ],
            KeyScope::Note => &[StartEditingNote],
            KeyScope::NoteEditor => &[
                StopEditingNote,
                ContinueNoteList,
                IndentNoteListItems,
                OutdentNoteListItems,
            ],
            KeyScope::WhileDraggingNoteBlock => &[CancelNoteBlockDrag],
            KeyScope::NameField => &[ConfirmName, CancelName],
            KeyScope::EdgesTable => &[
                MoveToEdgeRowAbove,
                MoveToEdgeRowBelow,
                RenameEdgeKind,
                CloseEdgesTable,
            ],
            KeyScope::EdgePicker => &[
                MarkNextEdgeChoice,
                MarkPreviousEdgeChoice,
                ChooseMarkedEdgeChoiceOrAddEdge,
                ChooseMarkedEdgeChoice,
                CloseEdgeChoicesOrTable,
                UndoLastChange,
            ],
            KeyScope::MenuItems => &[
                MarkNextMenuItem,
                MarkPreviousMenuItem,
                MarkFirstMenuItem,
                MarkLastMenuItem,
                ChooseMarkedMenuItem,
                CloseMenu,
            ],
            KeyScope::Button => &[PressButton],
            KeyScope::Terminal => &[
                CopyTerminalSelection,
                PasteIntoTerminal,
                ListTerminalLinks,
                SearchTerminal,
                ScrollTerminalPageUp,
                ScrollTerminalPageDown,
            ],
            KeyScope::TerminalSearch => &[
                GoToOlderTerminalMatch,
                GoToNewerTerminalMatch,
                CloseTerminalSearch,
            ],
            KeyScope::TerminalLinks => &[OpenTerminalLinkAnyway, CloseTerminalLinks],
            KeyScope::EndedTerminal => &[StartTerminalProgramAgain],
            KeyScope::CommandPaletteField => &[
                MarkNextCommandInPalette,
                MarkPreviousCommandInPalette,
                RunMarkedCommandInPalette,
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_runs_somewhere() {
        let homeless: Vec<_> = WindowCommand::ALL
            .iter()
            .filter(|command| {
                !KeyScope::ALL
                    .iter()
                    .any(|scope| scope.runs().contains(command))
            })
            .collect();
        assert!(homeless.is_empty(), "{homeless:?}");
    }

    #[test]
    fn names_go_back_to_their_scope() {
        for &scope in KeyScope::ALL {
            assert_eq!(KeyScope::from_config_name(scope.config_name()), Some(scope));
        }
    }
}
