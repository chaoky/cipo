//! What the user is typing: a node's name, and the texts of notes. Files change under it all the time, by
//! Claude, git or an editor. So what's typed is only given up once a file has it, or the user says so.

pub(crate) mod smart_typing;
pub(crate) mod source;
pub(crate) mod text;
pub(crate) mod update;
pub(crate) mod view;

use crate::editing::text::{end_of_line, line_number_at_byte_offset};
use cipo_core::{Edit, Kind, Link, NewNode, Node, Project, label, renamed};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Typing {
    pub naming: Option<Naming>,
    /// The note whose text is open for editing.
    pub editing: Option<Editing>,
    /// Notes whose text was opened, by ID. Each is kept until its file has it.
    pub drafts: BTreeMap<String, Draft>,
    /// One block of a note that's edited where it's shown, without its markdown marks.
    pub block: Option<BlockEdit>,
}

/// A block of a note, by its lines in the note's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BlockEdit {
    pub node: String,
    pub line: usize,
    pub lines: usize,
}

/// A name that's being edited.
pub(crate) struct Naming {
    pub what: Named,
    pub text: String,
    /// The name it replaces, as the user knows it.
    pub was: String,
    /// The user has just made this node.
    pub new: bool,
    /// They made it without any edge, so after Enter they go on to those.
    pub alone: bool,
    /// How they last tried to leave it.
    pub left: Option<Leave>,
    pub problem: Option<NameProblem>,
}

/// What has the name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Named {
    Node {
        id: String,
        /// The key of the tree row it's edited in. Without one, that's in the bar.
        row: Option<String>,
    },
    /// A kind of edge, in the row of this one.
    Kind(Link),
}

/// A name to save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NewName {
    Node(String),
    Kind(KindName),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindName {
    /// The edge that the user renamed it at.
    pub link: Link,
    pub name: String,
    pub left: Leave,
}

pub(crate) enum NameProblem {
    /// Somebody else gave it another name. Only Enter replaces that.
    Renamed,
    /// It can't be saved, for this reason.
    Unsaved(String),
}

pub(crate) struct Editing {
    pub node: String,
    /// Where the cursor starts, in bytes.
    pub caret: usize,
    /// The line that the cursor is on now, by its number from 0. Its marks show fully.
    pub cursor_line: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Draft {
    pub title: String,
    /// What's typed.
    pub text: String,
    /// What the file said when the two were last the same.
    pub base: String,
    /// What Cipó has tried to save since. A save that fails halfway is finished later, so the file can
    /// still get any of these.
    pub sent: Vec<String>,
    pub state: DraftState,
    pub problem: Option<TextProblem>,
}

/// Why a text can't be saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TextProblem {
    pub reason: String,
    /// Trying the same again can help, as with a full disk.
    pub can_pass: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DraftState {
    Fine,
    /// The file has a text that the user hasn't seen. Nothing is saved until they choose.
    Changed,
    /// Or archived.
    Deleted,
    /// Somebody gave its node another kind.
    NotANote,
}

impl DraftState {
    /// There's no note that the text could be saved in.
    fn is_homeless(self) -> bool {
        matches!(self, Self::Deleted | Self::NotANote)
    }
}

/// A save of something that was typed.
#[derive(Clone, Debug)]
pub enum Save {
    Edit(Edit),
    /// The note with the ID in `lost` was deleted or archived, so its text goes into a new one.
    New {
        lost: String,
        note: NewNode,
    },
    Kind(KindName),
}

/// How the user stops typing a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leave {
    Enter,
    Elsewhere,
}

impl Typing {
    pub(crate) fn is_active(&self) -> bool {
        self.naming.is_some() || self.editing.is_some()
    }

    /// Opens a note's text. A draft that's still unsaved goes on.
    pub(crate) fn edit(&mut self, node: &Node, line: Option<usize>) {
        let draft = self.drafts.entry(node.id.clone());
        let draft = draft.or_insert_with(|| Draft::new(node));
        let caret = end_of_line(&draft.text, line);
        self.editing = Some(Editing {
            node: node.id.clone(),
            caret,
            cursor_line: line_number_at_byte_offset(&draft.text, caret),
        });
    }

    /// The text that's open, with the ID of its note.
    pub(crate) fn open_draft(&self) -> Option<(&Editing, &Draft)> {
        let editing = self.editing.as_ref()?;
        Some((editing, self.drafts.get(&editing.node)?))
    }

    /// The open text belongs to a note that's gone.
    pub(crate) fn is_orphan(&self) -> bool {
        let open = self.open_draft();
        open.is_some_and(|(_, draft)| draft.state.is_homeless())
    }

    /// The cursor of the open text has gone to another line.
    pub(crate) fn move_cursor_to_line(&mut self, line: usize) {
        if let Some(editing) = &mut self.editing {
            editing.cursor_line = line;
        }
    }

    /// Says whether there's something to save.
    pub(crate) fn type_text(&mut self, text: String) -> bool {
        let id = self.editing.as_ref().map(|editing| &editing.node);
        let Some(draft) = id.and_then(|id| self.drafts.get_mut(id)) else {
            return false;
        };
        draft.text = text;
        draft.can_be_saved()
    }

    /// Takes in how the project is now. Gives the name that was typed for a node that's gone from the map.
    pub(crate) fn follow(&mut self, before: &Project, project: &Project) -> Option<Naming> {
        for (id, draft) in &mut self.drafts {
            draft.rebase(project.get(id));
        }
        self.tidy();
        if let Some(naming) = &mut self.naming {
            naming.follow_kind(before, project);
        }
        self.naming.take_if(|name| match &name.what {
            Named::Node { id, .. } => project.get(id).is_none(),
            Named::Kind(_) => false,
        })
    }

    /// The edge whose kind is being renamed.
    pub(crate) fn named_kind(&self) -> Option<&Link> {
        match &self.naming.as_ref()?.what {
            Named::Kind(link) => Some(link),
            Named::Node { .. } => None,
        }
    }

    fn named_node(&self) -> Option<&str> {
        self.naming.as_ref()?.node()
    }

    /// Forgets the texts that are saved, but not the open one while it has a note.
    pub(crate) fn tidy(&mut self) {
        let open = self.editing.as_ref().map(|editing| &editing.node);
        self.drafts.retain(|id, draft| {
            draft.is_unsaved() || Some(id) == open && !draft.state.is_homeless()
        });
        let drafts = &self.drafts;
        self.editing
            .take_if(|open| !drafts.contains_key(&open.node));
    }

    /// The name to save, if any. Otherwise the field closes, or stays with the reason.
    pub(crate) fn finish_name(&mut self, project: &Project, leave: Leave) -> Option<NewName> {
        let naming = self.naming.as_mut()?;
        naming.left = Some(leave);
        let name = naming.text.trim().to_owned();
        if name.is_empty() || name == naming.was {
            self.naming = None;
            return None;
        }
        let now = naming.name_now(project)?;
        if name == now {
            self.naming = None;
            return None;
        }
        let sure = matches!(naming.problem, Some(NameProblem::Renamed)) && leave == Leave::Enter;
        if now != naming.was && !sure {
            naming.problem = Some(NameProblem::Renamed);
            return None;
        }
        naming.was = now;
        naming.problem = None;
        Some(match &naming.what {
            Named::Node { .. } => NewName::Node(name),
            Named::Kind(link) => NewName::Kind(KindName {
                link: link.clone(),
                name,
                left: leave,
            }),
        })
    }

    /// Everything to save, with at most one edit for each node: after the first, a second one would be
    /// based on an old version.
    pub(crate) fn edits(&mut self, project: &Project, name: Option<String>) -> Vec<Edit> {
        let texts = self.drafts.iter_mut();
        let texts = texts.filter(|(_, draft)| draft.can_be_saved());
        let mut edits: Vec<_> = texts
            .filter_map(|(id, draft)| {
                draft.sent.push(draft.text.clone());
                Some(Edit {
                    text: Some(draft.text.clone()),
                    ..no_edit(project.get(id)?)
                })
            })
            .collect();
        let named = self.named_node().filter(|_| name.is_some());
        let Some(node) = named.and_then(|id| project.get(id)) else {
            return edits;
        };
        match edits.iter_mut().find(|edit| edit.node == node.id) {
            Some(edit) => edit.title = name,
            None => edits.push(Edit {
                title: name,
                ..no_edit(node)
            }),
        }
        edits
    }

    /// The file has it now.
    pub(crate) fn saved(&mut self, edit: &Edit) {
        if edit.title.is_some() {
            self.drop_name_of(&edit.node);
        }
        if let Some(draft) = self.drafts.get_mut(&edit.node) {
            draft.problem = None;
        }
    }

    pub(crate) fn drop_name_of(&mut self, node: &str) {
        self.naming.take_if(|naming| naming.node() == Some(node));
    }

    pub(crate) fn not_saved(&mut self, save: &Save, problem: TextProblem) {
        let (node, name, text) = match save {
            Save::Edit(edit) => (&edit.node, edit.title.is_some(), edit.text.is_some()),
            Save::New { lost, .. } => (lost, false, true),
            Save::Kind(_) => {
                if let Some(naming) = &mut self.naming {
                    naming.problem = Some(NameProblem::Unsaved(problem.reason));
                }
                return;
            }
        };
        let naming = self.naming.as_mut();
        if let Some(naming) = naming.filter(|n| name && n.node() == Some(node)) {
            naming.problem = Some(NameProblem::Unsaved(problem.reason.clone()));
        }
        if let Some(draft) = self.drafts.get_mut(node).filter(|_| text) {
            draft.problem = Some(problem);
        }
    }

    /// The user's own text wins over what's in the file.
    pub(crate) fn keep_mine(&mut self, project: &Project, id: &str) -> Option<Save> {
        let draft = self.drafts.get_mut(id)?;
        if let Some(node) = note(project, id) {
            draft.base = node.body.clone();
            draft.state = DraftState::Fine;
            return None;
        }
        let note = NewNode {
            kind: Kind::Note,
            title: draft.title.clone(),
            text: draft.text.clone(),
            from: None,
        };
        let lost = id.into();
        Some(Save::New { lost, note })
    }

    pub(crate) fn use_theirs(&mut self, project: &Project, id: &str) {
        match (self.drafts.get_mut(id), note(project, id)) {
            (Some(draft), Some(node)) => *draft = Draft::new(node),
            _ => drop(self.drafts.remove(id)),
        }
        self.tidy();
    }

    /// The user wants a text again that they gave up. Not in place of another one.
    pub(crate) fn bring_back(&mut self, project: &Project, id: &str, mut draft: Draft) -> bool {
        if self.drafts.get(id).is_some_and(Draft::is_unsaved) {
            return false;
        }
        draft.rebase(project.get(id));
        self.drafts.insert(id.into(), draft);
        self.tidy();
        true
    }

    /// What the user has to choose about, first of all the note they're looking at.
    pub(crate) fn conflict(&self, selected: Option<&str>) -> Option<(&str, &Draft)> {
        let first = [selected, self.editing.as_ref().map(|open| &open.node[..])];
        let first = first.into_iter().flatten();
        first
            .filter_map(|id| self.drafts.get_key_value(id))
            .chain(&self.drafts)
            .find(|(_, draft)| draft.state != DraftState::Fine)
            .map(|(id, draft)| (&id[..], draft))
    }

    /// A text that no file has, with its note.
    pub(crate) fn unsaved(&self) -> Option<(&str, &Draft)> {
        let mut drafts = self.drafts.iter();
        let (id, draft) = drafts.find(|(_, draft)| draft.is_unsaved())?;
        Some((id, draft))
    }

    /// Whether a text waits to be saved, for the first time or once more.
    pub(crate) fn is_waiting(&self) -> bool {
        let can_pass = |draft: &Draft| draft.problem.as_ref().is_none_or(|p| p.can_pass);
        let mut drafts = self.drafts.values();
        drafts.any(|draft| draft.can_be_saved() && can_pass(draft))
    }

    pub(crate) fn problems(&self, project: &Project) -> Vec<String> {
        let name = self.naming.as_ref().and_then(|name| name.problem(project));
        let texts = self.drafts.values();
        let texts = texts.filter_map(|draft| {
            let reason = &draft.problem.as_ref()?.reason;
            Some(format!("\"{}\" isn't saved: {reason}", draft.title))
        });
        name.into_iter().chain(texts).collect()
    }
}

impl Naming {
    pub(crate) fn node_at(node: &Node, row: Option<String>) -> Self {
        let id = node.id.clone();
        Self::new(Named::Node { id, row }, node.title.clone())
    }

    pub(crate) fn kind_at(link: Link) -> Self {
        let name = label(&link.kind);
        Self::new(Named::Kind(link), name)
    }

    fn new(what: Named, name: String) -> Self {
        Self {
            what,
            text: name.clone(),
            was: name,
            new: false,
            alone: false,
            left: None,
            problem: None,
        }
    }

    pub(crate) fn node(&self) -> Option<&str> {
        match &self.what {
            Named::Node { id, .. } => Some(id),
            Named::Kind(_) => None,
        }
    }

    /// What it's called in the files.
    fn name_now(&self, project: &Project) -> Option<String> {
        match &self.what {
            Named::Node { id, .. } => Some(project.get(id)?.title.clone()),
            Named::Kind(link) => Some(label(&link.kind)),
        }
    }

    /// Somebody else can rename the kind too. A field that the user hasn't changed shows the new name.
    fn follow_kind(&mut self, before: &Project, now: &Project) {
        let Named::Kind(link) = &mut self.what else {
            return;
        };
        let Some(name) = renamed(before, now, &link.kind) else {
            return;
        };
        if self.text == self.was {
            self.was = label(&name);
            self.text = self.was.clone();
        }
        link.kind = name;
    }

    fn problem(&self, project: &Project) -> Option<String> {
        let (what, was) = (&self.what, &self.was);
        let now = self.name_now(project)?;
        Some(match (self.problem.as_ref()?, what) {
            (NameProblem::Renamed, _) => {
                format!("\"{was}\" is now called \"{now}\". Enter renames it anyway.")
            }
            (NameProblem::Unsaved(reason), Named::Kind(_)) => reason.clone(),
            (NameProblem::Unsaved(reason), Named::Node { .. }) => {
                format!("\"{was}\" isn't renamed: {reason}")
            }
        })
    }
}

impl Draft {
    fn new(node: &Node) -> Self {
        Self {
            title: node.title.clone(),
            text: node.body.clone(),
            base: node.body.clone(),
            sent: vec![],
            state: DraftState::Fine,
            problem: None,
        }
    }

    pub(crate) fn is_unsaved(&self) -> bool {
        !same(&self.text, &self.base)
    }

    fn can_be_saved(&self) -> bool {
        self.is_unsaved() && self.state == DraftState::Fine
    }

    /// Takes in how the note is now, or that it's gone.
    fn rebase(&mut self, node: Option<&Node>) {
        let Some(node) = node else {
            self.state = DraftState::Deleted;
            return;
        };
        self.title = node.title.clone();
        if node.kind != Kind::Note {
            self.state = DraftState::NotANote;
            self.problem = None;
            return;
        }
        let file = &node.body;
        let sent = self.sent.iter().any(|sent| same(sent, file));
        self.state = DraftState::Fine;
        if same(&self.text, file) || sent {
            self.base = file.clone();
            self.sent.clear();
        } else if !same(&self.base, file) {
            if self.is_unsaved() {
                self.state = DraftState::Changed;
                self.problem = None;
            } else {
                (self.text, self.base) = (file.clone(), file.clone());
            }
        }
        if !self.is_unsaved() {
            self.problem = None;
        }
    }
}

fn note<'a>(project: &'a Project, id: &str) -> Option<&'a Node> {
    project.get(id).filter(|node| node.kind == Kind::Note)
}

/// Files are trimmed when they're read and written.
fn same(a: &str, b: &str) -> bool {
    a.trim() == b.trim()
}

fn no_edit(node: &Node) -> Edit {
    Edit {
        node: node.id.clone(),
        seen: node.version(),
        title: None,
        text: None,
        dir: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(title: &str, body: &str) -> Node {
        let text = format!("+++\nkind = \"note\"\ntitle = \"{title}\"\n+++\n{body}");
        Node::parse("a", &text).unwrap()
    }

    /// A draft of "Old" with this typed in it, after the file has become `file`.
    fn rebased(text: &str, file: Option<&Node>) -> (String, DraftState, bool) {
        let mut draft = Draft::new(&note("A", "Old"));
        draft.text = text.into();
        draft.rebase(file);
        let unsaved = draft.is_unsaved();
        (draft.text, draft.state, unsaved)
    }

    #[test]
    fn a_draft_follows_its_file_without_losing_what_was_typed() {
        use DraftState::*;
        let result = |text: &str, state, unsaved| (text.to_owned(), state, unsaved);
        let renamed = note("New title", "Old");
        let theirs = note("A", "Theirs");
        let mine = note("A", "Mine");
        assert_eq!(rebased("Mine", Some(&renamed)), result("Mine", Fine, true));
        assert_eq!(
            rebased("Old\n", Some(&renamed)),
            result("Old\n", Fine, false)
        );
        assert_eq!(
            rebased("Old\n", Some(&theirs)),
            result("Theirs", Fine, false)
        );
        assert_eq!(
            rebased("Mine", Some(&theirs)),
            result("Mine", Changed, true)
        );
        assert_eq!(
            rebased("Mine\n", Some(&mine)),
            result("Mine\n", Fine, false)
        );
        assert_eq!(rebased("Mine", None), result("Mine", Deleted, true));
    }

    #[test]
    fn a_save_that_arrives_late_is_not_somebody_elses() {
        let mut draft = Draft::new(&note("A", "Old"));
        draft.sent = vec!["One".into(), "One two".into()];
        draft.text = "One two three".into();
        draft.rebase(Some(&note("A", "One")));
        assert_eq!((draft.state, &draft.base[..]), (DraftState::Fine, "One"));
    }

    #[test]
    fn a_conflict_ends_when_the_file_has_the_old_text_again() {
        let mut draft = Draft::new(&note("A", "Old"));
        draft.text = "Mine".into();
        for (file, state) in [
            (Some("Theirs"), DraftState::Changed),
            (Some("Theirs again"), DraftState::Changed),
            (Some("Old"), DraftState::Fine),
            (None, DraftState::Deleted),
            (Some("Old"), DraftState::Fine),
        ] {
            draft.rebase(file.map(|body| note("A", body)).as_ref());
            assert_eq!(draft.state, state, "{file:?}");
            assert_eq!(draft.text, "Mine");
        }
    }
}
