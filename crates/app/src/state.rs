//! What the window shows, and what happens when something in it is used.

use crate::{
    backend::{self, Config, News, State as Program},
    terminal::Pane,
    text,
    ui::{self, AppWindow, Status, Teia},
};
use anyhow::Result;
use rex::input::{Action, Mods};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::{Rc, Weak},
};
use teia_core::{
    Kind, NewNode, Node, Project,
    layout::{self, Collapsed},
};

thread_local! {
    /// Other threads can only reach the app through the event loop, which passes nothing along.
    static CURRENT: RefCell<Weak<App>> = const { RefCell::new(Weak::new()) };
}

fn with_app(run: impl FnOnce(&App)) {
    let app = CURRENT.with(|current| current.borrow().upgrade());
    if let Some(app) = app {
        run(&app);
    }
}

/// Reads the project's files again.
pub fn reload() {
    with_app(App::reload);
}

pub struct App {
    window: AppWindow,
    config: Config,
    pane: Pane,
    rows: Rc<VecModel<ui::TreeRow>>,
    cards: Rc<VecModel<ui::Card>>,
    text: Rc<VecModel<ui::TextBlock>>,
    view: RefCell<View>,
}

struct View {
    project: Project,
    /// Why the files on disk can't be used, while the last good ones are shown.
    broken: Option<String>,
    offline: Option<String>,
    failed: Option<String>,
    programs: BTreeMap<String, Program>,
    collapsed: Collapsed,
    selected: Option<String>,
    focus: bool,
}

impl App {
    /// Builds the window without showing it.
    pub fn new(config: Config) -> Result<Rc<Self>> {
        let project = Project::load(&config.project)?;
        let window = AppWindow::new()?;
        window.set_name(format!("{} - teia", project.root().title).into());
        let ask = backend::start(config.clone(), |news| {
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.news(news)));
        });
        let pane = Pane::new(window.as_weak(), ask, |event| {
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.pane.event(event)));
        });
        let app = Rc::new(Self {
            window,
            config,
            pane,
            rows: Rc::default(),
            cards: Rc::default(),
            text: Rc::default(),
            view: RefCell::new(View {
                project,
                broken: None,
                offline: None,
                failed: None,
                programs: BTreeMap::new(),
                collapsed: Collapsed::new(),
                selected: None,
                focus: false,
            }),
        });
        CURRENT.with(|current| *current.borrow_mut() = Rc::downgrade(&app));
        app.connect();
        app.refresh();
        Ok(app)
    }

    pub fn window(&self) -> &AppWindow {
        &self.window
    }

    fn connect(self: &Rc<Self>) {
        let teia = self.window.global::<Teia>();
        teia.set_rows(ModelRc::from(self.rows.clone()));
        teia.set_cards(ModelRc::from(self.cards.clone()));
        teia.set_text(ModelRc::from(self.text.clone()));
        teia.set_screen(ModelRc::from(self.pane.rows.clone()));

        // The window belongs to the app, so its callbacks hold the app weakly.
        macro_rules! on {
            ($set:ident, |$app:ident $(, $arg:ident)*| $body:expr) => {
                teia.$set({
                    let app = Rc::downgrade(self);
                    move |$($arg),*| if let Some($app) = app.upgrade() { $body; }
                });
            };
        }
        let mods = |shift, ctrl, alt, logo| Mods {
            shift,
            ctrl,
            alt,
            logo,
        };
        on!(on_select, |app, id| app.select(Some(&id)));
        on!(on_deselect, |app| app.select(None));
        on!(on_open, |app, id| app.open(&id));
        on!(on_toggle, |app, id| app.toggle(&id));
        on!(on_switch_view, |app| app.switch_view());
        on!(on_next_needing, |app| app.next_needing());
        on!(on_create, |app, kind, parent| app.create(kind, &parent));
        on!(on_follow, |app, link| app.follow(&link));
        on!(on_screen_resized, |app, w, h, scale| app
            .pane
            .resized(w, h, scale));
        on!(on_screen_focus, |app, focused| app.pane.focus(focused));
        on!(on_screen_key, |app,
                            text,
                            shift,
                            ctrl,
                            alt,
                            logo,
                            repeat,
                            pressed| {
            let action = match (pressed, repeat) {
                (true, false) => Action::Press,
                (true, true) => Action::Repeat,
                (false, _) => Action::Release,
            };
            let ended = app.selected_program() == Some(Program::Ended);
            app.pane
                .key(&text, mods(shift, ctrl, alt, logo), action, ended)
        });
        on!(on_screen_mouse, |app,
                              kind,
                              button,
                              x,
                              y,
                              shift,
                              ctrl,
                              alt| {
            app.pane
                .mouse(kind, button, x, y, mods(shift, ctrl, alt, false))
        });
        on!(on_screen_wheel, |app, delta, x, y, shift, ctrl, alt| {
            app.pane.wheel(delta, x, y, mods(shift, ctrl, alt, false))
        });
    }

    fn selected_program(&self) -> Option<Program> {
        let view = self.view.borrow();
        view.programs.get(view.selected.as_ref()?).cloned()
    }

    fn news(&self, news: News) {
        let mut view = self.view.borrow_mut();
        match news {
            News::Online => view.offline = None,
            News::Offline(reason) => view.offline = Some(reason),
            News::States(programs) => {
                view.programs = programs;
                view.failed = None;
            }
            News::Failed { node, reason } => {
                let title = view.project.get(&node).map_or(&node, |n| &n.title);
                view.failed = Some(format!("{title} didn't start: {reason}"));
            }
        }
        drop(view);
        self.refresh();
    }

    pub fn reload(&self) {
        let mut view = self.view.borrow_mut();
        match Project::load(&self.config.project) {
            Ok(project) => {
                view.project = project;
                view.broken = None;
                let gone = |id: &String| view.project.get(id).is_none();
                if view.selected.as_ref().is_some_and(gone) {
                    view.selected = None;
                    view.focus = false;
                }
            }
            Err(error) => view.broken = Some(format!("{error:#}")),
        }
        drop(view);
        self.refresh();
    }

    pub fn select(&self, id: Option<&str>) {
        let mut view = self.view.borrow_mut();
        view.selected = id
            .filter(|id| view.project.get(id).is_some())
            .map(str::to_owned);
        if let Some(id) = view.selected.clone() {
            // A hidden node can't be shown as selected.
            let mut at = view.project.get(&id).and_then(|n| n.parent.clone());
            while let Some(parent) = at {
                view.collapsed.remove(&parent);
                at = view.project.get(&parent).and_then(|n| n.parent.clone());
            }
        } else {
            view.focus = false;
        }
        drop(view);
        self.refresh();
        self.reveal();
    }

    fn reveal(&self) {
        let selected = self.cards.iter().find(|card| card.selected);
        if let Some(card) = selected {
            let (width, height) = layout::CARD;
            self.window
                .invoke_reveal(card.x + width / 2., card.y + height / 2.);
        }
    }

    pub fn open(&self, id: &str) {
        self.view.borrow_mut().focus = true;
        self.select(Some(id));
    }

    fn switch_view(&self) {
        let mut view = self.view.borrow_mut();
        view.focus = !view.focus && view.selected.is_some();
        drop(view);
        self.refresh();
    }

    fn toggle(&self, id: &str) {
        let mut view = self.view.borrow_mut();
        if !view.collapsed.remove(id) {
            view.collapsed.insert(id.to_owned());
        }
        drop(view);
        self.refresh();
    }

    /// Steps through the nodes that need the user, in the order of the tree.
    fn next_needing(&self) {
        let view = self.view.borrow();
        let all = layout::tree(&view.project, &Collapsed::new());
        let ids: Vec<_> = all.iter().map(|row| row.node.id.as_str()).collect();
        let after = view
            .selected
            .as_ref()
            .and_then(|s| ids.iter().position(|id| id == s))
            .map_or(0, |at| at + 1);
        let next = (0..ids.len())
            .map(|n| ids[(after + n) % ids.len()])
            .find(|id| view.needs_you(id))
            .map(str::to_owned);
        drop(view);
        if let Some(id) = next {
            self.select(Some(&id));
        }
    }

    fn create(&self, kind: ui::Kind, parent: &str) {
        let (kind, title) = match kind {
            ui::Kind::Agent => (Kind::Agent, "New agent"),
            ui::Kind::Note => (Kind::Note, "New note"),
            ui::Kind::Terminal => (Kind::Terminal, "New terminal"),
        };
        let node = NewNode {
            kind,
            title: title.into(),
            parent: (!parent.is_empty()).then(|| parent.to_owned()),
            body: String::new(),
        };
        match Project::create(&self.config.project, node) {
            Ok(id) => {
                self.reload();
                self.select(Some(&id));
            }
            Err(error) => {
                self.view.borrow_mut().failed = Some(format!("{error:#}"));
                self.refresh();
            }
        }
    }

    fn follow(&self, link: &str) {
        if let Some(id) = link.strip_prefix("node:") {
            self.select(Some(id));
        }
    }

    /// Brings the window in line with the state.
    fn refresh(&self) {
        let view = self.view.borrow();
        let teia = self.window.global::<Teia>();
        let project = &view.project;

        let rows = layout::tree(project, &view.collapsed)
            .into_iter()
            .map(|row| ui::TreeRow {
                node: view.info(row.node),
                depth: row.depth as i32,
                inside: project.inside(&row.node.id).len() as i32,
                collapsed: view.collapsed.contains(&row.node.id),
                selected: view.is_selected(&row.node.id),
            })
            .collect();
        update(&self.rows, rows);

        let map = layout::map(project, &view.collapsed);
        teia.set_map_width(map.width);
        teia.set_map_height(map.height);
        let lines = layout::lines(project, &map, view.selected.as_deref());
        teia.set_strong(lines.strong.lines.into());
        teia.set_strong_arrows(lines.strong.arrows.into());
        teia.set_faint(lines.faint.lines.into());
        teia.set_faint_arrows(lines.faint.arrows.into());
        let cards = map
            .cards
            .iter()
            .filter_map(|card| {
                Some(ui::Card {
                    node: view.info(project.get(&card.id)?),
                    x: card.x,
                    y: card.y,
                    leftward: card.leftward,
                    inside: project.inside(&card.id).len() as i32,
                    collapsed: view.collapsed.contains(&card.id),
                    selected: view.is_selected(&card.id),
                })
            })
            .collect();
        update(&self.cards, cards);

        teia.set_needing(
            project
                .nodes
                .iter()
                .filter(|n| view.needs_you(&n.id))
                .count() as i32,
        );
        let problem = [&view.broken, &view.offline, &view.failed]
            .into_iter()
            .flatten()
            .next();
        teia.set_problem(problem.cloned().unwrap_or_default().into());

        let selected = view.selected.as_ref().and_then(|id| project.get(id));
        teia.set_has_selection(selected.is_some());
        teia.set_selected(selected.map(|n| view.info(n)).unwrap_or_default());
        match selected.filter(|_| view.focus) {
            Some(node) if view.has_terminal(node) => {
                update(&self.text, vec![]);
                teia.set_terminal(true);
                self.pane.show(node, project.dir_of(node));
            }
            shown => {
                self.pane.leave();
                teia.set_terminal(false);
                update(
                    &self.text,
                    shown.map_or_else(Vec::new, |n| text::blocks(&n.body)),
                );
            }
        }
        teia.set_focus(view.focus);
    }
}

impl View {
    fn is_selected(&self, id: &str) -> bool {
        self.selected.as_deref() == Some(id)
    }

    /// What a node's program is doing. Without Rex, nobody knows.
    fn program(&self, id: &str) -> Option<&Program> {
        self.programs.get(id).filter(|_| self.offline.is_none())
    }

    fn needs_you(&self, id: &str) -> bool {
        matches!(self.program(id), Some(Program::NeedsYou(_)))
    }

    /// An agent with a summary shows that instead, until it runs again.
    fn has_terminal(&self, node: &Node) -> bool {
        match node.kind {
            Kind::Note => false,
            Kind::Terminal => true,
            Kind::Agent => node.summary.is_none() || self.programs.contains_key(&node.id),
        }
    }

    fn info(&self, node: &Node) -> ui::NodeInfo {
        let program = self.program(&node.id);
        let agent = node.kind == Kind::Agent;
        let (status, name) = match (node.kind, program) {
            (Kind::Note, _) => (Status::None, ""),
            (_, None | Some(Program::Ended)) if agent => (Status::Asleep, "Asleep"),
            (_, None | Some(Program::Ended)) => (Status::Off, "Off"),
            (_, Some(Program::Idle)) => (Status::Idle, "Idle"),
            (_, Some(Program::Working)) if agent => (Status::Working, "Working"),
            (_, Some(Program::Working)) => (Status::Working, "Running"),
            (_, Some(Program::NeedsYou(_))) => (Status::NeedsYou, "Needs you"),
        };
        let more = match program {
            Some(Program::NeedsYou(question)) => question.clone(),
            _ => node.gist(),
        };
        let tip: Vec<_> = [name, &more]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();

        let hidden = if self.collapsed.contains(&node.id) {
            let inside = self.project.inside(&node.id);
            inside.iter().filter(|n| self.needs_you(&n.id)).count()
        } else {
            0
        };
        let attention = match hidden {
            0 if status == Status::NeedsYou => name.to_owned(),
            0 => String::new(),
            1 => "1 needs you".into(),
            n => format!("{n} need you"),
        };
        ui::NodeInfo {
            id: node.id.as_str().into(),
            kind: match node.kind {
                Kind::Agent => ui::Kind::Agent,
                Kind::Note => ui::Kind::Note,
                Kind::Terminal => ui::Kind::Terminal,
            },
            title: node.title.as_str().into(),
            status,
            tip: tip.join("\n").into(),
            attention: attention.into(),
        }
    }
}

/// Changes only what differs, so that hover and keyboard focus stay where they are.
fn update<T: Clone + PartialEq + 'static>(model: &VecModel<T>, new: Vec<T>) {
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
