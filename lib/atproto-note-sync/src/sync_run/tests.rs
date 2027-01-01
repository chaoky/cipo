//! Two computers with the same project, syncing through one space.

use super::*;
use crate::{SpaceAddress, SpaceRepositoryInMemory};
use cipo_core::{Edit, Project};
use serde_json::json;
use std::fs;

fn computer(files: &[(&str, &str, &str)]) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    fs::create_dir_all(folder.path().join(".cipo/nodes")).unwrap();
    for (id, title, text) in files {
        let file = format!("+++\nkind = \"note\"\ntitle = \"{title}\"\n+++\n{text}\n");
        fs::write(folder.path().join(format!(".cipo/nodes/{id}.md")), file).unwrap();
    }
    folder
}

fn project(folder: &tempfile::TempDir) -> Project {
    store::load(folder.path()).unwrap().project
}

fn text_of(folder: &tempfile::TempDir, id: &str) -> String {
    project(folder).node(id).unwrap().body.clone()
}

fn type_text(folder: &tempfile::TempDir, id: &str, text: &str) {
    let node = project(folder).node(id).unwrap().clone();
    let edit = Command::Edit(Edit {
        node: id.into(),
        seen: node.version(),
        title: None,
        text: Some(text.into()),
        dir: None,
    });
    store::change(folder.path(), edit, &Actor::User, &ProgramStatuses::new())
        .unwrap()
        .unwrap();
}

fn space() -> SpaceRepositoryInMemory {
    SpaceRepositoryInMemory::new(SpaceAddress::for_project("did:plc:leo", "bike-shop"))
}

fn sync(folder: &tempfile::TempDir, space: &mut SpaceRepositoryInMemory) -> SyncReport {
    sync_project_with_space(folder.path(), space, "your PDS").unwrap()
}

#[test]
fn a_second_computer_gets_the_nodes_and_sends_its_edits_back() {
    let (desk, laptop, mut space) = (
        computer(&[("plan", "Plan", "- one")]),
        computer(&[]),
        space(),
    );
    assert_eq!(sync(&desk, &mut space).nodes_sent, 1);
    assert_eq!(space.record_keys(), ["plan"]);
    assert_eq!(sync(&laptop, &mut space).nodes_taken_in, 1);
    assert_eq!(text_of(&laptop, "plan"), "- one");

    type_text(&laptop, "plan", "- one\n- two");
    assert_eq!(sync(&laptop, &mut space).nodes_sent, 1);
    let report = sync(&desk, &mut space);
    assert_eq!((report.nodes_taken_in, report.nodes_sent), (1, 0));
    assert_eq!(text_of(&desk, "plan"), "- one\n- two");
    let offer = &store::load(desk.path()).unwrap().undo[0];
    assert_eq!(offer.did, cipo_core::Verb::Sync);

    let nothing = sync(&desk, &mut space);
    assert_eq!((nothing.nodes_taken_in, nothing.nodes_sent), (0, 0));
}

#[test]
fn edits_to_different_lines_on_both_computers_are_joined() {
    let (desk, laptop, mut space) = (
        computer(&[("plan", "Plan", "a\nb\nc")]),
        computer(&[]),
        space(),
    );
    sync(&desk, &mut space);
    sync(&laptop, &mut space);
    type_text(&desk, "plan", "A\nb\nc");
    type_text(&laptop, "plan", "a\nb\nC");
    sync(&laptop, &mut space);
    sync(&desk, &mut space);
    sync(&laptop, &mut space);
    assert_eq!(text_of(&desk, "plan"), "A\nb\nC");
    assert_eq!(text_of(&laptop, "plan"), "A\nb\nC");
}

#[test]
fn a_clash_keeps_both_texts_on_both_computers() {
    let (desk, laptop, mut space) = (computer(&[("plan", "Plan", "a")]), computer(&[]), space());
    sync(&desk, &mut space);
    sync(&laptop, &mut space);
    type_text(&desk, "plan", "desk");
    type_text(&laptop, "plan", "laptop");
    sync(&laptop, &mut space);
    let report = sync(&desk, &mut space);
    assert_eq!(report.changed_on_both_sides.len(), 1);
    let copy = &report.changed_on_both_sides[0];
    assert_eq!(copy.copy_title, "Plan (from your PDS)");
    assert_eq!(text_of(&desk, "plan"), "desk");
    assert_eq!(text_of(&desk, &copy.copy_id), "laptop");
    sync(&laptop, &mut space);
    assert_eq!(text_of(&laptop, "plan"), "desk");
    assert_eq!(text_of(&laptop, &copy.copy_id), "laptop");
    assert_eq!(
        project(&laptop).node("plan").unwrap().edges[0].to,
        copy.copy_id
    );
}

#[test]
fn a_deletion_on_one_computer_deletes_the_node_on_the_other() {
    let files = [("plan", "Plan", "a"), ("ship", "Shipping", "b")];
    let (desk, laptop, mut space) = (computer(&files), computer(&[]), space());
    sync(&desk, &mut space);
    sync(&laptop, &mut space);
    let delete = Command::Delete {
        node: "ship".into(),
        seen: None,
    };
    store::change(laptop.path(), delete, &Actor::User, &ProgramStatuses::new())
        .unwrap()
        .unwrap();
    sync(&laptop, &mut space);
    assert_eq!(space.record_keys(), ["plan"]);
    sync(&desk, &mut space);
    assert!(project(&desk).node("ship").is_none());
}

#[test]
fn a_record_that_is_no_node_is_left_alone() {
    let (desk, mut space) = (computer(&[("plan", "Plan", "a")]), space());
    space.write_as_another_computer("odd", Some(json!({ "$type": "app.example.other" })));
    let report = sync(&desk, &mut space);
    assert_eq!(report.records_that_are_no_nodes.len(), 1);
    assert!(project(&desk).node("odd").is_none());
    assert!(space.record("odd").is_some());
    assert_eq!(sync(&desk, &mut space).nodes_sent, 0);
}
