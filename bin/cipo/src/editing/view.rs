//! How a name and a note being typed look, and a conflict with somebody else's change.

use crate::{
    edges,
    editing::DraftState,
    editing::Named,
    model::Model,
    ui::Conflict,
    update::what_became_of,
    view::{Focus, Name},
};
use cipo_core::layout::Row;

pub(crate) fn name(model: &Model, rows: &[Row], loose: &[Row]) -> Option<Name> {
    let naming = model.typing.naming.as_ref()?;
    let is_shown = |key: &&String| rows.iter().chain(loose).any(|row| row.key == **key);
    let (row, of_kind) = match &naming.what {
        Named::Node { row, .. } => (row.as_ref().filter(is_shown).cloned(), false),
        Named::Kind(link) => (Some(edges::key_of(link)), true),
    };
    Some(Name {
        row,
        of_kind,
        text: naming.text.clone(),
        touched: naming.text != naming.was,
        stuck: naming.problem.is_some(),
        new: naming.new,
    })
}

pub(crate) fn conflict(model: &Model) -> Option<Conflict> {
    let (id, draft) = model.typing.conflict(model.selected.as_deref())?;
    let as_new = ("Keep as new", "Drop");
    let (what, (keep, drop)) = match draft.state {
        DraftState::Deleted => (what_became_of(&model.project, id), as_new),
        DraftState::NotANote => ("is no longer a note", as_new),
        _ => ("was changed", ("Keep mine", "Use theirs")),
    };
    Some(Conflict {
        node: id.into(),
        text: format!("\"{}\" {what}", draft.title).into(),
        keep: keep.into(),
        drop: drop.into(),
    })
}

/// Also for a note that was deleted while the user typed.
pub(crate) fn editor(model: &Model) -> Option<Focus> {
    let (editing, draft) = model.typing.open_draft().filter(|_| model.focus)?;
    Some(Focus::Editor {
        node: editing.node.clone(),
        text: draft.text.clone(),
        caret: editing.caret,
        cursor_line: editing.cursor_line,
    })
}
