//! What a key, a click or the wheel does in a terminal.

use super::keys;
use rex::{Action, Button, Input, Key, Mods, Mouse, Place};
use slint::{
    language::{KeyEvent, KeyboardModifiers, PointerEvent, PointerEventButton, PointerEventKind},
    platform::Key as Named,
};

#[derive(Debug, PartialEq)]
pub enum Act {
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
}

/// What the terminal is up to.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mode {
    /// The program is gone.
    pub ended: bool,
    /// There's only what it has printed before.
    pub read_only: bool,
    /// The program wants the mouse for itself.
    pub mouse: bool,
    /// A full-screen program is running, so there is no history to move through.
    pub alternate: bool,
    pub rows: usize,
}

pub fn key(event: &KeyEvent, down: bool, mode: Mode) -> Option<Act> {
    if mode.read_only {
        return read(event, mode).filter(|_| down);
    }
    if mode.ended {
        return (down && keys::is(&event.text, Named::Return)).then_some(Act::Restart);
    }
    if let Some(act) = shortcut(event, mode) {
        return down.then_some(act);
    }
    let action = match (down, event.repeat) {
        (true, false) => Action::Press,
        (true, true) => Action::Repeat,
        (false, _) => Action::Release,
    };
    let key = Input::Key(keys::key(&event.text, mods(&event.modifiers), action)?);
    Some(if down {
        Act::Type(key)
    } else {
        Act::Send(vec![key])
    })
}

/// Further than any history goes.
const FAR: isize = 1 << 40;

/// Nothing can be typed, so the keys that move need no Shift.
fn read(event: &KeyEvent, mode: Mode) -> Option<Act> {
    let is = |key| keys::is(&event.text, key);
    match shortcut(event, mode) {
        Some(Act::Paste) => None,
        Some(act) => Some(act),
        None if is(Named::PageUp) => Some(Act::Scroll(-page(mode))),
        None if is(Named::PageDown) => Some(Act::Scroll(page(mode))),
        None if is(Named::Home) => Some(Act::Scroll(-FAR)),
        None if is(Named::End) => Some(Act::Scroll(FAR)),
        None => None,
    }
}

fn page(mode: Mode) -> isize {
    mode.rows.max(2) as isize - 1
}

/// The keys other terminals keep for themselves too.
fn shortcut(event: &KeyEvent, mode: Mode) -> Option<Act> {
    let (shift, ctrl) = (event.modifiers.shift, event.modifiers.control);
    let is = |key| keys::is(&event.text, key);
    let page = page(mode);
    match event.text.to_lowercase().as_str() {
        "c" if ctrl && shift => Some(Act::Copy),
        "v" if ctrl && shift => Some(Act::Paste),
        _ if shift && is(Named::Insert) => Some(Act::Paste),
        _ if shift && !mode.alternate && is(Named::PageUp) => Some(Act::Scroll(-page)),
        _ if shift && !mode.alternate && is(Named::PageDown) => Some(Act::Scroll(page)),
        _ => None,
    }
}

/// Follows the mouse from one event to the next.
#[derive(Default)]
pub struct Pointer {
    held: Option<Button>,
    cell: Option<(u16, u16)>,
}

impl Pointer {
    pub fn follow(&mut self, event: &PointerEvent, place: Place, mode: Mode) -> Option<Act> {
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
            return news.then(|| Act::Send(vec![Input::Mouse(mouse)]));
        }
        select(mouse)
    }
}

fn select(mouse: Mouse) -> Option<Act> {
    match mouse {
        Mouse::Down(Button::Left, ..) => Some(Act::Press),
        Mouse::Move(Some(Button::Left), ..) => Some(Act::Drag),
        _ => None,
    }
}

/// One notch of a mouse wheel is 60 and moves three rows.
const WHEEL_STEP: f32 = 20.;

/// Whole steps out of small distances. Up is negative, towards older output.
#[derive(Default)]
pub struct Wheel(f32);

impl Wheel {
    pub fn turn(&mut self, distance: f32) -> isize {
        self.0 += distance;
        let steps = (self.0 / WHEEL_STEP).trunc();
        self.0 -= steps * WHEEL_STEP;
        -steps as isize
    }
}

pub fn wheel(steps: isize, place: Place, modifiers: &KeyboardModifiers, mode: Mode) -> Option<Act> {
    let (down, count) = (steps > 0, steps.unsigned_abs());
    if count == 0 {
        None
    } else if mode.mouse && !modifiers.shift {
        let step = Input::Wheel {
            down,
            place,
            mods: mods(modifiers),
        };
        Some(Act::Send(vec![step; count]))
    } else if mode.alternate {
        Some(Act::Send(vec![arrow(down); count].concat()))
    } else {
        Some(Act::Scroll(steps))
    }
}

/// What the wheel does in a full-screen program without mouse support, as in other terminals.
fn arrow(down: bool) -> [Input; 2] {
    [Action::Press, Action::Release].map(|action| {
        Input::Key(Key {
            name: Some(if down { "arrow_down" } else { "arrow_up" }),
            text: String::new(),
            mods: Mods::default(),
            action,
        })
    })
}

fn mods(modifiers: &KeyboardModifiers) -> Mods {
    Mods {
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

    const SHELL: Mode = Mode {
        ended: false,
        read_only: false,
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

    fn at(col: u16) -> Place {
        Place {
            cell: (col, 0),
            pixel: (0, 0),
        }
    }

    #[test]
    fn copy_and_paste_leave_ctrl_c_to_the_program() {
        assert_eq!(key(&typed('C', true, true), true, SHELL), Some(Act::Copy));
        assert_eq!(key(&typed('C', true, true), false, SHELL), None);
        assert_eq!(key(&typed('V', true, true), true, SHELL), Some(Act::Paste));
        let interrupt = key(&typed('c', false, true), true, SHELL);
        assert!(matches!(interrupt, Some(Act::Type(_))));
    }

    #[test]
    fn pages_move_through_the_history_if_there_is_one() {
        let up = typed(Named::PageUp, true, false);
        assert_eq!(key(&up, true, SHELL), Some(Act::Scroll(-23)));
        assert!(matches!(key(&up, true, EDITOR), Some(Act::Type(_))));
    }

    #[test]
    fn an_ended_program_only_takes_enter() {
        let ended = Mode {
            ended: true,
            ..SHELL
        };
        let enter = typed(Named::Return, false, false);
        assert_eq!(key(&enter, true, ended), Some(Act::Restart));
        assert_eq!(key(&enter, false, ended), None);
        assert_eq!(key(&typed('a', false, false), true, ended), None);
    }

    #[test]
    fn saved_output_can_be_read_and_nothing_else() {
        let saved = Mode {
            read_only: true,
            ..SHELL
        };
        for shift in [false, true] {
            let press = |named| key(&typed(named, shift, false), true, saved);
            assert_eq!(press(Named::PageUp), Some(Act::Scroll(-23)));
            assert_eq!(press(Named::PageDown), Some(Act::Scroll(23)));
            assert_eq!(press(Named::Home), Some(Act::Scroll(-FAR)));
            assert_eq!(press(Named::End), Some(Act::Scroll(FAR)));
            for named in [Named::Return, Named::Escape, Named::UpArrow, Named::Insert] {
                assert_eq!(press(named), None);
            }
            assert_eq!(key(&typed(Named::PageUp, shift, false), false, saved), None);
        }
        assert_eq!(key(&typed('C', true, true), true, saved), Some(Act::Copy));
        for (letter, shift, control) in [('a', false, false), ('c', false, true), ('V', true, true)]
        {
            assert_eq!(key(&typed(letter, shift, control), true, saved), None);
        }
        let turn = wheel(-2, at(0), &KeyboardModifiers::default(), saved);
        assert_eq!(turn, Some(Act::Scroll(-2)));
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
            Some(Act::Press),
            Some(Act::Drag),
            Some(Act::Drag),
            None,
            None,
        ];
        assert_eq!(run(SHELL, false), selected);
        assert_eq!(run(CLAUDE, true), selected);
        // Moving within a cell is no news to a program.
        let sent = run(CLAUDE, false).map(|act| matches!(act, Some(Act::Send(_))));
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
        assert_eq!(turn(SHELL), Some(Act::Scroll(-2)));
        let count = |act| match act {
            Some(Act::Send(inputs)) => inputs.len(),
            _ => 0,
        };
        // Down and up again for each arrow key.
        assert_eq!((count(turn(EDITOR)), count(turn(CLAUDE))), (4, 2));
    }
}
