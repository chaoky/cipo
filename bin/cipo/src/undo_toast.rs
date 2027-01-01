//! The toast: what was just taken away or replaced, by the user or by Claude, and how to get it back.

use crate::ui::Toast;
use crate::{editing::Draft, model::Model, update::Effect};
use cipo_core::{Actor, Detail, Verb, label};
use cipo_core::{Refusal, UndoableChange};

/// What can be undone, the latest first. The toast is about that one, and counts the others.
pub(crate) type Notice = Vec<Loss>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Loss {
    Change(UndoableChange),
    Text(Dropped),
    CardPlace(ForgottenCardPlace),
}

/// Where the user had put a card on the map themselves, before Back to layout. Places are kept on this computer
/// only, outside the project's undo log, so only its toast has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ForgottenCardPlace {
    pub node: String,
    pub title: String,
    pub place: [i32; 2],
}

/// What the user had typed in a note and then gave up. It was never in a file, so only its toast has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Dropped {
    pub node: String,
    pub draft: Draft,
}

/// Takes in what can be undone now, and tells about what was changed since the window last looked.
pub(crate) fn follow(model: &mut Model, undo: Vec<UndoableChange>, at: u64) -> Option<Effect> {
    let is_new = |change: &&UndoableChange| model.at < change.id && change.id <= at;
    let news = undo.iter().filter(is_new);
    let news = news.filter(|change| change.did.is_destructive(&change.by));
    let news: Vec<_> = news.cloned().map(Loss::Change).collect();
    (model.undo, model.at) = (undo, at);
    tidy(model);
    (!news.is_empty()).then(|| tell(model, news))
}

/// The user gives up what they typed in a note.
pub(crate) fn dropped(model: &mut Model, node: &str) -> Option<Effect> {
    let draft = model.typing.drafts.get(node);
    let text = Dropped {
        node: node.into(),
        draft: draft.filter(|draft| draft.is_unsaved())?.clone(),
    };
    Some(tell(model, vec![Loss::Text(text)]))
}

/// The user put a card back in the layout.
pub(crate) fn forgot_card_place(model: &mut Model, forgotten: ForgottenCardPlace) -> Effect {
    tell(model, vec![Loss::CardPlace(forgotten)])
}

/// Undoes what the toast is about. Without one, it only shows what would be undone, because that can be old and
/// out of sight.
pub(crate) fn undo(model: &mut Model) -> Vec<Effect> {
    if model.typing.conflict(None).is_some() {
        // Its question is there in place of the toast.
        return vec![];
    }
    let shown = model.notice.as_ref().and_then(|losses| losses.first());
    match shown.cloned() {
        Some(Loss::Change(change)) => vec![Effect::Undo(change)],
        Some(Loss::Text(text)) => bring_back(model, text),
        Some(Loss::CardPlace(forgotten)) => put_card_back_where_the_user_had_it(model, forgotten),
        None => {
            let latest = model.undo.first().cloned().map(Loss::Change);
            let told = latest.map(|loss| tell(model, vec![loss]));
            told.into_iter().collect()
        }
    }
}

/// Unless the user has placed it again since.
fn put_card_back_where_the_user_had_it(
    model: &mut Model,
    ForgottenCardPlace { node, place, .. }: ForgottenCardPlace,
) -> Vec<Effect> {
    model.local.places.entry(node).or_insert(place);
    if let Some(losses) = &mut model.notice {
        losses.remove(0);
    }
    tidy(model);
    vec![Effect::SavePlaces, Effect::HideNoticeSoon]
}

/// The user has to choose again, unless the file is as it was before.
fn bring_back(model: &mut Model, Dropped { node, draft }: Dropped) -> Vec<Effect> {
    let title = draft.title.clone();
    if !model.typing.bring_back(&model.project, &node, draft) {
        model.problems.refused = Some(Refusal::Moved { title }.to_string());
        return vec![];
    }
    if let Some(losses) = &mut model.notice {
        losses.remove(0);
    }
    tidy(model);
    let save = model.typing.is_waiting().then_some(Effect::SaveSoon);
    save.into_iter().chain([Effect::HideNoticeSoon]).collect()
}

/// News comes on top of what the toast tells already.
fn tell(model: &mut Model, mut news: Vec<Loss>) -> Effect {
    news.extend(model.notice.take().into_iter().flatten());
    model.notice = Some(news);
    Effect::HideNoticeSoon
}

/// Drops what's no longer possible.
fn tidy(model: &mut Model) {
    let undo = &model.undo;
    if let Some(losses) = &mut model.notice {
        losses.retain(|loss| match loss {
            Loss::Change(change) => undo.contains(change),
            Loss::Text(_) | Loss::CardPlace(_) => true,
        });
        if losses.is_empty() {
            model.notice = None;
        }
    }
}

pub(crate) fn toast(model: &Model, notice: &Notice) -> Toast {
    let latest = notice.first().map(|loss| what_happened(model, loss));
    Toast {
        text: latest.unwrap_or_default().into(),
        more: notice.len().saturating_sub(1) as i32,
    }
}

pub(crate) fn what_happened(model: &Model, loss: &Loss) -> String {
    let change = match loss {
        Loss::Change(change) => change,
        Loss::Text(text) => return format!("Dropped your text of \"{}\"", text.draft.title),
        Loss::CardPlace(forgotten) => {
            return format!("Put \"{}\" back in the layout", forgotten.title);
        }
    };
    let what = what_changed(change);
    match &change.by {
        Actor::Agent(id) if is_own_edit(change, id) => {
            format!("\"{}\" changed itself", change.title)
        }
        Actor::User => label(&what),
        Actor::Agent(id) => match model.project.node(id) {
            Some(agent) => format!("\"{}\" {what}", agent.title),
            None => format!("An agent {what}"),
        },
    }
}

/// As when an agent saves its recap.
pub(crate) fn is_own_edit(change: &UndoableChange, agent: &str) -> bool {
    change.did == Verb::Edit && change.detail.is_none() && change.node == agent
}

pub(crate) fn what_changed(change: &UndoableChange) -> String {
    let title = &change.title;
    match (&change.detail, change.did) {
        (Some(Detail::Edge { from, to }), did) => {
            let what = match did {
                Verb::AddEdge => "added",
                Verb::MoveEdge => "moved",
                _ => "removed",
            };
            format!("{what} \"{from}\" → \"{to}\"")
        }
        (Some(Detail::NewNote { title }), _) => format!("added \"{title}\""),
        (Some(Detail::Renamed { from, to }), did) => {
            let (from, to) = (name_of(did, from), name_of(did, to));
            format!("renamed \"{from}\" to \"{to}\"")
        }
        (Some(Detail::Inside(count)), _) => format!("archived \"{title}\" with {count} inside"),
        (
            Some(Detail::FromAnotherCopy {
                nodes: 1,
                other_copy_name,
            }),
            _,
        ) => {
            format!("synced \"{title}\" from {other_copy_name}")
        }
        (
            Some(Detail::FromAnotherCopy {
                nodes,
                other_copy_name,
            }),
            _,
        ) => {
            format!(
                "synced \"{title}\" and {} more from {other_copy_name}",
                nodes - 1
            )
        }
        (_, Verb::Archive) => format!("archived \"{title}\""),
        (_, Verb::Delete) => format!("deleted \"{title}\""),
        (_, Verb::EditKind) => format!("changed the look of \"{title}\""),
        _ => format!("changed \"{title}\""),
    }
}

/// A kind of edge is shown with a capital letter, and a node's title as it is.
pub(crate) fn name_of(did: Verb, name: &str) -> String {
    if did == Verb::EditKind {
        label(name)
    } else {
        name.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{update::tests::sample, view::view};

    #[test]
    fn a_toast_says_who_did_it() {
        let mut model = sample();
        for (by, text) in [
            (Actor::User, "Deleted \"Email receipts\""),
            (
                Actor::Agent("pay".into()),
                "\"Checkout\" deleted \"Email receipts\"",
            ),
            (
                Actor::Agent("gone".into()),
                "An agent deleted \"Email receipts\"",
            ),
        ] {
            model.notice = Some(vec![Loss::Change(UndoableChange {
                id: 1,
                by,
                did: Verb::Delete,
                node: "mail".into(),
                title: "Email receipts".into(),
                detail: None,
            })]);
            let toast = view(&model).toast.unwrap();
            assert_eq!(toast.text, text);
        }
    }

    #[test]
    fn an_agent_that_saves_its_recap_is_named_once() {
        let mut model = sample();
        let mut told = |by: &str| {
            model.notice = Some(vec![Loss::Change(UndoableChange {
                id: 1,
                by: Actor::Agent(by.into()),
                did: Verb::Edit,
                node: "pay".into(),
                title: "Checkout".into(),
                detail: None,
            })]);
            view(&model).toast.unwrap().text
        };
        assert_eq!(told("pay"), "\"Checkout\" changed itself");
        assert_eq!(told("mail"), "\"Email receipts\" changed \"Checkout\"");
    }

    #[test]
    fn a_sync_names_a_node_and_counts_the_others() {
        let mut change = UndoableChange {
            id: 1,
            by: Actor::User,
            did: Verb::Sync,
            node: "pay".into(),
            title: "Checkout".into(),
            detail: Some(Detail::FromAnotherCopy {
                nodes: 3,
                other_copy_name: "your PDS".into(),
            }),
        };
        assert_eq!(
            label(&what_changed(&change)),
            "Synced \"Checkout\" and 2 more from your PDS"
        );
        change.detail = Some(Detail::FromAnotherCopy {
            nodes: 1,
            other_copy_name: "your PDS".into(),
        });
        assert_eq!(what_changed(&change), "synced \"Checkout\" from your PDS");
    }

    #[test]
    fn an_edge_is_named_whether_it_is_new_or_gone() {
        for (did, what) in [(Verb::AddEdge, "added"), (Verb::RemoveEdge, "removed")] {
            let change = UndoableChange {
                id: 1,
                by: Actor::User,
                did,
                node: "pay".into(),
                title: "Checkout".into(),
                detail: Some(Detail::Edge {
                    from: "Checkout".into(),
                    to: "Email".into(),
                }),
            };
            let edge = "\"Checkout\" → \"Email\"";
            assert_eq!(what_changed(&change), format!("{what} {edge}"));
        }
    }
}
