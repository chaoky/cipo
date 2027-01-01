//! One sync of a project with its space, start to end:
//!
//! 1. Make sure the space is there, and list its node records.
//! 2. Plan with what this computer last agreed on (`cipo-core`'s `plan_sync`).
//! 3. Take in what came, as one change that the toast can undo. If a node changed here meanwhile, stop: the next
//!    sync sees it.
//! 4. Send what goes out, in one `applyWrites`.
//! 5. Note what both now hold, with the records' new CIDs.
//!
//! If it stops after 3, what was taken in is already the same on both sides, so the next sync finds nothing to
//! join there.

use crate::{
    NodeRecord, RecordThatIsNoNode, RecordWrite, SpaceRepository, space_repository::ListedRecord,
};
use anyhow::{Context, Result, anyhow};
use cipo_core::{
    Actor, Command, ProgramStatuses, free_node_id, store,
    sync_with_another_copy::{
        ChangeGoingOut, LastSyncedCopies, LastSyncedNode, NodeAsTheOtherCopyHasIt,
        NodeChangedOnBothSides, SyncPlan, plan_sync,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// At most this many writes go in one `applyWrites`, which the PDS limits in size.
const MOST_WRITES_AT_ONCE: usize = 100;

/// What a sync did, for the window to tell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub nodes_taken_in: usize,
    pub nodes_sent: usize,
    pub changed_on_both_sides: Vec<NodeChangedOnBothSides>,
    pub records_that_are_no_nodes: Vec<RecordThatIsNoNode>,
}

/// `other_copy_name` is how the toast and the titles of copies name the space, as in "your PDS".
pub fn sync_project_with_space(
    project_folder: &Path,
    space: &mut dyn SpaceRepository,
    other_copy_name: &str,
) -> Result<SyncReport> {
    space.make_sure_space_exists()?;
    let listed = space.list_node_records()?;
    let there = NodesThere::read(&listed);
    let address = space.space().to_string();
    let last_synced = LastSyncedCopies::read(project_folder, &address)?;
    let loaded = store::load(project_folder)?;
    let taken_ids = there.ids();
    let mut new_id = |title: &str| free_node_id(&loaded.project, &loaded.local, title, &taken_ids);
    let plan = plan_sync(
        &loaded.project,
        &last_synced,
        &there.nodes,
        &there.unreadable_ids(),
        other_copy_name,
        &mut new_id,
    );
    take_in(project_folder, &plan)?;
    let new_cids = send(space, &plan, &there)?;
    agree(project_folder, &address, &plan, &last_synced, &new_cids)?;
    Ok(SyncReport {
        nodes_taken_in: plan.coming_in.changes.len(),
        nodes_sent: plan.going_out.len(),
        changed_on_both_sides: plan.changed_on_both_sides,
        records_that_are_no_nodes: there.no_nodes,
    })
}

/// The space's records, as nodes where they can be read.
struct NodesThere {
    nodes: Vec<NodeAsTheOtherCopyHasIt>,
    no_nodes: Vec<RecordThatIsNoNode>,
}

impl NodesThere {
    fn read(listed: &[ListedRecord]) -> Self {
        let (mut nodes, mut no_nodes) = (vec![], vec![]);
        for record in listed {
            match NodeRecord::read(&record.record_key, &record.value) {
                Ok(node) => nodes.push(NodeAsTheOtherCopyHasIt {
                    id: record.record_key.clone(),
                    content: node.content(),
                    revision: record.cid.clone(),
                }),
                Err(no_node) => no_nodes.push(no_node),
            }
        }
        Self { nodes, no_nodes }
    }

    fn ids(&self) -> BTreeSet<String> {
        let nodes = self.nodes.iter().map(|node| node.id.clone());
        nodes.chain(self.unreadable_ids()).collect()
    }

    fn unreadable_ids(&self) -> BTreeSet<String> {
        let keys = self
            .no_nodes
            .iter()
            .map(|no_node| no_node.record_key.clone());
        keys.collect()
    }

    fn has(&self, id: &str) -> bool {
        self.nodes.iter().any(|node| node.id == id)
    }
}

fn take_in(project_folder: &Path, plan: &SyncPlan) -> Result<()> {
    if plan.coming_in.changes.is_empty() {
        return Ok(());
    }
    let command = Command::TakeChangesFromAnotherCopy(plan.coming_in.clone());
    store::change(
        project_folder,
        command,
        &Actor::User,
        &ProgramStatuses::new(),
    )?
    .map(|_| ())
    .map_err(|refusal| anyhow!("{refusal}"))
}

/// The new CID of each record that was written, by its key.
fn send(
    space: &mut dyn SpaceRepository,
    plan: &SyncPlan,
    there: &NodesThere,
) -> Result<BTreeMap<String, String>> {
    let writes: Vec<RecordWrite> = plan
        .going_out
        .iter()
        .filter_map(|change| record_write(change, there))
        .collect::<Result<_>>()?;
    let mut new_cids = BTreeMap::new();
    for batch in writes.chunks(MOST_WRITES_AT_ONCE) {
        let cids = space.apply_writes(batch)?;
        for (write, cid) in batch.iter().zip(cids) {
            if let Some(cid) = cid {
                new_cids.insert(write.record_key().to_owned(), cid);
            }
        }
    }
    Ok(new_cids)
}

fn record_write(change: &ChangeGoingOut, there: &NodesThere) -> Option<Result<RecordWrite>> {
    let record_key = change.id.clone();
    let is_there = there.has(&change.id);
    match &change.after {
        Some(content) => {
            let value = serde_json::to_value(NodeRecord::of(content))
                .context("a node can't be written as a record");
            Some(value.map(|value| match is_there {
                true => RecordWrite::Update { record_key, value },
                false => RecordWrite::Create { record_key, value },
            }))
        }
        None if is_there => Some(Ok(RecordWrite::Delete { record_key })),
        None => None,
    }
}

/// What both hold now becomes the base of the next sync. What couldn't be read keeps its old base.
fn agree(
    project_folder: &Path,
    address: &str,
    plan: &SyncPlan,
    last_synced: &LastSyncedCopies,
    new_cids: &BTreeMap<String, String>,
) -> Result<()> {
    let agreed = plan.agreed_after.iter().filter_map(|(id, agreed)| {
        let revision = new_cids
            .get(id)
            .or(agreed.revision_in_other_copy.as_ref())?;
        let node = LastSyncedNode {
            content: agreed.content.clone(),
            revision_in_other_copy: revision.clone(),
        };
        Some((id.clone(), node))
    });
    let kept = last_synced
        .nodes
        .iter()
        .filter(|(id, _)| plan.left_out.contains(*id))
        .map(|(id, node)| (id.clone(), node.clone()));
    LastSyncedCopies {
        other_copy_address: address.into(),
        nodes: agreed.chain(kept).collect(),
    }
    .save(project_folder)
}

#[cfg(test)]
mod tests;
