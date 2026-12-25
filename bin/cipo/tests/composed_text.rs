//! Letters that no single key types: an accent from a dead key, or text that an input method (IME) puts
//! together. They have to reach terminals and both editors of a note, in the real window on Slint's
//! testing backend.
//!
//! A dead key on its own sends Slint nothing. Its accent comes with the next key, as one letter. An input
//! method first shows what it's composing and then types the result in one go, which Slint gives only to
//! a text field.

mod shop;

use cipo::Message;
use i_slint_backend_testing::{ElementHandle, mock_elapsed_time};
use shop::*;
use slint::{
    LogicalPosition,
    platform::{Key, WindowEvent},
};
use std::{cell::RefCell, fs, rc::Rc};

#[test]
fn an_accent_from_a_dead_key_reaches_a_terminal_as_one_letter() {
    let (shop, typed) = open_terminal();
    // Some systems send the letter and its accent as two code points. Slint joins them.
    press_one_key(&shop, "e\u{301}");
    press_one_key(&shop, "ç");
    assert_eq!(typed.typed_keys(), ["é", "ç"]);
}

#[test]
fn text_from_an_input_method_reaches_a_terminal_once_it_is_done() {
    let (shop, typed) = open_terminal();
    shop.compose_with_input_method("にほ");
    assert!(
        typed.everything().is_empty(),
        "nothing is typed while it's composed"
    );
    assert_eq!(terminal_keyboard(&shop).accessible_value().unwrap(), "にほ");

    shop.commit_from_input_method("日本");
    shop.commit_from_input_method("語");
    assert_eq!(typed.texts_from_input_method(), ["日本", "語"]);
    assert!(typed.typed_keys().is_empty());
    assert_eq!(terminal_keyboard(&shop).accessible_value().unwrap(), "");
}

#[test]
fn keys_still_reach_a_terminal_that_takes_the_keyboard_for_an_input_method() {
    let (shop, typed) = open_terminal();
    shop.write("ls");
    shop.keys(&[Key::Return]);
    assert_eq!(typed.typed_keys(), ["l", "s", "\n"]);
}

#[test]
fn an_accent_composed_in_the_source_of_a_note_is_saved() {
    let shop = open();
    shop.edit("b");
    shop.write(" ");
    shop.compose_with_input_method("~");
    assert_eq!(shop.cipo().get_draft(), "First\n\nSecond ");
    shop.commit_from_input_method("ã");
    shop.write("o");
    // The same accent from a dead key.
    shop.write(" ");
    press_one_key(&shop, "e\u{301}");
    mock_elapsed_time(SAVED);
    assert_eq!(shop.body("b"), "First\n\nSecond ão é");
}

#[test]
fn text_composed_in_a_block_edited_in_place_is_kept() {
    let shop = open();
    shop.app.send(Message::Open("b".into()));
    mock_elapsed_time(FRAME);
    let first_block = ElementHandle::find_by_element_type_name(shop.app.window(), "StyledText")
        .next()
        .unwrap();
    let (at, size) = (first_block.absolute_position(), first_block.size());
    let middle = LogicalPosition::new(at.x + 20., at.y + size.height / 2.);
    shop.click(middle);
    shop.click(middle);
    assert!(
        shop.cipo().get_block_line() >= 0,
        "the block is edited in place"
    );

    shop.compose_with_input_method("´");
    shop.commit_from_input_method("é");
    shop.write("s ç");
    shop.keys(&[Key::Return]);
    mock_elapsed_time(FRAME);
    assert_eq!(shop.body("b"), "Firstés ç\n\nSecond");
}

/// A terminal in Focus, without Rex, and what reaches it.
fn open_terminal() -> (Shop, Typed) {
    let shop = open();
    let text = "+++\nkind = \"terminal\"\ntitle = \"Shell\"\n+++\n";
    fs::write(shop.file("s"), text).unwrap();
    shop.reload();
    shop.app.send(Message::Open("s".into()));
    mock_elapsed_time(FRAME);
    let typed = Typed::default();
    let cipo = shop.cipo();
    let keys = typed.0.clone();
    cipo.on_screen_key(move |event, down| {
        if down {
            keys.borrow_mut().push(Arrived::Key(event.text.into()));
        }
    });
    let composed = typed.0.clone();
    cipo.on_screen_text_from_input_method(move |text| {
        composed
            .borrow_mut()
            .push(Arrived::FromInputMethod(text.into()));
    });
    (shop, typed)
}

/// The key after a dead key, which brings the accent with it.
fn press_one_key(shop: &Shop, text: &str) {
    shop.send(WindowEvent::KeyPressed { text: text.into() });
    shop.send(WindowEvent::KeyReleased { text: text.into() });
    mock_elapsed_time(FRAME);
}

fn terminal_keyboard(shop: &Shop) -> ElementHandle {
    shop.find("Keyboard of the terminal of Shell").unwrap()
}

#[derive(Clone, Debug, PartialEq)]
enum Arrived {
    Key(String),
    FromInputMethod(String),
}

/// What reached the terminal, in order.
#[derive(Clone, Default)]
struct Typed(Rc<RefCell<Vec<Arrived>>>);

impl Typed {
    fn everything(&self) -> Vec<Arrived> {
        self.0.borrow().clone()
    }

    fn typed_keys(&self) -> Vec<String> {
        let keys = self.everything().into_iter();
        keys.filter_map(|arrived| match arrived {
            Arrived::Key(text) => Some(text),
            Arrived::FromInputMethod(_) => None,
        })
        .collect()
    }

    fn texts_from_input_method(&self) -> Vec<String> {
        let texts = self.everything().into_iter();
        texts
            .filter_map(|arrived| match arrived {
                Arrived::FromInputMethod(text) => Some(text),
                Arrived::Key(_) => None,
            })
            .collect()
    }
}
