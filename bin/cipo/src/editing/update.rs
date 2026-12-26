//! What naming a node and writing a note do to the model, and what comes of saving them.

use crate::{
    edges,
    editing::KindName,
    editing::Leave,
    editing::Naming,
    editing::NewName,
    editing::Save,
    editing::TextProblem,
    editing::text,
    model::LostName,
    model::Model,
    model::RenamedKind,
    update::{Effect, Failed, TextClick, close_missing, select, use_loaded},
};
use cipo_core::{AppliedChange, Command, Edit, Kind, Refusal};

pub(crate) fn rename(model: &mut Model, node: &str, row: Option<String>) -> Vec<Effect> {
    // The bar shows the selected node.
    let effects = match row {
        Some(_) => vec![],
        None => select(model, node),
    };
    start_naming(model, node, row, false);
    effects
}

/// A name that couldn't be saved keeps its field, or it would be lost.
pub(crate) fn start_naming(model: &mut Model, node: &str, row: Option<String>, new: bool) {
    let node = model.project.get(node);
    if let (Some(node), None) = (node, &model.typing.naming) {
        model.typing.naming = Some(Naming {
            new,
            ..Naming::node_at(node, row)
        });
    }
}

pub(crate) fn leave_name(model: &mut Model, leave: Leave) -> Vec<Effect> {
    let alone = model
        .typing
        .naming
        .as_ref()
        .is_some_and(|naming| naming.alone);
    let kind = model.typing.named_kind().map(edges::key_of);
    match model.typing.finish_name(&model.project, leave) {
        Some(NewName::Node(name)) => save(model, Some(name)),
        Some(NewName::Kind(name)) => {
            let kind = Effect::Save(Save::Kind(name));
            save(model, None).into_iter().chain([kind]).collect()
        }
        None => {
            let mut effects = save(model, None);
            // The field has closed, because it has the old name.
            if leave == Leave::Enter && model.typing.naming.is_none() {
                effects.extend(kind.map(Effect::FocusKind));
                if alone {
                    effects.extend(edges::enter(model));
                }
            }
            effects
        }
    }
}

/// The row with the field is about to go.
pub(crate) fn leave_kind(model: &mut Model) -> Vec<Effect> {
    if model.typing.named_kind().is_some() {
        leave_name(model, Leave::Elsewhere)
    } else {
        vec![]
    }
}

pub(crate) fn stop_typing(model: &mut Model) -> Vec<Effect> {
    model.typing.editing = None;
    model.typing.tidy();
    close_missing(model);
    leave_name(model, Leave::Elsewhere)
}

/// Saves every text that can be, and this name.
pub(crate) fn save(model: &mut Model, name: Option<String>) -> Vec<Effect> {
    let edits = model.typing.edits(&model.project, name);
    let edits = edits.into_iter().map(Save::Edit);
    edits.map(Effect::Save).collect()
}

pub(crate) fn edit_text(model: &mut Model, place: Option<TextClick>) {
    let line = place.map(|place| text::clicked_line(&place));
    if let Some(node) = model
        .project
        .get(model.selected.as_deref().unwrap_or_default())
        && node.kind == Kind::Note
    {
        model.typing.edit(node, line);
    }
}

/// Starts editing one block of the selected note where it's shown.
pub(crate) fn edit_block(model: &mut Model, line: usize, lines: usize) -> Vec<Effect> {
    let note = model.selected().filter(|node| node.kind == Kind::Note);
    let note = note.filter(|node| !model.is_archived(node));
    model.typing.block = note.map(|node| super::BlockEdit {
        node: node.id.clone(),
        line,
        lines,
    });
    vec![]
}

/// The block says this now. It's saved at once, as a tick is.
pub(crate) fn block_done(model: &mut Model, new: &str) -> Vec<Effect> {
    let Some(block) = model.typing.block.take() else {
        return vec![];
    };
    let with = |text: &str| text::with_inside(text, block.line, block.lines, new);
    if let Some(draft) = model.typing.drafts.get_mut(&block.node) {
        if let Some(text) = with(&draft.text) {
            draft.text = text;
        }
        return save(model, None);
    }
    let node = model.project.get(&block.node);
    let edit = node.and_then(|node| {
        let text = with(&node.body).filter(|text| *text != node.body)?;
        Some(Effect::Apply(Command::Edit(Edit {
            node: node.id.clone(),
            seen: node.version(),
            title: None,
            text: Some(text),
            dir: None,
        })))
    });
    edit.into_iter().collect()
}

pub(crate) fn tick(model: &mut Model, line: usize) -> Vec<Effect> {
    let Some(id) = &model.selected else {
        return vec![];
    };
    if let Some(draft) = model.typing.drafts.get_mut(id) {
        if let Some(text) = text::ticked(&draft.text, line) {
            draft.text = text;
        }
        return save(model, None);
    }
    let node = model.project.get(id).filter(|node| node.kind == Kind::Note);
    let edit = node.and_then(|node| {
        Some(Effect::Apply(Command::Edit(Edit {
            node: node.id.clone(),
            seen: node.version(),
            title: None,
            text: Some(text::ticked(&node.body, line)?),
            dir: None,
        })))
    });
    edit.into_iter().collect()
}

pub(crate) fn saved(
    model: &mut Model,
    save: Save,
    result: Result<AppliedChange, Failed>,
) -> Vec<Effect> {
    match (save, result) {
        (Save::Edit(edit), Ok(done)) => {
            let naming = model
                .typing
                .naming
                .as_ref()
                .filter(|_| edit.title.is_some());
            let goes_on = naming.is_some_and(|n| n.alone && n.left == Some(Leave::Enter));
            model.typing.saved(&edit);
            let used = edit.text.is_some() && model.local.is_new_pin(&edit.node);
            if used {
                model.local.used(&edit.node);
            }
            let mut effects = use_done(model, done);
            effects.extend(used.then_some(Effect::SavePins));
            if goes_on {
                effects.extend(edges::enter(model));
            }
            effects
        }
        (Save::Kind(name), Ok(done)) => {
            model.typing.naming = None;
            model.renamed = Some(RenamedKind {
                from: name.link.kind.clone(),
                to: name.name.clone(),
            });
            let mut effects = use_done(model, done);
            if name.left == Leave::Enter {
                effects.push(Effect::FocusKind(new_row(name)));
            }
            effects
        }
        // The user is somewhere else already, and there's no field for it any more.
        (Save::Kind(name), Err(failed)) if name.left == Leave::Elsewhere => {
            model.typing.naming = None;
            model.problems.lost_name = Some(LostName::Leaving(failed.to_string()));
            vec![]
        }
        (Save::New { lost, .. }, Ok(done)) => {
            model.typing.drafts.remove(&lost);
            let was_open = model.typing.editing.take_if(|open| open.node == lost);
            let id = done.node.clone();
            let mut effects = use_done(model, done);
            if model.typing.editing.is_some() {
                // The user is writing in another note.
                return effects;
            }
            effects.extend(select(model, &id));
            if was_open.is_some() {
                model.focus = true;
                edit_text(model, None);
            }
            effects
        }
        // The newer files are here by now, so what still fits is sent once more.
        (Save::Edit(edit), Err(Failed::Refused(Refusal::Changed { .. })))
            if is_newer(model, &edit) =>
        {
            match edit.title {
                Some(_) => leave_name(model, Leave::Elsewhere),
                None => self::save(model, None),
            }
        }
        (save, Err(failed)) => {
            let problem = TextProblem {
                reason: failed.to_string(),
                can_pass: !matches!(failed, Failed::Refused(Refusal::Wrong(_))),
            };
            model.typing.not_saved(&save, problem);
            let later = model.typing.is_waiting().then_some(Effect::SaveLater);
            later.into_iter().collect()
        }
    }
}

pub(crate) fn use_done(model: &mut Model, done: AppliedChange) -> Vec<Effect> {
    let effects = use_loaded(model, done.loaded);
    model.problems.refused = done.warning;
    effects
}

/// The key that a row has once its kind has another name.
pub(crate) fn new_row(KindName { link, name, .. }: KindName) -> String {
    edges::key_of(&cipo_core::Link { kind: name, ..link })
}

/// Whether the node isn't as it was for this edit.
pub(crate) fn is_newer(model: &Model, edit: &Edit) -> bool {
    let node = model.project.get(&edit.node);
    node.is_none_or(|node| !node.version().same_content(edit.seen))
}
