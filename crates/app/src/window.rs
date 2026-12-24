//! The Slint window: puts what's shown into it, and turns what the user does into messages.

use crate::{
    source,
    table::{Field, TableMessage},
    terminal::Pane,
    ui::{self, AppWindow, Keyboard, Teia, Theme},
    update::{Message, Place},
    view::{Focus, Map, Name, NewLink, Shown, Table},
};
use anyhow::Result;
use slint::{Color, Global, Model, ModelExt, ModelRc, SharedString, VecModel};
use std::rc::Rc;
use teia_core::{Kind, Pattern, Verb, layout};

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
    lines: Rc<VecModel<ui::MapLine>>,
    edges: Rc<VecModel<ui::EdgeRow>>,
    offers: Rc<VecModel<ui::Offer>>,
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
            lines: Rc::default(),
            edges: Rc::default(),
            offers: Rc::default(),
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
        teia.set_lines(ModelRc::from(window.lines.clone()));
        teia.set_edges(ModelRc::from(window.edges.clone()));
        teia.set_offers(ModelRc::from(window.offers.clone()));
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
        let edges = self.edges.clone();
        teia.on_has_edge(move |key| tracked(&edges).any(|row| is_part_of(&key, &row.key)));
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

    pub fn teia(&self) -> Teia<'_> {
        Teia::get(&self.ui)
    }

    pub fn show(&self, shown: Shown) {
        let teia = self.teia();
        replace(&self.kinds, shown.kinds, |a, b| a.name == b.name);
        teia.set_followed(shown.followed);
        replace(&self.rows, shown.rows, |a, b| a.key == b.key);
        replace(&self.loose, shown.loose, |a, b| a.key == b.key);
        let mut rows = self.rows.iter().chain(self.loose.iter()).enumerate();
        let selected = rows.find(|(_, row)| row.selected);
        teia.set_selected_at(selected.as_ref().map_or(-1, |(at, _)| *at as i32));
        teia.set_selected_row(selected.map(|(_, row)| row.key).unwrap_or_default());
        self.show_born();
        teia.set_search(shown.search.into());
        teia.set_no_matches(shown.no_matches);
        teia.set_in_archive(shown.in_archive as i32);
        teia.set_archive(shown.archive);
        teia.set_read_only(shown.read_only);
        let renamed = shown.renamed.map(|kind| (kind.from.into(), kind.to.into()));
        let (from, to) = renamed.unwrap_or_default();
        teia.set_renamed_from(from);
        teia.set_renamed_to(to);
        self.show_table(shown.table);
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

    /// Where the tree marks a new edge first, counted in rows.
    fn show_born(&self) {
        let born = self.rows.iter().position(|row| row.born);
        self.teia().set_born_row(born.map_or(-1, |row| row as i32));
    }

    fn show_table(&self, table: Option<Table>) {
        let teia = self.teia();
        teia.set_table(table.is_some());
        let (rows, link) = table.map_or((vec![], None), |table| (table.rows, Some(table.link)));
        if has_moved(&self.edges, &rows, |row| row.key.clone()) {
            teia.set_edges_turn(teia.get_edges_turn() + 1);
        }
        replace(&self.edges, rows, |a, b| a.key == b.key);
        self.show_link(link);
    }

    fn show_link(&self, link: Option<NewLink>) {
        let teia = self.teia();
        let Some(link) = link else {
            teia.set_link_list(ui::LinkList::Nothing);
            return;
        };
        teia.set_link_out(link.out);
        teia.set_link_look(link.look);
        teia.set_link_is_new(link.is_new);
        teia.set_link_kind(link.kind.into());
        teia.set_link_node(link.node.into());
        let is_typed = teia.get_link_list_text() != self.link_text();
        teia.set_link_list_text(self.link_text());
        let Some(list) = link.list else {
            teia.set_link_list(ui::LinkList::Nothing);
            self.offers.clear();
            return;
        };
        if !is_typed && has_moved(&self.offers, &list.offers, |offer| offer.key.clone()) {
            teia.set_offers_turn(teia.get_offers_turn() + 1);
        }
        replace(&self.offers, list.offers, |_, _| true);
        teia.set_marked(list.marked.map_or(-1, |at| at as i32));
        teia.set_nothing(list.nothing.into());
        teia.set_link_list(match list.field {
            Field::Kind => ui::LinkList::Kinds,
            Field::Node => ui::LinkList::Nodes,
        });
    }

    /// What the user has set the list to. When it changes for another reason, they can't have read it yet.
    fn link_text(&self) -> SharedString {
        let teia = self.teia();
        let (out, kind, node) = (
            teia.get_link_out(),
            teia.get_link_kind(),
            teia.get_link_node(),
        );
        slint::format!("{out}\n{kind}\n{node}")
    }

    pub fn focus_field(&self, field: Field) {
        let name = match field {
            Field::Kind => "kind",
            Field::Node => "node",
        };
        self.give_keyboard(Keyboard::Link, name.into());
    }

    pub fn focus_kind(&self, row: &str) {
        self.give_keyboard(Keyboard::Edge, part(row, "kind"));
    }

    pub fn focus_other(&self, row: &str) {
        self.give_keyboard(Keyboard::Edge, part(row, "node"));
    }

    /// After a row of the table has gone.
    pub fn go_on(&self, gone: &str, next: Option<&str>) {
        let teia = self.teia();
        if teia.get_keyboard() != Keyboard::Edge || !is_part_of(&teia.get_keyboard_key(), gone) {
            return;
        }
        match next {
            Some(next) => self.give_keyboard(Keyboard::Edge, part(next, "remove")),
            None => self.focus_field(Field::Node),
        }
    }

    fn give_keyboard(&self, to: Keyboard, key: SharedString) {
        let teia = self.teia();
        teia.set_keyboard_key(key);
        teia.invoke_give_keyboard(to);
    }

    /// The keyboard stays in the search field.
    pub fn show_match(&self, node: &str) {
        self.step(ui::SearchStep::Show, Some(node));
    }

    /// To where the tree and the map were before the search.
    pub fn go_back(&self) {
        self.step(ui::SearchStep::GoBack, None);
    }

    pub fn stay_at(&self, node: Option<&str>) {
        self.step(ui::SearchStep::Stay, node);
    }

    fn step(&self, step: ui::SearchStep, node: Option<&str>) {
        let teia = self.teia();
        let card = self
            .cards
            .iter()
            .find(|card| Some(&card.node.id[..]) == node);
        self.ui
            .invoke_search_step(step, card.is_some(), card.unwrap_or_default());
        teia.set_search_step(step);
        teia.set_search_row(node.and_then(|node| self.main_row(node)).unwrap_or(-1));
        teia.set_search_turn(teia.get_search_turn() + 1);
    }

    /// The place of the row that has what's inside this node, counted through the whole tree.
    fn main_row(&self, node: &str) -> Option<i32> {
        let mut rows = self.rows.iter().chain(self.loose.iter());
        let at = rows.position(|row| row.node.id == node && !row.repeated)?;
        Some(at as i32)
    }

    /// The keyboard goes there too, as after a click on that row.
    pub fn show_row(&self, key: &str) {
        if let Some(at) = self.rows.iter().position(|row| row.key == key) {
            self.scroll_to(at as i32);
        }
        self.give_keyboard(Keyboard::Row, key.into());
    }

    pub fn show_edge(&self, row: &str) {
        if let Some(at) = self.edges.iter().position(|edge| edge.key == row) {
            self.ui.invoke_reveal_edge(at as i32);
        }
    }

    fn show_name(&self, name: Option<Name>) {
        let teia = self.teia();
        if name.is_some() && !teia.get_naming() {
            teia.set_keyboard(Keyboard::Name);
        }
        teia.set_naming(name.is_some());
        let Some(name) = name else { return };
        teia.set_naming_row(name.row.unwrap_or_default().into());
        teia.set_naming_kind(name.of_kind);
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
            Some(Focus::Text {
                blocks,
                editable,
                about,
            }) => {
                teia.set_editable(editable);
                teia.set_about_text(about.into());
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
        replace(&self.lines, map.lines, |a, b| {
            a.kind == b.kind && a.strong == b.strong
        });
        let selected = map.cards.iter().find(|card| card.selected).cloned();
        teia.set_has_selected_card(selected.is_some());
        teia.set_selected_card(selected.unwrap_or_default());
        replace(&self.cards, map.cards, |a, b| a.node.id == b.node.id);
    }

    /// Moves the map if the selected card isn't in view.
    pub fn reveal_selected(&self) {
        if let Some(card) = self.cards.iter().find(|card| card.selected) {
            self.ui.invoke_reveal(card);
        }
    }

    /// Scrolls the tree if the selected row isn't in view.
    pub fn reveal_row(&self) {
        self.scroll_to(self.teia().get_selected_at());
    }

    /// Counted through the whole tree.
    fn scroll_to(&self, row: i32) {
        let teia = self.teia();
        teia.set_shown_row(row);
        teia.set_shown_turn(teia.get_shown_turn() + 1);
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
        teia.on_select_row({
            let send = send.clone();
            move |node, row| {
                let (node, row) = (node.into(), row.into());
                send(Message::SelectRow { node, row });
            }
        });
        teia.on_open(with_text(Message::Open));
        teia.on_toggle(with_text(Message::Toggle));
        teia.on_go_to_main(with_text(Message::GoToMain));
        teia.on_go_to(with_text(Message::GoTo));
        teia.on_follow(with_text(Message::Follow));
        teia.on_deselect(alone(|| Message::Deselect));
        teia.on_switch_view(alone(|| Message::SwitchView));
        teia.on_toggle_archive(alone(|| Message::ToggleArchive));
        teia.on_next_needing(alone(|| Message::NextNeeding));
        teia.on_search_typed(with_text(Message::Search));
        teia.on_clear_search(alone(|| Message::ClearSearch));
        teia.on_next_match({
            let send = send.clone();
            move |back| send(Message::NextMatch { back })
        });
        teia.on_undo(alone(|| Message::Undo));
        on_table(&teia, send.clone());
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

/// What the user does in the table of edges.
fn on_table(teia: &Teia, send: impl Fn(Message) + Clone + 'static) {
    let send = move |message| send(Message::Table(message));
    let with_text = |message: fn(String) -> TableMessage| {
        let send = send.clone();
        move |text: SharedString| send(message(text.into()))
    };
    let alone = |message: fn() -> TableMessage| {
        let send = send.clone();
        move || send(message())
    };
    teia.on_toggle_table(alone(|| TableMessage::Toggle));
    teia.on_enter_table(alone(|| TableMessage::Enter));
    teia.on_close_table(alone(|| TableMessage::Close));
    teia.on_link_kind_typed(with_text(TableMessage::KindTyped));
    teia.on_link_node_typed(with_text(TableMessage::NodeTyped));
    teia.on_open_kinds(alone(|| TableMessage::OpenList(Field::Kind)));
    teia.on_open_nodes(alone(|| TableMessage::OpenList(Field::Node)));
    teia.on_left_kind(alone(|| TableMessage::Left(Field::Kind)));
    teia.on_left_node(alone(|| TableMessage::Left(Field::Node)));
    teia.on_choose_marked(alone(|| TableMessage::Choose(None)));
    teia.on_choose(with_text(|key| TableMessage::Choose(Some(key))));
    teia.on_close_list(alone(|| TableMessage::CloseList));
    teia.on_flip(alone(|| TableMessage::Flip));
    teia.on_remove_edge(with_text(TableMessage::Remove));
    teia.on_rename_kind(with_text(TableMessage::Rename));
    teia.on_move_mark({
        let send = send.clone();
        move |by| send(TableMessage::Move(by))
    });
    teia.on_choose_line({
        let send = send.clone();
        move |line| send(TableMessage::ChooseLine(pattern(line)))
    });
    teia.on_restyle(move |kind, line| {
        let (kind, line) = (kind.into(), pattern(line));
        send(TableMessage::Restyle { kind, line });
    });
}

fn pattern(pattern: ui::Pattern) -> Pattern {
    match pattern {
        ui::Pattern::Solid => Pattern::Solid,
        ui::Pattern::Dashes => Pattern::Dashes,
        ui::Pattern::DashDot => Pattern::DashDot,
        ui::Pattern::ShortDashes => Pattern::ShortDashes,
        ui::Pattern::LongDashes => Pattern::LongDashes,
        ui::Pattern::DenseDots => Pattern::DenseDots,
        ui::Pattern::DashTwoDots => Pattern::DashTwoDots,
        ui::Pattern::Dots => Pattern::Dots,
    }
}

/// Names a control in a row of the table, for `Teia.keyboard-key`.
fn part(row: &str, control: &str) -> SharedString {
    slint::format!("{row}\n{control}")
}

fn is_part_of(part: &str, row: &str) -> bool {
    part.rsplit_once('\n').is_some_and(|(of, _)| of == row)
}

/// Whether another value is now where the user saw this one, or none. Something new at the end moves nothing.
fn has_moved<T: Clone + 'static>(
    old: &VecModel<T>,
    new: &[T],
    key: impl Fn(&T) -> SharedString,
) -> bool {
    let mut new = new.iter();
    old.iter()
        .any(|old| new.next().is_none_or(|new| key(new) != key(&old)))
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
        ui::Verb::Resume => Verb::Resume,
        ui::Verb::Sleep => Verb::Sleep,
        ui::Verb::Recap => Verb::Recap,
        ui::Verb::Archive => Verb::Archive,
        ui::Verb::Restore => Verb::Restore,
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
