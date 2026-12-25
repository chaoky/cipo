//! The toast: what was just taken away or replaced, by the user or by Claude, and how to get it back.

use crate::{model::Model, model::typing::Draft, model::update::Effect};
use cipo_core::{Refusal, Undoable};

/// What can be undone, the latest first. The toast is about that one, and counts the others.
pub(crate) type Notice = Vec<Loss>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Loss {
    Change(Undoable),
    Text(Dropped),
}

/// What the user had typed in a note and then gave up. It was never in a file, so only its toast has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Dropped {
    pub node: String,
    pub draft: Draft,
}

/// Takes in what can be undone now, and tells about what was changed since the window last looked.
pub(crate) fn follow(model: &mut Model, undo: Vec<Undoable>, at: u64) -> Option<Effect> {
    let is_new = |change: &&Undoable| model.at < change.id && change.id <= at;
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
        None => {
            let latest = model.undo.first().cloned().map(Loss::Change);
            let told = latest.map(|loss| tell(model, vec![loss]));
            told.into_iter().collect()
        }
    }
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
            Loss::Text(_) => true,
        });
        if losses.is_empty() {
            model.notice = None;
        }
    }
}
