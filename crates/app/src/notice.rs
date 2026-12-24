//! The toast: what was just taken away or replaced, by the user or by Claude, and how to get it back.

use crate::{model::Model, typing::Draft, update::Effect};
use teia_core::{Refusal, Undoable};

/// What a toast is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// These can be undone, the latest first. The toast is about that one, and counts the others.
    Lost(Vec<Loss>),
    /// This was taken back.
    Undone(Undoable),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Loss {
    Change(Undoable),
    Text(Dropped),
}

/// What the user had typed in a note and then gave up. It was never in a file, so only the window has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dropped {
    pub node: String,
    pub draft: Draft,
    /// The latest change at that time.
    after: Option<u64>,
}

/// Takes in what can be undone now, and tells about what's new.
pub fn follow(model: &mut Model, undo: Vec<Undoable>) -> Option<Effect> {
    let known = &model.known;
    // An older one can become possible again, or be offered for the first time once others are undone.
    let new = undo.iter().take_while(|change| !known.contains(&change.id));
    let news = new.filter(|change| change.did.is_destructive(&change.by));
    let news: Vec<_> = news.cloned().map(Loss::Change).collect();
    model.known.extend(undo.iter().map(|change| change.id));
    model.undo = undo;
    tidy(model);
    (!news.is_empty()).then(|| tell(model, news))
}

/// The user gives up what they typed in a note.
pub fn dropped(model: &mut Model, node: &str) -> Option<Effect> {
    let draft = model.typing.drafts.get(node);
    let text = Dropped {
        node: node.into(),
        draft: draft.filter(|draft| draft.is_unsaved())?.clone(),
        after: model.undo.first().map(|change| change.id),
    };
    model.dropped.push(text.clone());
    Some(tell(model, vec![Loss::Text(text)]))
}

/// This was undone. The toast goes on to the next one that it was about.
pub fn undone(model: &mut Model, change: Undoable) -> Effect {
    if !matches!(model.notice, Some(Notice::Lost(_))) {
        model.notice = Some(Notice::Undone(change));
    }
    Effect::HideNoticeSoon
}

/// Undoes what the toast is about, even if something else has happened since.
pub fn undo_shown(model: &mut Model) -> Vec<Effect> {
    let shown = match &model.notice {
        Some(Notice::Lost(losses)) => losses.first().cloned(),
        Some(Notice::Undone(_)) | None => None,
    };
    shown.map_or(vec![], |loss| take_back(model, loss))
}

/// Undoes what was done last, whether or not there's a toast about it.
pub fn undo_latest(model: &mut Model) -> Vec<Effect> {
    let text = model.dropped.last();
    let text = text.filter(|text| !is_older(model, text)).cloned();
    let change = || model.undo.first().cloned().map(Loss::Change);
    let latest = text.map(Loss::Text).or_else(change);
    latest.map_or(vec![], |loss| take_back(model, loss))
}

/// Whether there was a change after the user gave up this text.
fn is_older(model: &Model, text: &Dropped) -> bool {
    let at = |after| model.undo.iter().position(|change| change.id == after);
    match text.after {
        Some(after) => at(after).is_some_and(|at| at > 0),
        None => !model.undo.is_empty(),
    }
}

fn take_back(model: &mut Model, loss: Loss) -> Vec<Effect> {
    match loss {
        Loss::Change(change) => vec![Effect::Undo(change)],
        Loss::Text(text) => bring_back(model, text),
    }
}

/// The user has to choose again, unless the file is as it was before.
fn bring_back(model: &mut Model, text: Dropped) -> Vec<Effect> {
    let Dropped { node, draft, .. } = &text;
    let title = draft.title.clone();
    let typing = &mut model.typing;
    if !typing.bring_back(&model.project, node, draft.clone()) {
        model.problems.refused = Some(Refusal::Moved { title }.to_string());
        return vec![];
    }
    model.dropped.retain(|other| *other != text);
    tidy(model);
    let save = model.typing.is_waiting().then_some(Effect::SaveSoon);
    save.into_iter().chain([Effect::HideNoticeSoon]).collect()
}

/// News comes on top of what the toast tells already.
fn tell(model: &mut Model, mut news: Vec<Loss>) -> Effect {
    if let Some(Notice::Lost(older)) = model.notice.take() {
        news.extend(older);
    }
    model.notice = Some(Notice::Lost(news));
    Effect::HideNoticeSoon
}

/// Drops what's no longer possible.
fn tidy(model: &mut Model) {
    let (undo, dropped) = (&model.undo, &model.dropped);
    if let Some(Notice::Lost(losses)) = &mut model.notice {
        losses.retain(|loss| match loss {
            Loss::Change(change) => undo.contains(change),
            Loss::Text(text) => dropped.contains(text),
        });
        if losses.is_empty() {
            model.notice = None;
        }
    }
}
