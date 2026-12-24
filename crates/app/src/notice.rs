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

/// What the user had typed in a note and then gave up. It was never in a file, so only its toast has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dropped {
    pub node: String,
    pub draft: Draft,
}

/// Takes in what can be undone now, and tells about what was changed since the window last looked.
pub fn follow(model: &mut Model, undo: Vec<Undoable>, at: u64) -> Option<Effect> {
    let is_new = |change: &&Undoable| model.at < change.id && change.id <= at;
    let news = undo.iter().filter(is_new);
    let news = news.filter(|change| change.did.is_destructive(&change.by));
    let news: Vec<_> = news.cloned().map(Loss::Change).collect();
    (model.undo, model.at) = (undo, at);
    tidy(model);
    (!news.is_empty()).then(|| tell(model, news))
}

/// The user gives up what they typed in a note.
pub fn dropped(model: &mut Model, node: &str) -> Option<Effect> {
    let draft = model.typing.drafts.get(node);
    let text = Dropped {
        node: node.into(),
        draft: draft.filter(|draft| draft.is_unsaved())?.clone(),
    };
    Some(tell(model, vec![Loss::Text(text)]))
}

/// This was undone. The toast goes on to the next one that it was about.
pub fn undone(model: &mut Model, change: Undoable) -> Effect {
    if !matches!(model.notice, Some(Notice::Lost(_))) {
        model.notice = Some(Notice::Undone(change));
    }
    Effect::HideNoticeSoon
}

/// Undoes what the toast is about. Without one, it only shows what would be undone, because that can be old and
/// out of sight.
pub fn undo(model: &mut Model) -> Vec<Effect> {
    if model.typing.conflict(None).is_some() {
        // Its question is there in place of the toast.
        return vec![];
    }
    let shown = match &model.notice {
        Some(Notice::Lost(losses)) => losses.first().cloned(),
        Some(Notice::Undone(_)) | None => None,
    };
    match shown {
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
    if let Some(Notice::Lost(losses)) = &mut model.notice {
        losses.remove(0);
    }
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
    let undo = &model.undo;
    if let Some(Notice::Lost(losses)) = &mut model.notice {
        losses.retain(|loss| match loss {
            Loss::Change(change) => undo.contains(change),
            Loss::Text(_) => true,
        });
        if losses.is_empty() {
            model.notice = None;
        }
    }
}
