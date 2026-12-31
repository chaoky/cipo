//! Keys from the user's `config.lua`, in the real window: they call the commands it names, and tips show them.

mod shop;

use cipo::ui::{KeyScope, Keyboard, WindowCommand};
use i_slint_backend_testing::mock_elapsed_time;
use shop::*;
use slint::{SharedString, platform::Key, platform::WindowEvent};

impl Shop {
    fn ctrl(&self, letter: &str) {
        let text: SharedString = Key::Control.into();
        self.send(WindowEvent::KeyPressed { text: text.clone() });
        self.write(letter);
        self.send(WindowEvent::KeyReleased { text });
        mock_elapsed_time(FRAME);
    }

    fn keys_for(&self, scope: KeyScope, command: WindowCommand) -> String {
        self.cipo().invoke_keys_for(scope, command).into()
    }
}

#[test]
fn a_key_from_the_config_calls_its_command_and_the_old_one_does_nothing() {
    let shop = open_with_keybinds_config(Some(
        r#"cipo.keymap.set("everywhere", "ctrl+p", "search.focus_field")
           cipo.keymap.del("everywhere", "ctrl+k")"#,
    ));
    shop.ctrl("k");
    assert_ne!(shop.cipo().get_keyboard(), Keyboard::Search);
    shop.ctrl("p");
    assert_eq!(shop.cipo().get_keyboard(), Keyboard::Search);
    assert_eq!(shop.cipo().get_problems(), "");
}

#[test]
fn tips_show_the_keys_the_config_gives() {
    let shop = open_with_keybinds_config(Some(
        r#"cipo.keymap.set("everywhere", "ctrl+p", "search.focus_field")
           cipo.keymap.del("everywhere", "ctrl+k")
           cipo.keymap.del("outside_fields", "ctrl+z")"#,
    ));
    let search = shop.keys_for(KeyScope::Everywhere, WindowCommand::FocusSearchField);
    assert_eq!(search, "Ctrl+P");
    let undo = shop.keys_for(KeyScope::OutsideFields, WindowCommand::UndoLastChange);
    assert_eq!(undo, "");
}

#[test]
fn a_mistake_in_the_config_is_shown_and_every_key_stays_as_it_was() {
    let shop = open_with_keybinds_config(Some(
        "cipo.keymap.del(\"everywhere\", \"ctrl+k\")\ncipo.keymap.set(\"everywhere\", \"ctrl+p\", \"search.go\")",
    ));
    let problems = shop.cipo().get_problems().to_string();
    assert!(
        problems.contains("config.lua:2: \"search.go\" isn't a command"),
        "{problems}"
    );
    shop.ctrl("k");
    assert_eq!(shop.cipo().get_keyboard(), Keyboard::Search);
}

#[test]
fn without_a_config_the_keys_are_the_ones_cipo_always_had() {
    let shop = open();
    let rename = shop.keys_for(KeyScope::OutsideFields, WindowCommand::RenameNode);
    assert_eq!(rename, "F2");
    shop.ctrl("k");
    assert_eq!(shop.cipo().get_keyboard(), Keyboard::Search);
}

#[test]
fn going_on_with_a_list_in_a_note_is_a_command_on_whatever_key_the_config_gives() {
    let shop = open_with_keybinds_config(Some(
        r#"cipo.keymap.set("note_editor", "ctrl+return", "note_editor.continue_list")
           cipo.keymap.del("note_editor", "return")"#,
    ));
    assert_eq!(shop.cipo().get_problems(), "");
    shop.edit("t");
    shop.keys(&[Key::Control, Key::Return]);
    assert_eq!(shop.cipo().get_draft(), "- [ ] One\n- [x] Two\n- [ ] ");
    shop.write("Three");
    // Enter is only a new line now.
    shop.keys(&[Key::Return]);
    assert_eq!(
        shop.cipo().get_draft(),
        "- [ ] One\n- [x] Two\n- [ ] Three\n"
    );
    let continue_list = shop.keys_for(KeyScope::NoteEditor, WindowCommand::ContinueNoteList);
    assert_eq!(continue_list, "Ctrl+Enter");
}
