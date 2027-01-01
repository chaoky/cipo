//! Decides, node by node, what a sync does. Each node is compared three ways: as it is here, as the other copy
//! has it, and as both had it when they last agreed.
//!
//! | Here | There | Then |
//! |---|---|---|
//! | changed | as agreed | goes out |
//! | as agreed | changed | comes in |
//! | changed | changed | joined; where they clash, this copy's text stays and the other's becomes a new note beside it |
//! | deleted | as agreed | deleted there |
//! | as agreed | deleted | deleted here |
//! | deleted on one side | changed on the other | the change wins, and the node is back |
//! | new | — | goes out |
//! | — | new | comes in |
//!
//! A node whose file can't be read here, or whose copy there can't be read, is left out on both sides, because
//! nobody knows what it says. Its last agreed state stays, for when it can be read again.

use crate::{
    Edge, Kind, Project, Version,
    sync_with_another_copy::{
        LastSyncedCopies, NodeContentThatSyncs, content_of_every_node_that_syncs,
        three_way_merge::merge_node,
    },
};
use std::collections::{BTreeMap, BTreeSet};

/// The kind of edge from a node to the copy of the other side's version, made where both changed it differently.
pub const CONFLICTING_COPY_EDGE_KIND: &str = "conflicting copy";

/// A node as the other copy has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeAsTheOtherCopyHasIt {
    pub id: String,
    pub content: NodeContentThatSyncs,
    /// How the other copy names this state of it, such as a record's CID.
    pub revision: String,
}

/// What to send to the other copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeGoingOut {
    pub id: String,
    /// `None` deletes it there.
    pub after: Option<NodeContentThatSyncs>,
}

/// What to change here, all in one change.
#[derive(Clone, Debug)]
pub struct IncomingNodeChanges {
    pub changes: Vec<ChangeToTakeIn>,
    /// How the toast and the titles of copies name the other copy, as in "your PDS".
    pub other_copy_name: String,
}

#[derive(Clone, Debug)]
pub struct ChangeToTakeIn {
    pub id: String,
    /// The version it was decided on, or `None` for a node that isn't here. If it's changed since, nothing is.
    pub seen: Option<Version>,
    /// `None` deletes it here.
    pub after: Option<NodeContentThatSyncs>,
}

/// A node that both sides changed in a way that couldn't be joined.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeChangedOnBothSides {
    pub id: String,
    pub title: String,
    /// The new note with the other side's version.
    pub copy_id: String,
    pub copy_title: String,
}

#[derive(Clone, Debug)]
pub struct SyncPlan {
    pub coming_in: IncomingNodeChanges,
    pub going_out: Vec<ChangeGoingOut>,
    pub changed_on_both_sides: Vec<NodeChangedOnBothSides>,
    /// What both copies hold once it's done, by ID, with the other copy's revision where that's known already.
    /// Those going out get theirs when they've been sent.
    pub agreed_after: BTreeMap<String, AgreedNode>,
    /// Nodes that can't be read on one side, whose last agreed state should stay as it is.
    pub left_out: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgreedNode {
    pub content: NodeContentThatSyncs,
    pub revision_in_other_copy: Option<String>,
}

impl SyncPlan {
    pub fn changes_nothing(&self) -> bool {
        self.coming_in.changes.is_empty() && self.going_out.is_empty()
    }
}

/// `new_id` gives an ID for a new node, with its title, that neither copy has. `unreadable_there` are the nodes
/// that the other copy has in a form that can't be read, which are left out like broken files here.
pub fn plan_sync(
    project: &Project,
    last_synced: &LastSyncedCopies,
    there: &[NodeAsTheOtherCopyHasIt],
    unreadable_there: &BTreeSet<String>,
    other_copy_name: &str,
    new_id: &mut dyn FnMut(&str) -> String,
) -> SyncPlan {
    let here = content_of_every_node_that_syncs(project);
    let there: BTreeMap<_, _> = there.iter().map(|node| (node.id.clone(), node)).collect();
    let ids: BTreeSet<&String> = here
        .keys()
        .chain(there.keys())
        .chain(last_synced.nodes.keys())
        .collect();
    let mut plan = SyncPlan {
        coming_in: IncomingNodeChanges {
            changes: vec![],
            other_copy_name: other_copy_name.into(),
        },
        going_out: vec![],
        changed_on_both_sides: vec![],
        agreed_after: BTreeMap::new(),
        left_out: BTreeSet::new(),
    };
    for id in ids {
        if project.flaw(id).is_some() || unreadable_there.contains(id) {
            plan.left_out.insert(id.clone());
            continue;
        }
        let sides = ThreeSides {
            id,
            here: here.get(id),
            version_here: project.node(id).map(|node| node.version()),
            there: there.get(id).copied(),
            base: last_synced.nodes.get(id).map(|last| &last.content),
            base_revision: last_synced
                .nodes
                .get(id)
                .map(|last| last.revision_in_other_copy.as_str()),
        };
        sides.decide(&mut plan, other_copy_name, new_id);
    }
    plan
}

/// One node on each side, and as they last agreed on it.
struct ThreeSides<'a> {
    id: &'a str,
    here: Option<&'a NodeContentThatSyncs>,
    version_here: Option<Version>,
    there: Option<&'a NodeAsTheOtherCopyHasIt>,
    base: Option<&'a NodeContentThatSyncs>,
    base_revision: Option<&'a str>,
}

impl ThreeSides<'_> {
    fn is_changed_here(&self) -> bool {
        self.here != self.base
    }

    fn is_changed_there(&self) -> bool {
        match (self.there, self.base_revision) {
            (Some(there), Some(revision)) => there.revision != revision,
            (None, None) => false,
            _ => true,
        }
    }

    fn decide(
        &self,
        plan: &mut SyncPlan,
        other_copy_name: &str,
        new_id: &mut dyn FnMut(&str) -> String,
    ) {
        let changed = (self.is_changed_here(), self.is_changed_there());
        match (self.here, self.there, changed) {
            (_, _, (false, false)) => self.keep_as_agreed(plan),
            (Some(here), _, (true, false)) => self.send(plan, Some(here.clone())),
            (None, Some(_), (true, false)) => self.send(plan, None),
            (_, Some(there), (false, true)) => {
                self.take(plan, Some(there.content.clone()), Some(&there.revision))
            }
            (Some(_), None, (false, true)) => self.take(plan, None, None),
            (Some(here), Some(there), (true, true)) => {
                self.join(plan, here, there, other_copy_name, new_id)
            }
            // Deleted on one side and changed on the other: the change brings it back.
            (Some(here), None, (true, true)) => self.send(plan, Some(here.clone())),
            (None, Some(there), (true, true)) => {
                self.take(plan, Some(there.content.clone()), Some(&there.revision))
            }
            // Gone from both.
            (None, None, _) => {}
        }
    }

    fn keep_as_agreed(&self, plan: &mut SyncPlan) {
        if let (Some(here), Some(there)) = (self.here, self.there) {
            plan.agreed_after.insert(
                self.id.into(),
                AgreedNode {
                    content: here.clone(),
                    revision_in_other_copy: Some(there.revision.clone()),
                },
            );
        }
    }

    fn send(&self, plan: &mut SyncPlan, after: Option<NodeContentThatSyncs>) {
        plan.going_out.push(ChangeGoingOut {
            id: self.id.into(),
            after: after.clone(),
        });
        if let Some(content) = after {
            plan.agreed_after.insert(
                self.id.into(),
                AgreedNode {
                    content,
                    revision_in_other_copy: None,
                },
            );
        }
    }

    fn take(
        &self,
        plan: &mut SyncPlan,
        after: Option<NodeContentThatSyncs>,
        revision: Option<&String>,
    ) {
        plan.coming_in.changes.push(ChangeToTakeIn {
            id: self.id.into(),
            seen: self.version_here,
            after: after.clone(),
        });
        if let (Some(content), Some(revision)) = (after, revision) {
            plan.agreed_after.insert(
                self.id.into(),
                AgreedNode {
                    content,
                    revision_in_other_copy: Some(revision.clone()),
                },
            );
        }
    }

    fn join(
        &self,
        plan: &mut SyncPlan,
        here: &NodeContentThatSyncs,
        there: &NodeAsTheOtherCopyHasIt,
        other_copy_name: &str,
        new_id: &mut dyn FnMut(&str) -> String,
    ) {
        let merged = merge_node(self.base, here, &there.content);
        let mut joined = merged.content;
        if merged.has_clash {
            let copy = copy_of_other_side(&there.content, other_copy_name);
            let copy_id = new_id(&copy.title);
            joined.edges.push(Edge {
                to: copy_id.clone(),
                kind: CONFLICTING_COPY_EDGE_KIND.into(),
            });
            plan.changed_on_both_sides.push(NodeChangedOnBothSides {
                id: self.id.into(),
                title: here.title.clone(),
                copy_id: copy_id.clone(),
                copy_title: copy.title.clone(),
            });
            let new_note = ThreeSides {
                id: &copy_id,
                here: None,
                version_here: None,
                there: None,
                base: None,
                base_revision: None,
            };
            new_note.take_and_send(plan, copy);
        }
        if &joined == here && joined == there.content {
            return self.keep_as_agreed(plan);
        }
        if &joined == here {
            return self.send(plan, Some(joined));
        }
        if joined == there.content {
            return self.take(plan, Some(joined), Some(&there.revision));
        }
        self.take_and_send(plan, joined);
    }

    /// Neither side has it as it should be.
    fn take_and_send(&self, plan: &mut SyncPlan, content: NodeContentThatSyncs) {
        plan.coming_in.changes.push(ChangeToTakeIn {
            id: self.id.into(),
            seen: self.version_here,
            after: Some(content.clone()),
        });
        self.send(plan, Some(content));
    }
}

/// A note with what the other side had, beside the node, where both changed it differently.
fn copy_of_other_side(there: &NodeContentThatSyncs, other_copy_name: &str) -> NodeContentThatSyncs {
    NodeContentThatSyncs {
        kind: Kind::Note,
        title: format!("{} (from {other_copy_name})", there.title),
        dir: None,
        text: there.text.clone(),
        edges: vec![],
        is_archived: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Project, sync_with_another_copy::LastSyncedNode};

    fn note(title: &str, text: &str) -> NodeContentThatSyncs {
        NodeContentThatSyncs {
            kind: Kind::Note,
            title: title.into(),
            dir: None,
            text: text.into(),
            edges: vec![],
            is_archived: false,
        }
    }

    fn file(title: &str, text: &str) -> String {
        format!("+++\nkind = \"note\"\ntitle = \"{title}\"\n+++\n{text}\n")
    }

    fn there(id: &str, content: NodeContentThatSyncs, revision: &str) -> NodeAsTheOtherCopyHasIt {
        NodeAsTheOtherCopyHasIt {
            id: id.into(),
            content,
            revision: revision.into(),
        }
    }

    fn agreed(nodes: &[(&str, NodeContentThatSyncs, &str)]) -> LastSyncedCopies {
        LastSyncedCopies {
            other_copy_address: "space".into(),
            nodes: nodes
                .iter()
                .map(|(id, content, revision)| {
                    let last = LastSyncedNode {
                        content: content.clone(),
                        revision_in_other_copy: (*revision).into(),
                    };
                    ((*id).into(), last)
                })
                .collect(),
        }
    }

    fn planned(
        files: &[(&str, &str)],
        last: &LastSyncedCopies,
        there: &[NodeAsTheOtherCopyHasIt],
    ) -> SyncPlan {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(folder.path().join(".cipo/nodes")).unwrap();
        for (name, text) in files {
            std::fs::write(folder.path().join(".cipo/nodes").join(name), text).unwrap();
        }
        let project = Project::load(folder.path()).unwrap();
        let mut next = 0;
        plan_sync(
            &project,
            last,
            there,
            &BTreeSet::new(),
            "your PDS",
            &mut |_| {
                next += 1;
                format!("new{next}")
            },
        )
    }

    #[test]
    fn a_first_sync_sends_everything_and_takes_in_what_only_the_other_has() {
        let text = file("Plan", "- one");
        let plan = planned(
            &[("plan.md", &text)],
            &agreed(&[]),
            &[there("ship", note("Shipping", "boxes"), "c1")],
        );
        assert_eq!(
            plan.going_out,
            [ChangeGoingOut {
                id: "plan".into(),
                after: Some(note("Plan", "- one"))
            }]
        );
        assert_eq!(plan.coming_in.changes.len(), 1);
        assert_eq!(plan.coming_in.changes[0].id, "ship");
        assert_eq!(plan.coming_in.changes[0].seen.map(|_| ()), None);
    }

    #[test]
    fn what_changed_on_one_side_goes_to_the_other() {
        let base = agreed(&[
            ("plan", note("Plan", "- one"), "c1"),
            ("ship", note("Shipping", "boxes"), "c2"),
        ]);
        let plan = planned(
            &[
                ("plan.md", &file("Plan", "- one\n- two")),
                ("ship.md", &file("Shipping", "boxes")),
            ],
            &base,
            &[
                there("plan", note("Plan", "- one"), "c1"),
                there("ship", note("Shipping", "boxes, tape"), "c3"),
            ],
        );
        assert_eq!(
            plan.going_out,
            [ChangeGoingOut {
                id: "plan".into(),
                after: Some(note("Plan", "- one\n- two"))
            }]
        );
        assert_eq!(plan.coming_in.changes.len(), 1);
        assert_eq!(
            plan.coming_in.changes[0].after,
            Some(note("Shipping", "boxes, tape"))
        );
        assert!(plan.coming_in.changes[0].seen.is_some());
        assert_eq!(
            plan.agreed_after["ship"].revision_in_other_copy.as_deref(),
            Some("c3")
        );
    }

    #[test]
    fn deletions_go_both_ways_unless_the_other_side_changed_it() {
        let base = agreed(&[
            ("gone", note("Gone here", ""), "c1"),
            ("kept", note("Kept", "a"), "c2"),
        ]);
        let plan = planned(
            &[("kept.md", &file("Kept", "a"))],
            &base,
            &[there("gone", note("Gone here", ""), "c1")],
        );
        assert_eq!(
            plan.going_out,
            [ChangeGoingOut {
                id: "gone".into(),
                after: None
            }]
        );
        assert_eq!(plan.coming_in.changes.len(), 1);
        assert_eq!(plan.coming_in.changes[0].id, "kept");
        assert_eq!(plan.coming_in.changes[0].after, None);

        let edited_there = planned(
            &[],
            &base,
            &[there("gone", note("Gone here", "edited"), "c9")],
        );
        assert_eq!(
            edited_there.coming_in.changes[0].after,
            Some(note("Gone here", "edited"))
        );
    }

    #[test]
    fn changes_on_both_sides_are_joined() {
        let base = agreed(&[("plan", note("Plan", "a\nb\nc"), "c1")]);
        let plan = planned(
            &[("plan.md", &file("Plan", "A\nb\nc"))],
            &base,
            &[there("plan", note("Plan", "a\nb\nC"), "c2")],
        );
        let joined = note("Plan", "A\nb\nC");
        assert_eq!(
            plan.going_out,
            [ChangeGoingOut {
                id: "plan".into(),
                after: Some(joined.clone())
            }]
        );
        assert_eq!(plan.coming_in.changes[0].after, Some(joined));
        assert!(plan.changed_on_both_sides.is_empty());
    }

    #[test]
    fn a_clash_keeps_this_text_and_puts_the_other_beside_it() {
        let base = agreed(&[("plan", note("Plan", "a"), "c1")]);
        let plan = planned(
            &[("plan.md", &file("Plan", "here"))],
            &base,
            &[there("plan", note("Plan", "there"), "c2")],
        );
        assert_eq!(
            plan.changed_on_both_sides,
            [NodeChangedOnBothSides {
                id: "plan".into(),
                title: "Plan".into(),
                copy_id: "new1".into(),
                copy_title: "Plan (from your PDS)".into(),
            }]
        );
        let copy = plan
            .coming_in
            .changes
            .iter()
            .find(|change| change.id == "new1")
            .unwrap();
        assert_eq!(copy.after.as_ref().unwrap().text, "there");
        let plan_after = plan
            .coming_in
            .changes
            .iter()
            .find(|change| change.id == "plan")
            .unwrap();
        let plan_after = plan_after.after.as_ref().unwrap();
        assert_eq!(plan_after.text, "here");
        assert_eq!(plan_after.edges[0].to, "new1");
        assert_eq!(plan_after.edges[0].kind, CONFLICTING_COPY_EDGE_KIND);
        let sent: BTreeSet<_> = plan
            .going_out
            .iter()
            .map(|change| change.id.as_str())
            .collect();
        assert_eq!(sent, BTreeSet::from(["new1", "plan"]));
    }

    #[test]
    fn a_broken_file_is_left_out_on_both_sides() {
        let base = agreed(&[("plan", note("Plan", "a"), "c1")]);
        let plan = planned(
            &[("plan.md", "not a node")],
            &base,
            &[there("plan", note("Plan", "b"), "c2")],
        );
        assert!(plan.changes_nothing());
    }
}
