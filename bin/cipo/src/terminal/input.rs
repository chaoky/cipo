//! What a key, a click or the wheel does in a terminal.

use super::keys;
use crate::keybinds::KeybindsForWindow;
use cipo_keybinds::{KeyScope, WindowCommand};
use rex_client::{Action, Button, CellPosition, Input, Key, Modifiers, Mouse};
use slint::language::{
    KeyEvent, KeyboardModifiers, PointerEvent, PointerEventButton, PointerEventKind,
};

#[derive(Debug, PartialEq)]
pub(super) enum TerminalAction {
    /// For the program. Shows the end of the output again, where the text appears.
    Type(Input),
    /// For the program.
    Send(Vec<Input>),
    Copy,
    Paste,
    /// Through the history, by rows. Up is negative.
    Scroll(isize),
    /// Starts a selection.
    Press,
    /// Extends it.
    Drag,
    /// Starts a new program.
    Restart,
    /// Lists the links on the screen.
    Links,
    /// Searches the history.
    Find,
}

/// What the terminal is up to.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Mode {
    /// The program is gone.
    pub ended: bool,
    /// The program wants the mouse for itself.
    pub mouse: bool,
    /// A full-screen program is running, so there is no history to move through.
    pub alternate: bool,
    pub rows: usize,
}

pub(super) fn key(
    event: &KeyEvent,
    down: bool,
    mode: Mode,
    keybinds: &KeybindsForWindow,
) -> Option<TerminalAction> {
    if mode.ended {
        let command = keybinds.command_for(KeyScope::EndedTerminal, event);
        let starts_again = command == Some(WindowCommand::StartTerminalProgramAgain);
        return (down && starts_again).then_some(TerminalAction::Restart);
    }
    if let Some(act) = shortcut(event, mode, keybinds) {
        return down.then_some(act);
    }
    let action = match (down, event.repeat) {
        (true, false) => Action::Press,
        (true, true) => Action::Repeat,
        (false, _) => Action::Release,
    };
    let key = Input::Key(keys::key(&event.text, mods(&event.modifiers), action)?);
    Some(if down {
        TerminalAction::Type(key)
    } else {
        TerminalAction::Send(vec![key])
    })
}

/// Text that an input method or a dead key put together, such as 日本 or ç. It's typed like a letter, with
/// no modifiers, and has no key to release.
pub(super) fn text_from_input_method(text: &str, mode: Mode) -> Option<TerminalAction> {
    if mode.ended {
        return None;
    }
    let key = keys::key(text, Modifiers::default(), Action::Press)?;
    Some(TerminalAction::Type(Input::Key(key)))
}

/// The keys the terminal keeps from its program, as other terminals do: the commands that the keybind layer
/// says they call. Scrolling is left to a full-screen program, which has no history to move through.
fn shortcut(event: &KeyEvent, mode: Mode, keybinds: &KeybindsForWindow) -> Option<TerminalAction> {
    let page = mode.rows.max(2) as isize - 1;
    match keybinds.command_for(KeyScope::Terminal, event)? {
        WindowCommand::CopyTerminalSelection => Some(TerminalAction::Copy),
        WindowCommand::PasteIntoTerminal => Some(TerminalAction::Paste),
        WindowCommand::ListTerminalLinks => Some(TerminalAction::Links),
        WindowCommand::SearchTerminal => Some(TerminalAction::Find),
        WindowCommand::ScrollTerminalPageUp if !mode.alternate => {
            Some(TerminalAction::Scroll(-page))
        }
        WindowCommand::ScrollTerminalPageDown if !mode.alternate => {
            Some(TerminalAction::Scroll(page))
        }
        _ => None,
    }
}

/// Follows the mouse from one event to the next.
#[derive(Default)]
pub(super) struct Pointer {
    held: Option<Button>,
    cell: Option<(u16, u16)>,
}

impl Pointer {
    pub(super) fn follow(
        &mut self,
        event: &PointerEvent,
        place: CellPosition,
        mode: Mode,
    ) -> Option<TerminalAction> {
        let moved = self.cell.replace(place.cell) != Some(place.cell);
        let pressed = button(event.button);
        let mods = mods(&event.modifiers);
        let mouse = match event.kind {
            PointerEventKind::Down => {
                self.held = pressed;
                Mouse::Down(pressed?, place, mods)
            }
            PointerEventKind::Up | PointerEventKind::Cancel => {
                let held = self.held.take();
                Mouse::Up(pressed.or(held)?, place, mods)
            }
            _ => Mouse::Move(self.held, place, mods),
        };
        // Shift selects text even in a program that wants the mouse.
        if mode.mouse && !mods.shift {
            let news = moved || !matches!(mouse, Mouse::Move(..));
            return news.then(|| TerminalAction::Send(vec![Input::Mouse(mouse)]));
        }
        select(mouse)
    }
}

fn select(mouse: Mouse) -> Option<TerminalAction> {
    match mouse {
        Mouse::Down(Button::Left, ..) => Some(TerminalAction::Press),
        Mouse::Move(Some(Button::Left), ..) => Some(TerminalAction::Drag),
        _ => None,
    }
}

/// One notch of a mouse wheel is 60 and moves three rows.
const WHEEL_STEP: f32 = 20.;

/// Whole steps out of small distances. Up is negative, towards older output.
#[derive(Default)]
pub(super) struct Wheel(f32);

impl Wheel {
    pub(super) fn turn(&mut self, distance: f32) -> isize {
        self.0 += distance;
        let steps = (self.0 / WHEEL_STEP).trunc();
        self.0 -= steps * WHEEL_STEP;
        -steps as isize
    }
}

pub(super) fn wheel(
    steps: isize,
    place: CellPosition,
    modifiers: &KeyboardModifiers,
    mode: Mode,
) -> Option<TerminalAction> {
    let (down, count) = (steps > 0, steps.unsigned_abs());
    if count == 0 {
        None
    } else if mode.mouse && !modifiers.shift {
        let step = Input::Wheel {
            down,
            place,
            mods: mods(modifiers),
        };
        Some(TerminalAction::Send(vec![step; count]))
    } else if mode.alternate {
        Some(TerminalAction::Send(vec![arrow(down); count].concat()))
    } else {
        Some(TerminalAction::Scroll(steps))
    }
}

/// What the wheel does in a full-screen program without mouse support, as in other terminals.
fn arrow(down: bool) -> [Input; 2] {
    [Action::Press, Action::Release].map(|action| {
        Input::Key(Key {
            name: Some(if down { "arrow_down" } else { "arrow_up" }),
            text: String::new(),
            mods: Modifiers::default(),
            action,
        })
    })
}

fn mods(modifiers: &KeyboardModifiers) -> Modifiers {
    Modifiers {
        shift: modifiers.shift,
        ctrl: modifiers.control,
        alt: modifiers.alt,
        logo: modifiers.meta,
    }
}

fn button(button: PointerEventButton) -> Option<Button> {
    match button {
        PointerEventButton::Left => Some(Button::Left),
        PointerEventButton::Middle => Some(Button::Middle),
        PointerEventButton::Right => Some(Button::Right),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::platform::Key as Named;

    const SHELL: Mode = Mode {
        ended: false,
        mouse: false,
        alternate: false,
        rows: 24,
    };
    const EDITOR: Mode = Mode {
        alternate: true,
        ..SHELL
    };
    const CLAUDE: Mode = Mode {
        mouse: true,
        ..EDITOR
    };

    /// With the default keys.
    fn key(event: &KeyEvent, down: bool, mode: Mode) -> Option<TerminalAction> {
        super::key(event, down, mode, &KeybindsForWindow::default())
    }

    fn typed(text: impl Into<char>, shift: bool, control: bool) -> KeyEvent {
        let mut event = KeyEvent::default();
        event.text = text.into().to_string().into();
        event.modifiers.shift = shift;
        event.modifiers.control = control;
        event
    }

    fn pointer(kind: PointerEventKind, shift: bool) -> PointerEvent {
        let mut event = PointerEvent::default();
        event.kind = kind;
        event.button = match kind {
            PointerEventKind::Move => PointerEventButton::Other,
            _ => PointerEventButton::Left,
        };
        event.modifiers.shift = shift;
        event
    }

    fn at(col: u16) -> CellPosition {
        CellPosition {
            cell: (col, 0),
            pixel: (0, 0),
        }
    }

    #[test]
    fn text_from_an_input_method_is_typed_like_a_letter() {
        let typed = |text| match text_from_input_method(text, SHELL) {
            Some(TerminalAction::Type(Input::Key(key))) => (key.name, key.text, key.action),
            other => panic!("{other:?}"),
        };
        assert_eq!(typed("日本"), (None, "日本".into(), Action::Press));
        assert_eq!(typed("ç"), (None, "ç".into(), Action::Press));
        let ended = Mode {
            ended: true,
            ..SHELL
        };
        assert_eq!(text_from_input_method("日本", ended), None);
    }

    #[test]
    fn copy_and_paste_leave_ctrl_c_to_the_program() {
        assert_eq!(
            key(&typed('C', true, true), true, SHELL),
            Some(TerminalAction::Copy)
        );
        assert_eq!(
            key(&typed('O', true, true), true, CLAUDE),
            Some(TerminalAction::Links)
        );
        assert_eq!(
            key(&typed('F', true, true), true, CLAUDE),
            Some(TerminalAction::Find)
        );
        assert_eq!(key(&typed('C', true, true), false, SHELL), None);
        assert_eq!(
            key(&typed('V', true, true), true, SHELL),
            Some(TerminalAction::Paste)
        );
        let interrupt = key(&typed('c', false, true), true, SHELL);
        assert!(matches!(interrupt, Some(TerminalAction::Type(_))));
    }

    #[test]
    fn the_keys_are_the_ones_the_config_gives() {
        let mut keybinds = cipo_keybinds::Keybinds::default();
        keybinds.unbind_by_name("terminal", "ctrl+shift+c").unwrap();
        keybinds
            .bind_by_name("terminal", "alt+c", "terminal.copy_selection")
            .unwrap();
        let keybinds = KeybindsForWindow {
            keybinds: std::rc::Rc::new(keybinds),
            config_mistake: None,
        };
        let mut alt_c = typed('c', false, false);
        alt_c.modifiers.alt = true;
        assert_eq!(
            super::key(&alt_c, true, SHELL, &keybinds),
            Some(TerminalAction::Copy)
        );
        let ctrl_shift_c = super::key(&typed('C', true, true), true, SHELL, &keybinds);
        assert!(matches!(ctrl_shift_c, Some(TerminalAction::Type(_))));
    }

    #[test]
    fn pages_move_through_the_history_if_there_is_one() {
        let up = typed(Named::PageUp, true, false);
        assert_eq!(key(&up, true, SHELL), Some(TerminalAction::Scroll(-23)));
        assert!(matches!(
            key(&up, true, EDITOR),
            Some(TerminalAction::Type(_))
        ));
    }

    #[test]
    fn an_ended_program_only_takes_enter() {
        let ended = Mode {
            ended: true,
            ..SHELL
        };
        let enter = typed(Named::Return, false, false);
        assert_eq!(key(&enter, true, ended), Some(TerminalAction::Restart));
        assert_eq!(key(&enter, false, ended), None);
        assert_eq!(key(&typed('a', false, false), true, ended), None);
    }

    #[test]
    fn the_mouse_selects_unless_the_program_wants_it() {
        use PointerEventKind::{Down, Move, Up};
        let run = |mode, shift| {
            let mut mouse = Pointer::default();
            let mut follow = |kind, col| mouse.follow(&pointer(kind, shift), at(col), mode);
            [
                follow(Down, 1),
                follow(Move, 1),
                follow(Move, 2),
                follow(Up, 2),
                follow(Move, 3),
            ]
        };
        let selected = [
            Some(TerminalAction::Press),
            Some(TerminalAction::Drag),
            Some(TerminalAction::Drag),
            None,
            None,
        ];
        assert_eq!(run(SHELL, false), selected);
        assert_eq!(run(CLAUDE, true), selected);
        // Moving within a cell is no news to a program.
        let sent = run(CLAUDE, false).map(|act| matches!(act, Some(TerminalAction::Send(_))));
        assert_eq!(sent, [true, false, true, true, true]);
    }

    #[test]
    fn small_turns_of_the_wheel_add_up() {
        let mut wheel = Wheel::default();
        assert_eq!([15., 15., -30., 60.].map(|d| wheel.turn(d)), [0, -1, 1, -3]);
    }

    #[test]
    fn the_wheel_goes_where_it_is_of_use() {
        let turn = |mode| wheel(-2, at(0), &KeyboardModifiers::default(), mode);
        assert_eq!(turn(SHELL), Some(TerminalAction::Scroll(-2)));
        let count = |act| match act {
            Some(TerminalAction::Send(inputs)) => inputs.len(),
            _ => 0,
        };
        // Down and up again for each arrow key.
        assert_eq!((count(turn(EDITOR)), count(turn(CLAUDE))), (4, 2));
    }
}
