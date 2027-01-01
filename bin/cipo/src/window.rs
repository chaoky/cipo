//! The Slint window: puts what's shown into it, and turns what the user does into messages.

use crate::dragging::{
    Drop, SIDEWAYS_DRAG_PER_LEVEL_IN_PIXELS, Step, TreeRowDropLine, TreeRowDropRules,
    from_card_dot::{MapPoint, NewEdgeRulesForCardDotDrop, node_of_card_under_map_point},
};
use crate::editing::{
    smart_typing,
    text::{line_number_at_byte_offset, moved_section_can_nest},
};
use crate::{
    backend::Screen,
    edges::Field,
    edges::TableMessage,
    editing::source,
    keybinds,
    keybinds::KeybindsForWindow,
    projects_in_sidebar::{ProjectSectionShown, ProjectSectionsShown},
    ui,
    ui::AppWindow,
    ui::Cipo,
    ui::Keyboard,
    ui::Theme,
    update::Message,
    update::TextClick,
    view::Focus,
    view::Map,
    view::Name,
    view::NewLink,
    view::Table,
    view::WindowContents,
};
use anyhow::Result;
use cipo_core::hand_placed_cards::HowADroppedCardIsPlaced;
use cipo_core::{ColorThemeChoice, SettingsScreenValues};
use cipo_core::{EdgeColor, EdgeLinePattern, Kind, Verb, layout};
#[cfg(feature = "native")]
use slint::Color;
use slint::{ComponentHandle, Global, Model, ModelExt, ModelRc, SharedString, VecModel};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// In bytes. With every key, Slint lays out all of a text, and the copy with colours at least doubles that.
/// Here, a key took about 30 ms.
const MAX_COLORED: usize = 8_000;

pub(crate) struct Window {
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
    new_edge_rules_for_card_dot_drop: Rc<RefCell<NewEdgeRulesForCardDotDrop>>,
    /// What the sections of projects showed last, so that Slint makes their rows anew only when they change.
    project_sections: RefCell<Option<ProjectSectionsShown>>,
    /// The line of the note's source with the cursor, whose marks show fully when it's coloured again.
    draft_cursor_line: Rc<Cell<usize>>,
    /// The markdown of the text in Focus, which a block dragged there would change.
    markdown_in_focus: Rc<RefCell<String>>,
    tree_row_drop_rules: Rc<RefCell<TreeRowDropRules>>,
}

impl Window {
    pub(crate) fn new(project: &str, keys: &KeybindsForWindow) -> Result<Self> {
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
            new_edge_rules_for_card_dot_drop: Rc::default(),
            project_sections: RefCell::default(),
            draft_cursor_line: Rc::default(),
            markdown_in_focus: Rc::default(),
            tree_row_drop_rules: Rc::default(),
        };
        window.name_after_project(project);
        #[cfg(feature = "native")]
        Theme::get(&window.ui).set_mono(terminal_renderer::installed_font("monospace").into());
        let cipo = window.cipo();
        cipo.set_card_width(layout::CARD.width);
        cipo.set_card_height(layout::CARD.height);
        cipo.set_kinds(ModelRc::from(window.kinds.clone()));
        cipo.set_rows(ModelRc::from(window.rows.clone()));
        cipo.set_loose(ModelRc::from(window.loose.clone()));
        cipo.set_cards(ModelRc::from(window.cards.clone()));
        cipo.set_text(ModelRc::from(window.text.clone()));
        cipo.set_actions(ModelRc::from(window.actions.clone()));
        cipo.set_lines(ModelRc::from(window.lines.clone()));
        cipo.set_edges(ModelRc::from(window.edges.clone()));
        cipo.set_offers(ModelRc::from(window.offers.clone()));
        window.answer_markdown_typing();
        keybinds::answer_keys_in_window(&cipo, keys);
        window.tell_what_is_there();
        window.answer_card_dot_drops();
        window.answer_tree_row_drags();
        window.color_the_draft_again_when_the_theme_changes();
        Ok(window)
    }

    /// The window's title, which another project changes.
    pub(crate) fn name_after_project(&self, project: &str) {
        self.ui.set_name(format!("{project} - Cipó").into());
    }

    fn show_project_sections(&self, shown: ProjectSectionsShown) {
        let mut last = self.project_sections.borrow_mut();
        if last.as_ref() == Some(&shown) {
            return;
        }
        let cipo = self.cipo();
        let for_window = |sections: &[ProjectSectionShown]| {
            let sections: Vec<_> = sections
                .iter()
                .map(ProjectSectionShown::for_window)
                .collect();
            ModelRc::from(Rc::new(VecModel::from(sections)))
        };
        cipo.set_project_sections_above(for_window(&shown.above));
        cipo.set_open_project_section(shown.open_here.for_window());
        cipo.set_project_sections_below(for_window(&shown.below));
        cipo.set_remembers_projects(shown.remembers_projects);
        cipo.set_folder_scanned_for_maps(shown.folder_scanned_for_maps.as_str().into());
        cipo.set_scanned_folder_note(shown.scanned_folder_note.as_str().into());
        *last = Some(shown);
    }

    /// The colours of a note's source come from the theme, so they're worked out again when it changes.
    fn color_the_draft_again_when_the_theme_changes(&self) {
        let ui = self.ui.as_weak();
        let draft_cursor_line = self.draft_cursor_line.clone();
        self.cipo().on_theme_colors_changed(move || {
            let Some(ui) = ui.upgrade() else {
                return;
            };
            let cipo = Cipo::get(&ui);
            if cipo.get_draft_colored() {
                let (draft, theme) = (cipo.get_draft(), Theme::get(&ui));
                cipo.set_draft_colors(source::styled(&draft, &theme, draft_cursor_line.get()));
            }
        });
    }

    /// Where a card's dot was let go, and which kinds of edge the menu that opens there greys out.
    fn answer_card_dot_drops(&self) {
        let cipo = self.cipo();
        let cards = self.cards.clone();
        cipo.on_node_of_card_under_map_point(move |x, y| {
            let point = MapPoint { x, y };
            node_of_card_under_map_point(cards.iter(), point).unwrap_or_default()
        });
        let rules = self.new_edge_rules_for_card_dot_drop.clone();
        cipo.on_why_card_dot_drop_cannot_add_edge(move |from_node, to_node, kind| {
            let why = rules
                .borrow()
                .why_edge_cannot_be_added(&from_node, &to_node, &kind);
            why.unwrap_or_default().into()
        });
    }

    fn answer_tree_row_drags(&self) {
        let cipo = self.cipo();
        cipo.set_tree_row_sideways_drag_per_level(SIDEWAYS_DRAG_PER_LEVEL_IN_PIXELS);
        let rules = self.tree_row_drop_rules.clone();
        cipo.on_where_dragged_tree_row_lands(
            move |dragged_row_key, at, levels_moved_sideways, ctrl| {
                let drop = Drop {
                    at,
                    levels_moved_sideways,
                    ctrl,
                };
                let landing = rules
                    .borrow()
                    .landing_of_dragged_row(&dragged_row_key, drop);
                landing.map_or_else(Default::default, |landing| {
                    tree_row_drop_landing_for_ui(landing.line)
                })
            },
        );
    }

    /// Whether an element that had the keyboard is still there. Slint asks again when the models change.
    fn tell_what_is_there(&self) {
        let cipo = self.cipo();
        let (rows, loose) = (self.rows.clone(), self.loose.clone());
        cipo.on_has_row(move |key| {
            [&rows, &loose]
                .iter()
                .any(|rows| tracked(rows).any(|row| row.key == key))
        });
        let cards = self.cards.clone();
        cipo.on_has_card(move |id| tracked(&cards).any(|card| card.node.id == id));
        let edges = self.edges.clone();
        cipo.on_has_edge(move |key| tracked(&edges).any(|row| is_part_of(&key, &row.key)));
        let text = self.text.clone();
        cipo.on_has_task(move |line| {
            // Blocks change in place, so their number says too little.
            text.model_tracker().track_row_count_changes();
            let mut blocks = (0..text.row_count()).filter_map(|row| text.row_data_tracked(row));
            blocks.any(|block| {
                let is_task = matches!(block.kind, ui::BlockKind::Task | ui::BlockKind::Done);
                is_task && line == block.line.to_string()
            })
        });
    }

    pub(crate) fn cipo(&self) -> Cipo<'_> {
        Cipo::get(&self.ui)
    }

    pub(crate) fn show(&self, shown: WindowContents) {
        let cipo = self.cipo();
        replace(&self.kinds, shown.kinds, |a, b| a.name == b.name);
        cipo.set_followed(shown.followed);
        replace(&self.rows, shown.rows, |a, b| a.key == b.key);
        replace(&self.loose, shown.loose, |a, b| a.key == b.key);
        *self.tree_row_drop_rules.borrow_mut() = shown.tree_row_drop_rules;
        self.cipo().set_pinned_rows(shown.pinned_row_count as i32);
        let mut rows = self.rows.iter().chain(self.loose.iter()).enumerate();
        let selected = rows.find(|(_, row)| row.selected);
        cipo.set_selected_at(selected.as_ref().map_or(-1, |(at, _)| *at as i32));
        cipo.set_selected_row(selected.map(|(_, row)| row.key).unwrap_or_default());
        self.show_born();
        cipo.set_search(shown.search.into());
        cipo.set_no_matches(shown.no_matches);
        cipo.set_in_archive(shown.in_archive as i32);
        cipo.set_archive(shown.archive);
        cipo.set_read_only(shown.read_only);
        let renamed = shown.renamed.map(|kind| (kind.from.into(), kind.to.into()));
        let (from, to) = renamed.unwrap_or_default();
        cipo.set_renamed_from(from);
        cipo.set_renamed_to(to);
        self.show_table(shown.table);
        self.show_name(shown.naming);
        self.show_map(shown.map);
        cipo.set_needing(shown.needing as i32);
        cipo.set_working(shown.working as i32);
        cipo.set_max_working(shown.max_working as i32);
        cipo.set_sleep_after(shown.sleep_after.map_or(0, |minutes| minutes as i32));
        cipo.set_color_theme(color_theme_for_window(shown.color_theme));
        cipo.set_problem(shown.problem.into());
        cipo.set_problems(shown.problems.into());
        cipo.set_has_selection(shown.selected.is_some());
        cipo.set_selected(shown.selected.unwrap_or_default());

        replace(&self.actions, shown.actions, |a, b| a.verb == b.verb);
        cipo.set_conflict(shown.conflict.unwrap_or_default());
        cipo.set_toast(shown.toast.unwrap_or_default());
        self.show_focus(shown.focus);
        self.show_project_sections(shown.project_sections);
    }

    /// Where the tree marks a new edge first, counted in rows.
    fn show_born(&self) {
        let born = self.rows.iter().position(|row| row.born);
        self.cipo().set_born_row(born.map_or(-1, |row| row as i32));
    }

    fn show_table(&self, table: Option<Table>) {
        let cipo = self.cipo();
        cipo.set_table(table.is_some());
        let (rows, link) = table.map_or((vec![], None), |table| (table.rows, Some(table.link)));
        if has_moved(&self.edges, &rows, |row| row.key.clone()) {
            cipo.set_edges_turn(cipo.get_edges_turn() + 1);
        }
        replace(&self.edges, rows, |a, b| a.key == b.key);
        self.show_link(link);
    }

    fn show_link(&self, link: Option<NewLink>) {
        let cipo = self.cipo();
        let Some(link) = link else {
            cipo.set_link_list(ui::LinkList::Nothing);
            return;
        };
        cipo.set_link_out(link.out);
        cipo.set_link_look(link.look);
        cipo.set_link_is_new(link.is_new);
        cipo.set_link_kind(link.kind.into());
        cipo.set_link_node(link.node.into());
        let is_typed = cipo.get_link_list_text() != self.link_text();
        cipo.set_link_list_text(self.link_text());
        let Some(list) = link.list else {
            cipo.set_link_list(ui::LinkList::Nothing);
            self.offers.clear();
            return;
        };
        if !is_typed && has_moved(&self.offers, &list.offers, |offer| offer.key.clone()) {
            cipo.set_offers_turn(cipo.get_offers_turn() + 1);
        }
        replace(&self.offers, list.offers, |_, _| true);
        cipo.set_marked(list.marked.map_or(-1, |at| at as i32));
        cipo.set_nothing(list.nothing.into());
        cipo.set_link_list(match list.field {
            Field::Kind => ui::LinkList::Kinds,
            Field::Node => ui::LinkList::Nodes,
        });
    }

    /// What the user has set the list to. When it changes for another reason, they can't have read it yet.
    fn link_text(&self) -> SharedString {
        let cipo = self.cipo();
        let (out, kind, node) = (
            cipo.get_link_out(),
            cipo.get_link_kind(),
            cipo.get_link_node(),
        );
        slint::format!("{out}\n{kind}\n{node}")
    }

    pub(crate) fn focus_field(&self, field: Field) {
        let name = match field {
            Field::Kind => "kind",
            Field::Node => "node",
        };
        self.give_keyboard(Keyboard::Link, name.into());
    }

    pub(crate) fn focus_kind(&self, row: &str) {
        self.give_keyboard(Keyboard::Edge, part(row, "kind"));
    }

    pub(crate) fn focus_other(&self, row: &str) {
        self.give_keyboard(Keyboard::Edge, part(row, "node"));
    }

    /// After a row of the table has gone.
    pub(crate) fn go_on(&self, gone: &str, next: Option<&str>) {
        let cipo = self.cipo();
        if cipo.get_keyboard() != Keyboard::Edge || !is_part_of(&cipo.get_keyboard_key(), gone) {
            return;
        }
        match next {
            Some(next) => self.give_keyboard(Keyboard::Edge, part(next, "remove")),
            None => self.focus_field(Field::Node),
        }
    }

    fn give_keyboard(&self, to: Keyboard, key: SharedString) {
        let cipo = self.cipo();
        cipo.set_keyboard_key(key);
        cipo.invoke_give_keyboard(to);
    }

    /// The keyboard stays in the search field.
    pub(crate) fn show_match(&self, node: &str) {
        self.step(ui::SearchStep::Show, Some(node));
    }

    /// To where the tree and the map were before the search.
    pub(crate) fn go_back(&self) {
        self.step(ui::SearchStep::GoBack, None);
    }

    pub(crate) fn stay_at(&self, node: Option<&str>) {
        self.step(ui::SearchStep::Stay, node);
    }

    fn step(&self, step: ui::SearchStep, node: Option<&str>) {
        let cipo = self.cipo();
        let card = self
            .cards
            .iter()
            .find(|card| Some(&card.node.id[..]) == node);
        self.ui
            .invoke_search_step(step, card.is_some(), card.unwrap_or_default());
        cipo.set_search_step(step);
        cipo.set_search_row(node.and_then(|node| self.main_row(node)).unwrap_or(-1));
        cipo.set_search_turn(cipo.get_search_turn() + 1);
    }

    /// The place of the row that has what's inside this node, counted through the whole tree.
    fn main_row(&self, node: &str) -> Option<i32> {
        let mut rows = self.rows.iter().chain(self.loose.iter());
        let at = rows.position(|row| row.node.id == node && !row.repeated)?;
        Some(at as i32)
    }

    /// The keyboard goes there too, as after a click on that row.
    pub(crate) fn show_row(&self, key: &str) {
        if let Some(at) = self.rows.iter().position(|row| row.key == key) {
            self.scroll_to(at as i32);
        }
        self.give_keyboard(Keyboard::Row, key.into());
    }

    pub(crate) fn show_edge(&self, row: &str) {
        if let Some(at) = self.edges.iter().position(|edge| edge.key == row) {
            self.ui.invoke_reveal_edge(at as i32);
        }
    }

    fn show_name(&self, name: Option<Name>) {
        let cipo = self.cipo();
        if name.is_some() && !cipo.get_naming() {
            cipo.set_keyboard(Keyboard::Name);
        }
        cipo.set_naming(name.is_some());
        let Some(name) = name else { return };
        cipo.set_naming_row(name.row.unwrap_or_default().into());
        cipo.set_naming_kind(name.of_kind);
        cipo.set_naming_touched(name.touched);
        cipo.set_naming_stuck(name.stuck);
        cipo.set_naming_new(name.new);
        cipo.set_name(name.text.into());
    }

    fn show_focus(&self, focus: Option<Focus>) {
        let cipo = self.cipo();
        cipo.set_focus(focus.is_some());
        cipo.set_terminal(matches!(focus, Some(Focus::Terminal { .. })));
        cipo.set_writing(matches!(focus, Some(Focus::Editor { .. })));
        let text = match focus {
            Some(Focus::Text {
                blocks,
                markdown,
                editable,
                about,
            }) => {
                *self.markdown_in_focus.borrow_mut() = markdown;
                cipo.set_editable(editable);
                cipo.set_about_text(about.into());
                blocks
            }
            Some(Focus::Editor {
                node,
                text,
                caret,
                cursor_line,
            }) => {
                self.draft_cursor_line.set(cursor_line);
                let colored = text.len() <= MAX_COLORED;
                cipo.set_draft_colored(colored);
                if colored {
                    let theme = Theme::get(&self.ui);
                    cipo.set_draft_colors(source::styled(&text, &theme, cursor_line));
                }
                cipo.set_draft(text.into());
                cipo.set_caret(caret as i32);
                cipo.set_writing_node(node.into());
                vec![]
            }
            _ => vec![],
        };
        // The same places hold other texts, which are cheap to change.
        replace(&self.text, text, |_, _| true);
    }

    fn show_map(&self, map: Map) {
        let cipo = self.cipo();
        cipo.set_map_width(map.width);
        cipo.set_map_height(map.height);
        replace(&self.lines, map.lines, |a, b| {
            a.kind == b.kind && a.strong == b.strong
        });
        let selected = map.cards.iter().find(|card| card.selected).cloned();
        cipo.set_has_selected_card(selected.is_some());
        cipo.set_selected_card(selected.unwrap_or_default());
        replace(&self.cards, map.cards, |a, b| a.node.id == b.node.id);
        cipo.set_card_drag_landing(match map.card_drag_landing {
            Some(corner) => ui::CardDragLanding {
                shown: true,
                x: corner.x,
                y: corner.y,
            },
            None => ui::CardDragLanding::default(),
        });
        cipo.set_card_held_on_map(map.card_held_on_map.unwrap_or_default().into());
        *self.new_edge_rules_for_card_dot_drop.borrow_mut() = map.new_edge_rules_for_card_dot_drop;
    }

    /// Moves the map if the selected card isn't in view.
    pub(crate) fn reveal_selected(&self) {
        if let Some(card) = self.cards.iter().find(|card| card.selected) {
            self.ui.invoke_reveal(card);
        }
    }

    /// Scrolls the tree if the selected row isn't in view.
    pub(crate) fn reveal_row(&self) {
        self.scroll_to(self.cipo().get_selected_at());
    }

    /// The selected row, or the first one of the project open here when nothing is selected.
    pub(crate) fn reveal_row_of_project_open_here(&self) {
        let selected = self.cipo().get_selected_at();
        self.scroll_to(selected.max(0));
    }

    /// Counted through the whole tree.
    fn scroll_to(&self, row: i32) {
        let cipo = self.cipo();
        cipo.set_shown_row(row);
        cipo.set_shown_turn(cipo.get_shown_turn() + 1);
    }

    /// Raises the window and gives it the keyboard, as a click on a desktop notification asks. On Wayland the
    /// compositor decides: some only mark the window as wanting attention.
    pub(crate) fn bring_to_front(&self) {
        use slint::winit_030::WinitWindowAccessor;
        self.ui.window().with_winit_window(|window| {
            window.set_minimized(false);
            window.focus_window();
        });
    }

    /// Whether the window has the keyboard, which decides desktop notifications. Slint's own API doesn't say, so
    /// it's taken from the winit window behind it. Without one, as with the testing backend, nothing is sent.
    fn send_window_focus_changes(&self, send: impl Fn(Message) + Clone + 'static) {
        use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};
        self.ui.window().on_winit_window_event(move |_, event| {
            if let WindowEvent::Focused(focused) = event {
                let (send, focused) = (send.clone(), *focused);
                // After winit's event is handled, so that the window isn't changed in the middle of it.
                slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                    send(Message::WindowFocusChanged(focused));
                });
            }
            EventResult::Propagate
        });
    }

    pub(crate) fn on_message(&self, send: impl Fn(Message) + Clone + 'static) {
        self.send_window_focus_changes(send.clone());
        let cipo = self.cipo();
        let with_text = |message: fn(String) -> Message| {
            let send = send.clone();
            move |text: SharedString| send(message(text.into()))
        };
        let alone = |message: fn() -> Message| {
            let send = send.clone();
            move || send(message())
        };
        cipo.on_select(with_text(Message::Select));
        cipo.on_select_row({
            let send = send.clone();
            move |node, row| {
                let (node, row) = (node.into(), row.into());
                send(Message::SelectRow { node, row });
            }
        });
        cipo.on_open(with_text(Message::Open));
        cipo.on_toggle(with_text(Message::Toggle));
        cipo.on_pin(with_text(Message::Pin));
        cipo.on_place_card({
            let send = send.clone();
            move |node, dx, dy, shift_held| {
                send(Message::PlaceCard {
                    node: node.into(),
                    dx,
                    dy,
                    how: how_a_dropped_card_is_placed(shift_held),
                })
            }
        });
        cipo.on_card_dragged({
            let send = send.clone();
            move |node, dx, dy, shift_held| {
                send(Message::CardDragged {
                    node: node.into(),
                    dx,
                    dy,
                    how: how_a_dropped_card_is_placed(shift_held),
                })
            }
        });
        cipo.on_card_drag_cancelled(alone(|| Message::CardDragCancelled));
        cipo.on_save_settings({
            let send = send.clone();
            move |max, sleep| {
                send(Message::SaveSettings(SettingsScreenValues {
                    max_working_agents: max.max(1) as usize,
                    sleep_after_minutes: u32::try_from(sleep).ok().filter(|minutes| *minutes > 0),
                }))
            }
        });
        cipo.on_toggle_project_section({
            let send = send.clone();
            move |folder| send(Message::ToggleProjectSection(folder.as_str().into()))
        });
        cipo.on_open_other_project({
            let send = send.clone();
            move |folder, node| {
                let node = Some(node.to_string()).filter(|node| !node.is_empty());
                let folder = folder.as_str().into();
                send(Message::OpenOtherProject { folder, node });
            }
        });
        cipo.on_remove_project_from_sidebar({
            let send = send.clone();
            move |folder| send(Message::RemoveProjectFromSidebar(folder.as_str().into()))
        });
        cipo.on_choose_folder_scanned_for_maps(with_text(Message::ChooseFolderScannedForMaps));
        cipo.on_choose_color_theme({
            let send = send.clone();
            move |choice| send(Message::ChooseColorTheme(color_theme_from_window(choice)))
        });
        cipo.on_move_row({
            let send = send.clone();
            move |key, way| {
                let step = match way.as_str() {
                    "up" => Step::Up,
                    "down" => Step::Down,
                    "in" => Step::In,
                    _ => Step::Out,
                };
                send(Message::MoveRow(key.into(), step));
            }
        });
        cipo.on_drop_row({
            let send = send.clone();
            move |key, at, levels_moved_sideways, ctrl| {
                let drop = Drop {
                    at,
                    levels_moved_sideways,
                    ctrl,
                };
                send(Message::DropRow(key.into(), drop))
            }
        });
        cipo.on_add_edge_after_card_dot_drop({
            let send = send.clone();
            move |from_node, to_node, kind| {
                send(Message::AddEdgeAfterCardDotDrop {
                    from_node: from_node.into(),
                    to_node: to_node.into(),
                    kind: kind.into(),
                })
            }
        });
        cipo.on_go_to_main(with_text(Message::GoToMain));
        cipo.on_go_to(with_text(Message::GoTo));
        cipo.on_follow(with_text(Message::Follow));
        cipo.on_deselect(alone(|| Message::Deselect));
        cipo.on_switch_view(alone(|| Message::SwitchView));
        cipo.on_toggle_archive(alone(|| Message::ToggleArchive));
        cipo.on_next_needing(alone(|| Message::NextNeeding));
        cipo.on_search_typed(with_text(Message::Search));
        cipo.on_clear_search(alone(|| Message::ClearSearch));
        cipo.on_next_match({
            let send = send.clone();
            move |back| send(Message::NextMatch { back })
        });
        cipo.on_undo(alone(|| Message::Undo));
        on_table(&cipo, send.clone());
        cipo.on_act({
            let send = send.clone();
            move |action, node| send(message_for_node_menu_choice(action, node.into()))
        });
        cipo.on_name_typed(with_text(Message::NameTyped));
        cipo.on_name_done(alone(|| Message::NameDone));
        cipo.on_name_cancelled(alone(|| Message::NameCancelled));
        cipo.on_name_left(alone(|| Message::NameLeft));
        cipo.on_edit_text(alone(|| Message::EditText(None)));
        cipo.on_text_typed(with_text(Message::TextTyped));
        cipo.on_note_source_cursor_moved_to_line({
            let send = send.clone();
            move |line| send(Message::NoteSourceCursorMovedToLine(line.max(0) as usize))
        });
        cipo.on_text_done(alone(|| Message::TextDone));
        cipo.on_stop_typing(alone(|| Message::StopTyping));
        cipo.on_keep_mine(with_text(Message::KeepMine));
        cipo.on_use_theirs(with_text(Message::UseTheirs));
        cipo.on_rename({
            let send = send.clone();
            move |node, row| {
                let row = (!row.is_empty()).then(|| row.into());
                let node = node.into();
                send(Message::Rename { node, row });
            }
        });
        cipo.on_move_section({
            let send = send.clone();
            move |from_line, before_line, nest_under_section_above| {
                let from_line = from_line.max(0) as usize;
                let before_line = usize::try_from(before_line).ok();
                send(Message::MoveSection {
                    from_line,
                    before_line,
                    nest_under_section_above,
                });
            }
        });
        let markdown_in_focus = self.markdown_in_focus.clone();
        cipo.on_moved_section_can_nest(move |from_line, before_line| {
            let from_line = from_line.max(0) as usize;
            let before_line = usize::try_from(before_line).ok();
            moved_section_can_nest(&markdown_in_focus.borrow(), from_line, before_line)
        });
        cipo.on_edit_text_at({
            let send = send.clone();
            move |line, lines, share| {
                let (line, lines) = (line as usize, lines as usize);
                send(Message::EditText(Some(TextClick { line, lines, share })));
            }
        });
        cipo.on_tick({
            let send = send.clone();
            move |line| send(Message::Tick(line as usize))
        });
        cipo.on_create(move |new, from| {
            send(Message::Create {
                kind: kind(new),
                from: (!from.is_empty()).then(|| from.into()),
            });
        });
    }

    /// What the editors ask while a key is pressed. It's worked out at once, without the model, because the
    /// field needs the answer before the key does anything.
    fn answer_markdown_typing(&self) {
        let cipo = self.cipo();
        cipo.on_line_number_at_byte_offset(|text, offset| {
            line_number_at_byte_offset(&text, offset.max(0) as usize) as i32
        });
        cipo.on_text_after_markdown_key(|text, anchor, cursor, key| {
            text_after_markdown_key(&text, (anchor, cursor), &key)
        });
        cipo.on_text_after_markdown_command(|text, anchor, cursor, command| {
            text_after_markdown_command(&text, (anchor, cursor), command)
        });
        let window = self.ui.as_weak();
        cipo.on_type_into_focused_field(move |text, held| {
            let Some(window) = window.upgrade() else {
                return;
            };
            use slint::platform::{Key, WindowEvent};
            let window = window.window();
            let held_keys: Vec<SharedString> = [
                (held.control, Key::Control),
                (held.alt, Key::Alt),
                (held.meta, Key::Meta),
            ]
            .into_iter()
            .filter(|(is_held, _)| *is_held)
            .map(|(_, key)| key.into())
            .collect();
            for key in &held_keys {
                window.dispatch_event(WindowEvent::KeyReleased { text: key.clone() });
            }
            for piece in keys_with_new_lines_apart(&text) {
                let text = SharedString::from(piece);
                window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
                window.dispatch_event(WindowEvent::KeyReleased { text });
            }
            for key in held_keys {
                window.dispatch_event(WindowEvent::KeyPressed { text: key });
            }
        });
    }

    /// `with` runs something with the terminal in Focus.
    pub(crate) fn on_terminal(&self, with: impl Fn(&dyn Fn(&dyn Screen)) + Clone + 'static) {
        let cipo = self.cipo();
        with(&|pane| cipo.set_screen(pane.rows()));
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
        cipo.on_screen_text_from_input_method({
            let with = with.clone();
            move |text| with(&|pane| pane.text_from_input_method(&text))
        });
        cipo.on_screen_mouse({
            let with = with.clone();
            move |event, x, y| with(&|pane| pane.mouse(&event, (x, y)))
        });
        cipo.on_screen_wheel({
            let with = with.clone();
            move |event, x, y| with(&|pane| pane.wheel(&event, (x, y)))
        });
        cipo.on_go_to_terminal_search_match({
            let with = with.clone();
            move |older| with(&|pane| pane.go_to_terminal_search_match(older))
        });
        cipo.on_open_link(move |number| with(&|pane| pane.open_link(number as usize)));
    }
}

/// The colours that programs in a terminal see.
#[cfg(feature = "native")]
pub(crate) fn terminal_theme(ui: &AppWindow) -> rex_client::Theme {
    let theme = Theme::get(ui);
    rex_client::Theme {
        foreground: rgb(theme.get_terminal_text()),
        background: rgb(theme.get_terminal()),
        cursor: rgb(theme.get_yellow()),
    }
}

/// What a key typed in the source of a note does, for the field to carry out: Backspace, or a mark that
/// comes in pairs. Enter and Tab are commands, which `text_after_markdown_command` answers.
fn text_after_markdown_key(
    text: &str,
    selection: (i32, i32),
    key: &str,
) -> ui::TextAfterMarkdownKey {
    text_after_markdown_typing(text, selection, markdown_typing_key(key))
}

/// What a list command does to the source of a note, for the field to carry out.
fn text_after_markdown_command(
    text: &str,
    selection: (i32, i32),
    command: ui::WindowCommand,
) -> ui::TextAfterMarkdownKey {
    use smart_typing::MarkdownTypingKey as Typed;
    let key = match command {
        ui::WindowCommand::ContinueNoteList => Some(Typed::Enter),
        ui::WindowCommand::IndentNoteListItems => Some(Typed::Tab),
        ui::WindowCommand::OutdentNoteListItems => Some(Typed::ShiftTab),
        _ => None,
    };
    text_after_markdown_typing(text, selection, key)
}

fn text_after_markdown_typing(
    text: &str,
    (anchor, cursor): (i32, i32),
    key: Option<smart_typing::MarkdownTypingKey>,
) -> ui::TextAfterMarkdownKey {
    let unchanged = ui::TextAfterMarkdownKey {
        effect: ui::MarkdownKeyEffect::None,
        ..Default::default()
    };
    let Some(key) = key else {
        return unchanged;
    };
    let offset = |offset: i32| offset.max(0) as usize;
    let before = smart_typing::TextWithSelection::new(text, offset(anchor), offset(cursor));
    let Some(after) = smart_typing::text_after_markdown_key(&before, key) else {
        return unchanged;
    };
    let change = smart_typing::replacement_between(text, &after.text);
    ui::TextAfterMarkdownKey {
        effect: ui::MarkdownKeyEffect::ChangeText,
        replace_start: change.start as i32,
        replace_end: change.end as i32,
        replacement: change.replacement.into(),
        anchor: after.anchor as i32,
        cursor: after.cursor as i32,
    }
}

/// The field's undo takes back a new line by itself, as it does when Enter is pressed, but joins other
/// typing into one step. So a new line goes as a key of its own.
fn keys_with_new_lines_apart(text: &str) -> impl Iterator<Item = &str> {
    text.split_inclusive('\n')
        .flat_map(|piece| match piece.strip_suffix('\n') {
            Some(before) => [before, "\n"],
            None => [piece, ""],
        })
        .filter(|piece| !piece.is_empty())
}

/// Slint's text for a key, as the field gets it: Backspace, or a letter that may come in pairs.
fn markdown_typing_key(key: &str) -> Option<smart_typing::MarkdownTypingKey> {
    use slint::platform::Key;
    use smart_typing::MarkdownTypingKey as Typed;
    let mut letters = key.chars();
    let letter = letters.next().filter(|_| letters.next().is_none())?;
    Some(match letter {
        _ if letter == char::from(Key::Backspace) => Typed::Backspace,
        // Arrows and the like, which Slint gives letters of the private use area.
        _ if letter.is_control() || ('\u{F700}'..='\u{F8FF}').contains(&letter) => return None,
        _ => Typed::Letter(letter),
    })
}

/// What the user does in the table of edges.
fn on_table(cipo: &Cipo, send: impl Fn(Message) + Clone + 'static) {
    let send = move |message| send(Message::Table(message));
    let with_text = |message: fn(String) -> TableMessage| {
        let send = send.clone();
        move |text: SharedString| send(message(text.into()))
    };
    let alone = |message: fn() -> TableMessage| {
        let send = send.clone();
        move || send(message())
    };
    cipo.on_toggle_table(alone(|| TableMessage::Toggle));
    cipo.on_enter_table(alone(|| TableMessage::Enter));
    cipo.on_close_table(alone(|| TableMessage::Close));
    cipo.on_link_kind_typed(with_text(TableMessage::KindTyped));
    cipo.on_link_node_typed(with_text(TableMessage::NodeTyped));
    cipo.on_open_kinds(alone(|| TableMessage::OpenList(Field::Kind)));
    cipo.on_open_nodes(alone(|| TableMessage::OpenList(Field::Node)));
    cipo.on_left_kind(alone(|| TableMessage::Left(Field::Kind)));
    cipo.on_left_node(alone(|| TableMessage::Left(Field::Node)));
    cipo.on_choose_marked(alone(|| TableMessage::Choose(None)));
    cipo.on_choose(with_text(|key| TableMessage::Choose(Some(key))));
    cipo.on_close_list(alone(|| TableMessage::CloseList));
    cipo.on_flip(alone(|| TableMessage::Flip));
    cipo.on_remove_edge(with_text(TableMessage::Remove));
    cipo.on_rename_kind(with_text(TableMessage::Rename));
    cipo.on_move_mark({
        let send = send.clone();
        move |by| send(TableMessage::Move(by))
    });
    cipo.on_choose_line({
        let send = send.clone();
        move |line| send(TableMessage::ChooseLine(pattern(line)))
    });
    cipo.on_restyle({
        let send = send.clone();
        move |kind, line| {
            let (kind, line) = (kind.into(), pattern(line));
            send(TableMessage::Restyle { kind, line });
        }
    });
    cipo.on_recolor(move |kind, color| {
        let (kind, color) = (kind.into(), edge_color_from_hue(color));
        send(TableMessage::Recolor { kind, color });
    });
}

fn edge_color_from_hue(hue: ui::Hue) -> EdgeColor {
    match hue {
        ui::Hue::Rose => EdgeColor::Rose,
        ui::Hue::Lavender => EdgeColor::Lavender,
        ui::Hue::Orange => EdgeColor::Orange,
        ui::Hue::Green => EdgeColor::Green,
        ui::Hue::Yellow => EdgeColor::Yellow,
        ui::Hue::Pink => EdgeColor::Pink,
        ui::Hue::Blue => EdgeColor::Blue,
    }
}

fn pattern(pattern: ui::Pattern) -> EdgeLinePattern {
    match pattern {
        ui::Pattern::Solid => EdgeLinePattern::Solid,
        ui::Pattern::Dashes => EdgeLinePattern::Dashes,
        ui::Pattern::DashDot => EdgeLinePattern::DashDot,
        ui::Pattern::ShortDashes => EdgeLinePattern::ShortDashes,
        ui::Pattern::LongDashes => EdgeLinePattern::LongDashes,
        ui::Pattern::DenseDots => EdgeLinePattern::DenseDots,
        ui::Pattern::DashTwoDots => EdgeLinePattern::DashTwoDots,
        ui::Pattern::Dots => EdgeLinePattern::Dots,
    }
}

fn color_theme_for_window(choice: ColorThemeChoice) -> ui::ColorThemeChoice {
    match choice {
        ColorThemeChoice::FollowSystem => ui::ColorThemeChoice::FollowSystem,
        ColorThemeChoice::Light => ui::ColorThemeChoice::Light,
        ColorThemeChoice::Dark => ui::ColorThemeChoice::Dark,
    }
}

fn color_theme_from_window(choice: ui::ColorThemeChoice) -> ColorThemeChoice {
    match choice {
        ui::ColorThemeChoice::FollowSystem => ColorThemeChoice::FollowSystem,
        ui::ColorThemeChoice::Light => ColorThemeChoice::Light,
        ui::ColorThemeChoice::Dark => ColorThemeChoice::Dark,
    }
}

/// Names a control in a row of the table, for `Cipo.keyboard-key`.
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

/// Shift held while letting go keeps a card out of line. Ctrl is for adding, elsewhere in the window.
fn how_a_dropped_card_is_placed(shift_held: bool) -> HowADroppedCardIsPlaced {
    if shift_held {
        HowADroppedCardIsPlaced::ExactlyWhereLetGo
    } else {
        HowADroppedCardIsPlaced::LinedUpWithNearbyCards
    }
}

/// Putting a card back in the layout changes nothing in the project, so it's no [`Verb`].
fn message_for_node_menu_choice(choice: ui::Verb, node: String) -> Message {
    let verb = match choice {
        ui::Verb::BackToLayout => return Message::PutCardBackInLayout(node),
        ui::Verb::Resume => Verb::Resume,
        ui::Verb::Fork => Verb::Fork,
        ui::Verb::Worktree => Verb::Worktree,
        ui::Verb::Sleep => Verb::Sleep,
        ui::Verb::Recap => Verb::Recap,
        ui::Verb::Archive => Verb::Archive,
        ui::Verb::Restore => Verb::Restore,
        ui::Verb::Delete => Verb::Delete,
    };
    Message::Do { verb, node }
}

/// Every value, for something that has to be worked out again when their number changes.
fn tracked<T: Clone + 'static>(model: &VecModel<T>) -> impl Iterator<Item = T> {
    model.model_tracker().track_row_count_changes();
    model.iter()
}

fn tree_row_drop_landing_for_ui(line: TreeRowDropLine) -> ui::TreeRowDropLanding {
    let line_shape = match line.is_below_last_row {
        true => ui::TreeRowDropLineShape::BelowLastRow,
        false => ui::TreeRowDropLineShape::AboveRow,
    };
    ui::TreeRowDropLanding {
        line_shape,
        line_row_key: line.row_key.into(),
        line_depth: line.depth as i32,
    }
}

#[cfg(feature = "native")]
fn rgb(color: Color) -> rex_client::Rgb {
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
