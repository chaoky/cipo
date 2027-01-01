//! Copies that programs in a terminal make, as Claude Code's `/copy` and Neovim's yank do with OSC 52. Rex tells
//! of each one, and this decides whether it goes on the computer's clipboard.
//!
//! - Only the terminal that's open in Focus can copy. That's the one the user is working in, so a copy there is
//!   one they asked for. A program in a terminal they can't see, such as a dev server or an agent that's left to
//!   work, never changes the clipboard behind their back. The bar says it tried.
//! - `config.lua`'s `cipo.clipboard.programs_can_copy` turns copies off altogether, and
//!   `clipboard.toggle_copies_from_programs` turns them off or on until Cipó closes.
//! - A copy that went on the clipboard is confirmed by a quiet note at the bottom right, unless
//!   `cipo.clipboard.show_when_a_program_copies` is off. So is turning copies on or off.

use crate::{model::Model, update::Effect};
use cipo_keybinds::ProgramClipboardSettings;

/// What the window knows of program copies, for as long as it's open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProgramClipboard {
    /// From `config.lua`, as the toggle has changed it since.
    pub settings: ProgramClipboardSettings,
    /// The latest quiet note, if there has been one. The window shows it for a moment from when its number
    /// changes.
    pub latest_note: Option<ProgramClipboardNote>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProgramClipboardNote {
    /// One more with each note, so that the same words again are shown again.
    pub number: u64,
    pub words: String,
}

/// What came of a copy that a node's program made, as the connection to Rex passes it on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopiedTextFromProgram {
    /// The whole text.
    Read(String),
    /// Its terminal wasn't the one on the screen, so the copy wasn't even read from Rex.
    NotReadBecauseItsTerminalIsNotOnScreen,
    /// It was on the screen, but Rex couldn't give the text, for this reason.
    CouldNotBeRead(String),
}

/// A program copied text. Only what the user can see copying reaches the clipboard.
pub(crate) fn program_copied_text(
    model: &mut Model,
    node: &str,
    copied: CopiedTextFromProgram,
) -> Vec<Effect> {
    let title = title_of(model, node).to_owned();
    let is_open_in_focus = model.focus && model.selected.as_deref() == Some(node);
    let text = match copied {
        // The user may also have gone to another node while the copy was on its way.
        CopiedTextFromProgram::NotReadBecauseItsTerminalIsNotOnScreen => {
            model.problems.refused = Some(not_on_screen(&title));
            return vec![];
        }
        _ if !is_open_in_focus => {
            model.problems.refused = Some(not_on_screen(&title));
            return vec![];
        }
        CopiedTextFromProgram::CouldNotBeRead(reason) => {
            model.problems.refused = Some(format!(
                "\"{title}\" copied text, but it didn't reach the clipboard: {reason}."
            ));
            return vec![];
        }
        CopiedTextFromProgram::Read(text) => text,
    };
    // An empty copy is how some programs clear the clipboard. Cipó leaves it as it is.
    if text.is_empty() {
        return vec![];
    }
    let settings = model.program_clipboard.settings;
    if !settings.programs_can_copy_to_clipboard {
        note(
            &mut model.program_clipboard,
            "Not copied: programs can't copy to the clipboard now".into(),
        );
        return vec![];
    }
    if settings.show_confirmation_when_a_program_copies {
        note(&mut model.program_clipboard, copied_words(&text));
    }
    vec![Effect::PutOnClipboard(text)]
}

/// Turns copies from programs off or on, until the window closes.
pub(crate) fn toggle_program_copies(model: &mut Model) {
    let clipboard = &mut model.program_clipboard;
    let can_copy = !clipboard.settings.programs_can_copy_to_clipboard;
    clipboard.settings.programs_can_copy_to_clipboard = can_copy;
    let words = if can_copy {
        "Programs can copy to the clipboard"
    } else {
        "Programs can't copy to the clipboard"
    };
    note(clipboard, words.into());
}

fn not_on_screen(title: &str) -> String {
    format!(
        "\"{title}\" copied text while its terminal wasn't open, so the clipboard stayed as it was. Only the \
         terminal open in Focus can copy."
    )
}

fn note(clipboard: &mut ProgramClipboard, words: String) {
    let number = clipboard
        .latest_note
        .as_ref()
        .map_or(1, |note| note.number + 1);
    clipboard.latest_note = Some(ProgramClipboardNote { number, words });
}

/// How much was copied, in words that fit a small note: "Copied 3 lines" or "Copied 12 characters". The text
/// itself isn't shown, because a copy can be a password or a key, and the screen may be shared.
fn copied_words(text: &str) -> String {
    let text = text.trim_end_matches('\n');
    let (lines, characters) = (text.lines().count(), text.chars().count());
    match (lines, characters) {
        (0 | 1, 1) => "Copied 1 character".into(),
        (0 | 1, characters) => format!("Copied {characters} characters"),
        (lines, _) => format!("Copied {lines} lines"),
    }
}

fn title_of<'a>(model: &'a Model, node: &'a str) -> &'a str {
    model.project.node(node).map_or(node, |node| &node.title)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::{Message, tests::sample, update};
    use crate::{ConnectionNews, CopiedTextFromProgram::*};

    fn copies(model: &mut Model, node: &str, copied: CopiedTextFromProgram) -> Vec<Effect> {
        let news = ConnectionNews::ProgramCopiedText {
            node: node.into(),
            copied,
        };
        update(model, Message::News(news))
    }

    fn put_on_clipboard(effects: &[Effect]) -> Vec<&str> {
        let put = effects.iter().filter_map(|effect| match effect {
            Effect::PutOnClipboard(text) => Some(text.as_str()),
            _ => None,
        });
        put.collect()
    }

    fn note_words(model: &Model) -> Option<&str> {
        let note = model.program_clipboard.latest_note.as_ref();
        note.map(|note| note.words.as_str())
    }

    #[test]
    fn the_terminal_open_in_focus_copies_to_the_clipboard_with_a_note() {
        let mut model = sample();
        update(&mut model, Message::Open("dev".into()));
        let effects = copies(&mut model, "dev", Read("npm run dev".into()));
        assert_eq!(put_on_clipboard(&effects), ["npm run dev"]);
        assert_eq!(note_words(&model), Some("Copied 11 characters"));
        assert_eq!(model.problems.refused, None);
    }

    #[test]
    fn a_terminal_that_is_not_open_never_reaches_the_clipboard() {
        let mut model = sample();
        update(&mut model, Message::Open("pay".into()));
        let effects = copies(&mut model, "dev", NotReadBecauseItsTerminalIsNotOnScreen);
        assert!(put_on_clipboard(&effects).is_empty());
        let refused = model.problems.refused.clone().unwrap();
        assert!(
            refused.contains("while its terminal wasn't open"),
            "{refused}"
        );
        // Nor does text that was read as the user went elsewhere.
        update(&mut model, Message::SwitchView);
        let effects = copies(&mut model, "pay", Read("late".into()));
        assert!(put_on_clipboard(&effects).is_empty());
        assert_eq!(note_words(&model), None);
    }

    #[test]
    fn with_copies_turned_off_nothing_is_copied_and_the_note_says_why() {
        let mut model = sample();
        update(&mut model, Message::Open("dev".into()));
        update(&mut model, Message::ToggleProgramCopiesToClipboard);
        assert_eq!(
            note_words(&model),
            Some("Programs can't copy to the clipboard")
        );
        let effects = copies(&mut model, "dev", Read("x".into()));
        assert!(put_on_clipboard(&effects).is_empty());
        assert_eq!(
            note_words(&model),
            Some("Not copied: programs can't copy to the clipboard now")
        );
        update(&mut model, Message::ToggleProgramCopiesToClipboard);
        let effects = copies(&mut model, "dev", Read("x".into()));
        assert_eq!(put_on_clipboard(&effects), ["x"]);
    }

    #[test]
    fn without_the_confirmation_a_copy_is_quiet() {
        let mut model = sample();
        model
            .program_clipboard
            .settings
            .show_confirmation_when_a_program_copies = false;
        update(&mut model, Message::Open("dev".into()));
        let effects = copies(&mut model, "dev", Read("x".into()));
        assert_eq!(put_on_clipboard(&effects), ["x"]);
        assert_eq!(note_words(&model), None);
    }

    #[test]
    fn a_copy_that_rex_could_not_give_is_in_the_bar() {
        let mut model = sample();
        update(&mut model, Message::Open("dev".into()));
        let effects = copies(
            &mut model,
            "dev",
            CouldNotBeRead("Rex no longer has the copy".into()),
        );
        assert!(put_on_clipboard(&effects).is_empty());
        let refused = model.problems.refused.unwrap();
        assert!(refused.ends_with("didn't reach the clipboard: Rex no longer has the copy."));
    }

    #[test]
    fn an_empty_copy_leaves_the_clipboard_as_it_is() {
        let mut model = sample();
        update(&mut model, Message::Open("dev".into()));
        assert!(copies(&mut model, "dev", Read(String::new())).is_empty());
    }

    #[test]
    fn says_how_much_was_copied_without_the_text() {
        assert_eq!(copied_words("a"), "Copied 1 character");
        assert_eq!(copied_words("npm run dev"), "Copied 11 characters");
        assert_eq!(copied_words("one\ntwo\nthree\n"), "Copied 3 lines");
        // A line with its end is one line.
        assert_eq!(copied_words("sk-secret\n"), "Copied 9 characters");
    }

    #[test]
    fn each_note_has_a_new_number() {
        let mut clipboard = ProgramClipboard::default();
        note(&mut clipboard, "Copied 1 character".into());
        note(&mut clipboard, "Copied 1 character".into());
        assert_eq!(clipboard.latest_note.map(|note| note.number), Some(2));
    }
}
