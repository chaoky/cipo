//! The command palette in the real window: it opens by its key or from the sidebar, finds a command by typing, runs it
//! as its key would, and shows the keys that `config.lua` gives.

mod shop;

use cipo::{Message, ui::WindowCommand};
use i_slint_backend_testing::mock_elapsed_time;
use shop::*;
use slint::{
    ComponentHandle, LogicalSize, Model, SharedString, platform::Key, platform::WindowEvent,
};

impl Shop {
    /// Holds the keys down while the letter is typed.
    fn held_while_typing(&self, held: &[Key], letter: &str) {
        let text = |key: &Key| SharedString::from(*key);
        for key in held {
            self.send(WindowEvent::KeyPressed { text: text(key) });
        }
        self.write(letter);
        for key in held.iter().rev() {
            self.send(WindowEvent::KeyReleased { text: text(key) });
        }
        mock_elapsed_time(FRAME);
    }

    fn press_command_palette_key(&self) {
        self.held_while_typing(&[Key::Control, Key::Shift], "P");
    }

    fn command_palette_is_open(&self) -> bool {
        self.find("Command palette").is_some()
    }

    /// What the palette lists for what's typed, by title, with their keys.
    fn command_palette_rows(&self, typed: &str) -> Vec<(String, Vec<String>)> {
        let rows = self.cipo().invoke_command_palette_rows(typed.into());
        rows.iter()
            .map(|row| {
                let keys = row.keys.iter().map(String::from).collect();
                (row.title.into(), keys)
            })
            .collect()
    }
}

#[test]
fn its_key_opens_it_and_return_runs_the_command_typed() {
    let shop = open();
    shop.press_command_palette_key();
    assert!(shop.command_palette_is_open());
    shop.write("settings");
    shop.keys(&[Key::Return]);
    assert!(!shop.command_palette_is_open());
    assert!(
        shop.find("Settings card").is_some(),
        "the settings are open"
    );
}

#[test]
fn escape_and_its_key_again_close_it() {
    let shop = open();
    shop.press_command_palette_key();
    shop.keys(&[Key::Escape]);
    assert!(!shop.command_palette_is_open());
    shop.press_command_palette_key();
    shop.press_command_palette_key();
    assert!(!shop.command_palette_is_open());
}

#[test]
fn the_button_at_the_foot_of_the_sidebar_opens_it() {
    let shop = open();
    shop.click_on("Commands");
    assert!(shop.command_palette_is_open());
}

#[test]
fn a_command_that_cannot_run_now_leaves_it_open() {
    let shop = open();
    shop.app.send(Message::Deselect);
    mock_elapsed_time(FRAME);
    shop.press_command_palette_key();
    shop.write("rename");
    shop.keys(&[Key::Return]);
    assert!(
        shop.command_palette_is_open(),
        "nothing is selected to rename"
    );
    assert!(!shop.cipo().get_naming());
}

#[test]
fn down_marks_the_next_command_and_rename_renames_the_selected_node() {
    let shop = open();
    shop.app.send(Message::Select("b".into()));
    mock_elapsed_time(FRAME);
    shop.press_command_palette_key();
    shop.write("selected node");
    let rows = shop.command_palette_rows("selected node");
    assert_eq!(rows[0].0, "Rename the selected node");
    shop.keys(&[Key::DownArrow]);
    shop.keys(&[Key::UpArrow]);
    shop.keys(&[Key::Return]);
    assert!(shop.cipo().get_naming());
}

#[test]
fn the_command_run_last_comes_first_next_time() {
    let shop = open();
    shop.press_command_palette_key();
    shop.write("table of edges");
    shop.keys(&[Key::Return]);
    assert_eq!(
        shop.command_palette_rows("")[0].0,
        "Open or close the table of edges"
    );
}

#[test]
fn rows_show_the_keys_of_config_lua_and_its_key_can_change_too() {
    let shop = open_with_keybinds_config(Some(
        r#"cipo.keymap.set("everywhere", "ctrl+alt+s", "settings.toggle")
           cipo.keymap.del("everywhere", "ctrl+,")
           cipo.keymap.set("everywhere", "ctrl+alt+p", "command_palette.toggle")
           cipo.keymap.del("everywhere", "ctrl+shift+p")"#,
    ));
    assert_eq!(shop.cipo().get_problems(), "");
    let settings = &shop.command_palette_rows("settings")[0];
    assert_eq!(settings.1, ["Ctrl+Alt+S"]);
    shop.press_command_palette_key();
    assert!(!shop.command_palette_is_open());
    shop.held_while_typing(&[Key::Control, Key::Alt], "p");
    assert!(shop.command_palette_is_open());
    let keys = shop.cipo().invoke_keys_for(
        cipo::ui::KeyScope::Everywhere,
        WindowCommand::ToggleCommandPalette,
    );
    assert_eq!(keys, "Ctrl+Alt+P");
}

#[test]
fn it_stays_inside_the_smallest_window() {
    let shop = open();
    let (width, height) = (560., 320.);
    shop.app
        .window()
        .window()
        .set_size(LogicalSize::new(width, height));
    mock_elapsed_time(FRAME);
    shop.press_command_palette_key();
    let card = shop.find("Command palette").expect("the palette is open");
    let (top, left) = (card.absolute_position().y, card.absolute_position().x);
    let (bottom, right) = (top + card.size().height, left + card.size().width);
    assert!(top >= 0. && bottom <= height, "{top} to {bottom}");
    assert!(left >= 0. && right <= width, "{left} to {right}");
}
