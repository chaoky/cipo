//! What each message changes. Nothing here touches the window, the files or Rex.

use crate::{model::Model, programs::News};
use teia_core::{
    Kind, NewNode, Project,
    layout::{Collapsed, tree},
};

pub enum Message {
    Select(String),
    Deselect,
    /// Selects a node and shows it at full size.
    Open(String),
    /// Hides or shows what's inside a node.
    Toggle(String),
    SwitchView,
    /// Goes to the next node that needs the user.
    NextNeeding,
    Create {
        kind: Kind,
        /// The root when empty.
        parent: Option<String>,
    },
    /// A link in a text.
    Follow(String),
    /// The project's files were read again.
    Loaded(Result<Project, String>),
    /// A node's ID, with the project it's in now.
    Created(Result<(String, Project), String>),
    News(News),
}

/// What's left to do outside the model.
#[derive(Debug)]
pub enum Effect {
    Create(NewNode),
    /// Bring the selected node into view.
    Reveal,
}

pub fn update(model: &mut Model, message: Message) -> Option<Effect> {
    match message {
        Message::Select(id) => return select(model, &id),
        Message::Deselect => deselect(model),
        Message::Open(id) => {
            let effect = select(model, &id);
            model.focus = model.selected.is_some();
            return effect;
        }
        Message::Toggle(id) => toggle(&mut model.collapsed, id),
        Message::SwitchView => model.focus = !model.focus && model.selected.is_some(),
        Message::NextNeeding => {
            let id = next_needing(model)?;
            return select(model, &id);
        }
        Message::Create { kind, parent } => return Some(Effect::Create(new_node(kind, parent))),
        Message::Follow(link) => return select(model, link.strip_prefix("node:")?),
        Message::Loaded(Ok(project)) => use_project(model, project),
        Message::Loaded(Err(reason)) => model.problems.files = Some(reason),
        Message::Created(Ok((id, project))) => {
            use_project(model, project);
            return select(model, &id);
        }
        Message::Created(Err(reason)) => model.problems.failed = Some(reason),
        Message::News(news) => take_in(model, news),
    }
    None
}

/// Selects a node, or nothing when there is none with this ID.
fn select(model: &mut Model, id: &str) -> Option<Effect> {
    let Some(node) = model.project.get(id) else {
        deselect(model);
        return None;
    };
    // A hidden node can't be shown as selected.
    for ancestor in model.project.ancestors(node) {
        model.collapsed.remove(&ancestor.id);
    }
    model.selected = Some(node.id.clone());
    Some(Effect::Reveal)
}

fn deselect(model: &mut Model) {
    model.selected = None;
    model.focus = false;
}

fn toggle(collapsed: &mut Collapsed, id: String) {
    if !collapsed.remove(&id) {
        collapsed.insert(id);
    }
}

/// In the order of the tree, from the selected node on and round again.
fn next_needing(model: &Model) -> Option<String> {
    let everything = Collapsed::new();
    let rows = tree(&model.project, &everything);
    let selected = rows.iter().position(|row| model.is_selected(row.node));
    let start = selected.map_or(0, |at| at + 1);
    let mut round = rows.iter().cycle().skip(start).take(rows.len());
    round
        .find(|row| model.needs_you(row.node))
        .map(|row| row.node.id.clone())
}

fn new_node(kind: Kind, parent: Option<String>) -> NewNode {
    let title = match kind {
        Kind::Agent => "New agent",
        Kind::Note => "New note",
        Kind::Terminal => "New terminal",
    };
    NewNode {
        kind,
        title: title.into(),
        parent,
        body: String::new(),
    }
}

fn use_project(model: &mut Model, project: Project) {
    model.project = project;
    model.problems.files = None;
    if model.selected().is_none() {
        deselect(model);
    }
}

fn take_in(model: &mut Model, news: News) {
    match news {
        News::Online => model.problems.offline = None,
        News::Offline(reason) => model.problems.offline = Some(reason),
        News::Doing(programs) => {
            model.programs = programs;
            model.problems.failed = None;
        }
        News::Failed { node, reason } => {
            let title = model.project.get(&node).map_or(&node, |n| &n.title);
            model.problems.failed = Some(format!("{title} didn't start: {reason}"));
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::programs::Doing;
    use std::path::Path;

    pub fn sample() -> Model {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/bike-shop");
        Model::new(Project::load(&folder).unwrap())
    }

    pub fn ask(model: &mut Model, nodes: &[&str]) {
        let asks = nodes
            .iter()
            .map(|id| (id.to_string(), Doing::NeedsYou("Which?".into())));
        update(model, Message::News(News::Doing(asks.collect())));
    }

    #[test]
    fn next_needing_goes_round() {
        let mut model = sample();
        assert!(update(&mut model, Message::NextNeeding).is_none());
        ask(&mut model, &["dev", "card"]);
        let mut visit = || {
            update(&mut model, Message::NextNeeding);
            model.selected.clone().unwrap()
        };
        assert_eq!([visit(), visit(), visit()], ["card", "dev", "card"]);
    }

    #[test]
    fn selecting_opens_what_hides_the_node() {
        let mut model = sample();
        update(&mut model, Message::Toggle("root".into()));
        update(&mut model, Message::Toggle("pay".into()));
        update(&mut model, Message::Select("card".into()));
        assert!(model.collapsed.is_empty());
        update(&mut model, Message::Follow("node:nobody".into()));
        assert_eq!(model.selected, None);
    }

    #[test]
    fn a_node_that_disappears_is_closed() {
        let mut model = sample();
        update(&mut model, Message::Open("mail".into()));
        let mut project = model.project.clone();
        project.nodes.retain(|n| n.id != "mail");
        update(&mut model, Message::Loaded(Ok(project)));
        assert!(model.selected.is_none() && !model.focus);
    }

    #[test]
    fn nobody_needs_the_user_while_rex_is_away() {
        let mut model = sample();
        ask(&mut model, &["dev"]);
        let away = News::Offline("Rex isn't running".into());
        update(&mut model, Message::News(away));
        assert!(update(&mut model, Message::NextNeeding).is_none());
        assert_eq!(model.problems.worst(), Some("Rex isn't running"));
        update(&mut model, Message::News(News::Online));
        assert!(update(&mut model, Message::NextNeeding).is_some());
    }
}
