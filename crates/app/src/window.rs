//! The Slint window: puts what's shown into it, and turns what the user does into messages.

use crate::{
    terminal::Pane,
    ui::{self, AppWindow, Cipo, Theme},
    update::Message,
    view::{Focus, Map, Shown},
};
use anyhow::Result;
use cipo_core::{Kind, layout};
use slint::{Color, Global, Model, ModelRc, SharedString, VecModel};
use std::rc::Rc;

pub struct Window {
    pub ui: AppWindow,
    kinds: Rc<VecModel<ui::EdgeKind>>,
    rows: Rc<VecModel<ui::TreeRow>>,
    loose: Rc<VecModel<ui::TreeRow>>,
    cards: Rc<VecModel<ui::Card>>,
    text: Rc<VecModel<ui::TextBlock>>,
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
        };
        window.ui.set_name(format!("{project} - Cipó").into());
        let cipo = window.cipo();
        cipo.set_card_width(layout::CARD.width);
        cipo.set_card_height(layout::CARD.height);
        cipo.set_kinds(ModelRc::from(window.kinds.clone()));
        cipo.set_rows(ModelRc::from(window.rows.clone()));
        cipo.set_loose(ModelRc::from(window.loose.clone()));
        cipo.set_cards(ModelRc::from(window.cards.clone()));
        cipo.set_text(ModelRc::from(window.text.clone()));
        Ok(window)
    }

    fn cipo(&self) -> Cipo<'_> {
        Cipo::get(&self.ui)
    }

    pub fn show(&self, shown: Shown) {
        let cipo = self.cipo();
        replace(&self.kinds, shown.kinds);
        cipo.set_followed(shown.followed);
        replace(&self.rows, shown.rows);
        replace(&self.loose, shown.loose);
        self.show_map(shown.map);
        cipo.set_needing(shown.needing as i32);
        cipo.set_working(shown.working as i32);
        cipo.set_max_working(shown.max_working as i32);
        cipo.set_problem(shown.problem.into());
        cipo.set_has_selection(shown.selected.is_some());
        cipo.set_selected(shown.selected.unwrap_or_default());

        cipo.set_focus(shown.focus.is_some());
        cipo.set_terminal(matches!(shown.focus, Some(Focus::Terminal { .. })));
        let text = match shown.focus {
            Some(Focus::Text(blocks)) => blocks,
            _ => vec![],
        };
        replace(&self.text, text);
    }

    fn show_map(&self, map: Map) {
        let cipo = self.cipo();
        cipo.set_map_width(map.width);
        cipo.set_map_height(map.height);
        cipo.set_strong(map.lines.strong.lines.into());
        cipo.set_strong_arrows(map.lines.strong.arrows.into());
        cipo.set_faint(map.lines.faint.lines.into());
        cipo.set_faint_arrows(map.lines.faint.arrows.into());
        replace(&self.cards, map.cards);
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
        let cipo = self.cipo();
        let with_id = |message: fn(String) -> Message| {
            let send = send.clone();
            move |id: SharedString| send(message(id.into()))
        };
        let alone = |message: fn() -> Message| {
            let send = send.clone();
            move || send(message())
        };
        cipo.on_select(with_id(Message::Select));
        cipo.on_open(with_id(Message::Open));
        cipo.on_toggle(with_id(Message::Toggle));
        cipo.on_go_to(with_id(Message::GoTo));
        cipo.on_follow(with_id(Message::Follow));
        cipo.on_deselect(alone(|| Message::Deselect));
        cipo.on_switch_view(alone(|| Message::SwitchView));
        cipo.on_next_needing(alone(|| Message::NextNeeding));
        cipo.on_create(move |new, from| {
            send(Message::Create {
                kind: kind(new),
                from: (!from.is_empty()).then(|| from.into()),
            });
        });
    }

    /// `with` runs something with the terminal in Focus.
    pub fn on_terminal(&self, with: impl Fn(&dyn Fn(&Pane)) + Clone + 'static) {
        let cipo = self.cipo();
        with(&|pane| cipo.set_screen(ModelRc::from(pane.rows.clone())));
        cipo.on_screen_resized({
            let with = with.clone();
            move |width, height, scale| with(&|pane| pane.resized((width, height), scale))
        });
        cipo.on_screen_focus({
            let with = with.clone();
            move |focused| with(&|pane| pane.focus(focused))
        });
        cipo.on_screen_key({
            let with = with.clone();
            move |event, down| with(&|pane| pane.key(&event, down))
        });
        cipo.on_screen_mouse({
            let with = with.clone();
            move |event, x, y| with(&|pane| pane.mouse(&event, (x, y)))
        });
        cipo.on_screen_wheel(move |event, x, y| with(&|pane| pane.wheel(&event, (x, y))));
    }
}

fn kind(kind: ui::Kind) -> Kind {
    match kind {
        ui::Kind::Agent => Kind::Agent,
        ui::Kind::Note => Kind::Note,
        ui::Kind::Terminal => Kind::Terminal,
    }
}

fn rgb(color: Color) -> rex::Rgb {
    [color.red(), color.green(), color.blue()]
}

/// Changes only what differs, so that hover and keyboard focus stay where they are.
fn replace<T: Clone + PartialEq + 'static>(model: &VecModel<T>, new: Vec<T>) {
    if model.row_count() != new.len() {
        model.set_vec(new);
        return;
    }
    for (row, value) in new.into_iter().enumerate() {
        if model.row_data(row).as_ref() != Some(&value) {
            model.set_row_data(row, value);
        }
    }
}
