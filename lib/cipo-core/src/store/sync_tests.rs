//! What a sync brings in from another copy of the project: one change, which can be undone, and which changes
//! nothing if a node is no longer as the sync saw it.

use super::*;
use crate::{
    Detail, Kind,
    project::tests::sample,
    sync_with_another_copy::{ChangeToTakeIn, IncomingNodeChanges, NodeContentThatSyncs},
};

fn content(title: &str, text: &str, is_archived: bool) -> NodeContentThatSyncs {
    NodeContentThatSyncs {
        kind: Kind::Note,
        title: title.into(),
        dir: None,
        text: text.into(),
        edges: vec![],
        is_archived,
    }
}

fn version_of(folder: &Path, id: &str) -> crate::Version {
    load(folder).unwrap().project.node(id).unwrap().version()
}

fn take_in(folder: &Path, changes: Vec<ChangeToTakeIn>) -> Result<AppliedChange, Refusal> {
    let incoming = IncomingNodeChanges {
        changes,
        other_copy_name: "your PDS".into(),
    };
    let command = Command::TakeChangesFromAnotherCopy(incoming);
    change(folder, command, &Actor::User, &ProgramStatuses::new()).unwrap()
}

#[test]
fn new_replaced_archived_and_deleted_nodes_come_in_as_one_change_that_undo_takes_back() {
    let folder = sample(&[("a", ""), ("b", ""), ("c", "")]);
    let path = folder.path();
    let done = take_in(
        path,
        vec![
            ChangeToTakeIn {
                id: "a".into(),
                seen: Some(version_of(path, "a")),
                after: Some(content("A, renamed elsewhere", "new text", false)),
            },
            ChangeToTakeIn {
                id: "b".into(),
                seen: Some(version_of(path, "b")),
                after: Some(content("b", "", true)),
            },
            ChangeToTakeIn {
                id: "c".into(),
                seen: Some(version_of(path, "c")),
                after: None,
            },
            ChangeToTakeIn {
                id: "d".into(),
                seen: None,
                after: Some(content("From the laptop", "hello", false)),
            },
        ],
    )
    .unwrap();
    assert_eq!(done.verb, Verb::Sync);
    let project = &done.loaded.project;
    assert_eq!(project.get("a").unwrap().title, "A, renamed elsewhere");
    assert_eq!(project.get("a").unwrap().body, "new text");
    assert!(project.archived("b").is_some());
    assert!(project.node("c").is_none());
    assert_eq!(project.get("d").unwrap().body, "hello");
    let offer = &done.loaded.undo[0];
    assert_eq!(offer.did, Verb::Sync);
    assert_eq!(
        offer.detail,
        Some(Detail::FromAnotherCopy {
            nodes: 4,
            other_copy_name: "your PDS".into()
        })
    );
    assert!(Verb::Sync.is_destructive(&Actor::User));

    let undone = undo(path, offer, &Actor::User).unwrap().unwrap();
    let project = &undone.loaded.project;
    assert_eq!(project.get("a").unwrap().title, "a");
    assert!(project.get("b").is_some());
    assert!(project.get("c").is_some());
    assert!(project.node("d").is_none());
}

#[test]
fn a_node_changed_since_the_sync_looked_changes_nothing() {
    let folder = sample(&[("a", ""), ("b", "")]);
    let path = folder.path();
    let seen_a = version_of(path, "a");
    let edited = Command::Edit(crate::Edit {
        node: "a".into(),
        seen: seen_a,
        title: Some("Typed here meanwhile".into()),
        text: None,
        dir: None,
    });
    change(path, edited, &Actor::User, &ProgramStatuses::new())
        .unwrap()
        .unwrap();
    let refused = take_in(
        path,
        vec![
            ChangeToTakeIn {
                id: "b".into(),
                seen: Some(version_of(path, "b")),
                after: Some(content("b", "from elsewhere", false)),
            },
            ChangeToTakeIn {
                id: "a".into(),
                seen: Some(seen_a),
                after: Some(content("a", "from elsewhere", false)),
            },
        ],
    );
    assert!(matches!(refused, Err(Refusal::Changed { .. })));
    assert_eq!(load(path).unwrap().project.get("b").unwrap().body, "");
    let new_but_there = take_in(
        path,
        vec![ChangeToTakeIn {
            id: "b".into(),
            seen: None,
            after: Some(content("b", "", false)),
        }],
    );
    assert!(matches!(new_but_there, Err(Refusal::Changed { .. })));
}
