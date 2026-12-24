//! The Slint window: puts what's shown into it, and turns what the user does into messages.

use crate::{
    source,
    terminal::Pane,
    ui::{self, AppWindow, Keyboard, Teia, Theme},
    update::{Message, Place},
    view::{Focus, Map, Name, Shown},
};
use anyhow::Result;
use slint::{Color, Global, Model, ModelExt, ModelRc, SharedString, VecModel};
use std::rc::Rc;
use teia_core::{Kind, Verb, layout};

/// In bytes. With every key, Slint lays out all of a text, and the copy with colours at least doubles that.
/// Here, a key took about 30 ms.
const MAX_COLORED: usize = 8_000;

pub struct Window {
    pub ui: AppWindow,
    kinds: Rc<VecModel<ui::EdgeKind>>,
    rows: Rc<VecModel<ui::TreeRow>>,
    loose: Rc<VecModel<ui::TreeRow>>,
    cards: Rc<VecModel<ui::Card>>,
    text: Rc<VecModel<ui::TextBlock>>,
    actions: Rc<VecModel<ui::NodeAction>>,
}

impl Window {
    pub fn new(project: &str) -> Result<Self> {
        let window = Self {
            ui: AppWindow::new()?,
            kinds: Rc::default(),
            rows: Rc::default(),
            loose: Rc::default(),
            cards: Rc::default(),
            text: Rc::default(),
            actions: Rc::default(),
        };
        window.ui.set_name(format!("{project} - teia").into());
        Theme::get(&window.ui).set_mono(term::installed_font("monospace").into());
        let teia = window.teia();
        teia.set_card_width(layout::CARD.width);
        teia.set_card_height(layout::CARD.height);
        teia.set_kinds(ModelRc::from(window.kinds.clone()));
        teia.set_rows(ModelRc::from(window.rows.clone()));
        teia.set_loose(ModelRc::from(window.loose.clone()));
        teia.set_cards(ModelRc::from(window.cards.clone()));
        teia.set_text(ModelRc::from(window.text.clone()));
        teia.set_actions(ModelRc::from(window.actions.clone()));
        window.tell_what_is_there();
        Ok(window)
    }

    /// Whether an element that had the keyboard is still there. Slint asks again when the models change.
    fn tell_what_is_there(&self) {
        let teia = self.teia();
        let (rows, loose) = (self.rows.clone(), self.loose.clone());
        teia.on_has_row(move |key| {
            [&rows, &loose]
                .iter()
                .any(|rows| tracked(rows).any(|row| row.key == key))
        });
        let cards = self.cards.clone();
        teia.on_has_card(move |id| tracked(&cards).any(|card| card.node.id == id));
        let text = self.text.clone();
        teia.on_has_task(move |line| {
            // Blocks change in place, so their number says too little.
            text.model_tracker().track_row_count_changes();
            let mut blocks = (0..text.row_count()).filter_map(|row| text.row_data_tracked(row));
            blocks.any(|block| {
                let is_task = matches!(block.kind, ui::BlockKind::Task | ui::BlockKind::Done);
                is_task && line == block.line.to_string()
            })
        });
    }

    fn teia(&self) -> Teia<'_> {
        Teia::get(&self.ui)
    }

    pub fn show(&self, shown: Shown) {
        let teia = self.teia();
        replace(&self.kinds, shown.kinds, |a, b| a.name == b.name);
        teia.set_followed(shown.followed);
        replace(&self.rows, shown.rows, |a, b| a.key == b.key);
        replace(&self.loose, shown.loose, |a, b| a.key == b.key);
        let rows = self.rows.iter().chain(self.loose.iter());
        let selected = rows.into_iter().find(|row| row.selected);
        teia.set_selected_row(selected.map(|row| row.key).unwrap_or_default());
        self.show_name(shown.naming);
        self.show_map(shown.map);
        teia.set_needing(shown.needing as i32);
        teia.set_working(shown.working as i32);
        teia.set_max_working(shown.max_working as i32);
        teia.set_problem(shown.problem.into());
        teia.set_problems(shown.problems.into());
        teia.set_has_selection(shown.selected.is_some());
        teia.set_selected(shown.selected.unwrap_or_default());

        replace(&self.actions, shown.actions, |a, b| a.verb == b.verb);
        teia.set_conflict(shown.conflict.unwrap_or_default());
        teia.set_toast(shown.toast.unwrap_or_default());
        self.show_focus(shown.focus);
    }

    fn show_name(&self, name: Option<Name>) {
        let teia = self.teia();
        if name.is_some() && !teia.get_naming() {
            teia.set_keyboard(Keyboard::Name);
        }
        teia.set_naming(name.is_some());
        let Some(name) = name else { return };
        teia.set_naming_row(name.row.unwrap_or_default().into());
        teia.set_naming_touched(name.touched);
        teia.set_naming_stuck(name.stuck);
        teia.set_naming_new(name.new);
        teia.set_name(name.text.into());
    }

    fn show_focus(&self, focus: Option<Focus>) {
        let teia = self.teia();
        teia.set_focus(focus.is_some());
        teia.set_terminal(matches!(focus, Some(Focus::Terminal { .. })));
        teia.set_writing(matches!(focus, Some(Focus::Editor { .. })));
        let text = match focus {
            Some(Focus::Text { blocks, editable }) => {
                teia.set_editable(editable);
                blocks
            }
            Some(Focus::Editor { node, text, caret }) => {
                let colored = text.len() <= MAX_COLORED;
                teia.set_draft_colored(colored);
                if colored {
                    teia.set_draft_colors(source::styled(&text, &Theme::get(&self.ui)));
                }
                teia.set_draft(text.into());
                teia.set_caret(caret as i32);
                teia.set_writing_node(node.into());
                vec![]
            }
            _ => vec![],
        };
        // The same places hold other texts, which are cheap to change.
        replace(&self.text, text, |_, _| true);
    }

    fn show_map(&self, map: Map) {
        let teia = self.teia();
        teia.set_map_width(map.width);
        teia.set_map_height(map.height);
        teia.set_strong(map.lines.strong.lines.into());
        teia.set_strong_arrows(map.lines.strong.arrows.into());
        teia.set_faint(map.lines.faint.lines.into());
        teia.set_faint_arrows(map.lines.faint.arrows.into());
        replace(&self.cards, map.cards, |a, b| a.node.id == b.node.id);
    }

    /// Moves the map if the selected card isn't in view.
    pub fn reveal_selected(&self) {
        if let Some(card) = self.cards.iter().find(|card| card.selected) {
            self.ui.invoke_reveal(card);
        }
    }

    /// The colours that programs in a terminal see.
    pub fn terminal_theme(&self) -> rex::Theme {
        let theme = Theme::get(&self.ui);
        rex::Theme {
            foreground: rgb(theme.get_terminal_text()),
            background: rgb(theme.get_terminal()),
            cursor: rgb(theme.get_yellow()),
        }
    }

    pub fn on_message(&self, send: impl Fn(Message) + Clone + 'static) {
        let teia = self.teia();
        let with_text = |message: fn(String) -> Message| {
            let send = send.clone();
            move |text: SharedString| send(message(text.into()))
        };
        let alone = |message: fn() -> Message| {
            let send = send.clone();
            move || send(message())
        };
        teia.on_select(with_text(Message::Select));
        teia.on_open(with_text(Message::Open));
        teia.on_toggle(with_text(Message::Toggle));
        teia.on_go_to(with_text(Message::GoTo));
        teia.on_follow(with_text(Message::Follow));
        teia.on_deselect(alone(|| Message::Deselect));
        teia.on_switch_view(alone(|| Message::SwitchView));
        teia.on_next_needing(alone(|| Message::NextNeeding));
        teia.on_undo(alone(|| Message::Undo));
        teia.on_act({
            let send = send.clone();
            move |action, node| {
                let (verb, node) = (verb(action), node.into());
                send(Message::Do { verb, node });
            }
        });
        teia.on_name_typed(with_text(Message::NameTyped));
        teia.on_name_done(alone(|| Message::NameDone));
        teia.on_name_cancelled(alone(|| Message::NameCancelled));
        teia.on_name_left(alone(|| Message::NameLeft));
        teia.on_edit_text(alone(|| Message::EditText(None)));
        teia.on_text_typed(with_text(Message::TextTyped));
        teia.on_text_done(alone(|| Message::TextDone));
        teia.on_stop_typing(alone(|| Message::StopTyping));
        teia.on_keep_mine(with_text(Message::KeepMine));
        teia.on_use_theirs(with_text(Message::UseTheirs));
        teia.on_rename({
            let send = send.clone();
            move |node, row| {
                let row = (!row.is_empty()).then(|| row.into());
                let node = node.into();
                send(Message::Rename { node, row });
            }
        });
        teia.on_edit_text_at({
            let send = send.clone();
            move |line, lines, share| {
                let (line, lines) = (line as usize, lines as usize);
                send(Message::EditText(Some(Place { line, lines, share })));
            }
        });
        teia.on_tick({
            let send = send.clone();
            move |line| send(Message::Tick(line as usize))
        });
        teia.on_create(move |new, from| {
            send(Message::Create {
                kind: kind(new),
                from: (!from.is_empty()).then(|| from.into()),
            });
        });
    }

    /// `with` runs something with the terminal in Focus.
    pub fn on_terminal(&self, with: impl Fn(&dyn Fn(&Pane)) + Clone + 'static) {
        let teia = self.teia();
        with(&|pane| teia.set_screen(ModelRc::from(pane.rows.clone())));
        teia.on_screen_resized({
            let with = with.clone();
            move |width, height, scale| with(&|pane| pane.resized((width, height), scale))
        });
        teia.on_screen_focus({
            let with = with.clone();
            move |focused| with(&|pane| pane.focus(focused))
        });
        teia.on_screen_key({
            let with = with.clone();
            move |event, down| with(&|pane| pane.key(&event, down))
        });
        teia.on_screen_mouse({
            let with = with.clone();
            move |event, x, y| with(&|pane| pane.mouse(&event, (x, y)))
        });
        teia.on_screen_wheel(move |event, x, y| with(&|pane| pane.wheel(&event, (x, y))));
    }
}

fn kind(kind: ui::Kind) -> Kind {
    match kind {
        ui::Kind::Agent => Kind::Agent,
        ui::Kind::Note => Kind::Note,
        ui::Kind::Terminal => Kind::Terminal,
    }
}

fn verb(verb: ui::Verb) -> Verb {
    match verb {
        ui::Verb::Delete => Verb::Delete,
    }
}

/// Every value, for something that has to be worked out again when their number changes.
fn tracked<T: Clone + 'static>(model: &VecModel<T>) -> impl Iterator<Item = T> {
    model.model_tracker().track_row_count_changes();
    model.iter()
}

fn rgb(color: Color) -> rex::Rgb {
    [color.red(), color.green(), color.blue()]
}

/// Changes only what differs, so that hover, the keyboard and a half-typed name stay where they are. `same`
/// says whether two values are about the same thing, and so share an element.
fn replace<T: Clone + PartialEq + 'static>(
    model: &VecModel<T>,
    new: Vec<T>,
    same: fn(&T, &T) -> bool,
) {
    let old: Vec<T> = model.iter().collect();
    let both = |(a, b): &(&T, &T)| same(a, b);
    let start = old.iter().zip(&new).take_while(both).count();
    let rest = old[start..].iter().rev().zip(new[start..].iter().rev());
    let end = rest.take_while(both).count();

    (start..old.len() - end).for_each(|_| drop(model.remove(start)));
    for (row, value) in new.iter().enumerate().take(new.len() - end).skip(start) {
        model.insert(row, value.clone());
    }
    for (row, value) in new.into_iter().enumerate() {
        if model.row_data(row).as_ref() != Some(&value) {
            model.set_row_data(row, value);
        }
    }
}
