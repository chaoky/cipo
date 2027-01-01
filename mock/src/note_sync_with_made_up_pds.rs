//! The sync with the user's PDS, against a space kept in memory that plays the PDS and another computer of the
//! user's, a laptop. Only the example syncs, as if `config.lua` named it. The sync itself is the real one from
//! `atproto-note-sync`; only the network and the sign-in are made up.
//!
//! When the mock opens, the example and the space already agree. Then the laptop has ticked a box in "Launch
//! checklist" and written a new note, which the first sync brings in, after a moment in which the user "signs
//! in". Before each later sync, the laptop changes one more line of the checklist, so a user who changes that line
//! too sees how a clash looks.

use app::{NoteSyncNews, NoteSyncSchedule, NoteSyncSummary, NoteSyncWithPds, tell_note_sync};
use atproto_note_sync::{
    SpaceAddress, SpaceRepositoryInMemory, SyncReport, sync_project_with_space,
};
use serde_json::json;
use slint::Timer;
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

/// What the made-up sign-in and network take, so that the row in the sidebar can be seen changing.
const SIGNING_IN: Duration = Duration::from_millis(2500);
const SYNCING: Duration = Duration::from_millis(900);

#[derive(Clone)]
pub(crate) struct MadeUpPds {
    project: PathBuf,
    space: Rc<RefCell<SpaceRepositoryInMemory>>,
    syncs_so_far: Rc<Cell<u32>>,
}

impl MadeUpPds {
    /// The example and the space agree to begin with, and then the laptop changes two things.
    pub(crate) fn with_the_example_already_synced(project: &Path) -> Self {
        let space = SpaceAddress::for_project("did:plc:madeupleo", "bike-shop");
        let mut space = SpaceRepositoryInMemory::new(space);
        // Nothing comes in here, so this only notes how both agree.
        let agreed = sync_project_with_space(project, &mut space, "your PDS");
        if let Err(error) = agreed {
            eprintln!("the made-up PDS can't start: {error:#}");
        }
        laptop_ticks_a_box_and_writes_a_note(&mut space);
        Self {
            project: project.to_owned(),
            space: Rc::new(RefCell::new(space)),
            syncs_so_far: Rc::default(),
        }
    }
}

impl NoteSyncWithPds for MadeUpPds {
    fn schedule(&self) -> Option<NoteSyncSchedule> {
        Some(NoteSyncSchedule {
            minutes_between_syncs: 5,
        })
    }

    fn sync_now(&self) {
        let is_first = self.syncs_so_far.get() == 0;
        if !is_first {
            laptop_changes_one_more_line(&mut self.space.borrow_mut(), self.syncs_so_far.get());
        }
        self.syncs_so_far.set(self.syncs_so_far.get() + 1);
        if is_first {
            tell_note_sync(NoteSyncNews::WaitingForSignInInBrowser);
        }
        let this = self.clone();
        Timer::single_shot(if is_first { SIGNING_IN } else { SYNCING }, move || {
            let done =
                sync_project_with_space(&this.project, &mut *this.space.borrow_mut(), "your PDS");
            tell_note_sync(NoteSyncNews::Finished(
                done.map(summary).map_err(|error| format!("{error:#}")),
            ));
        });
    }
}

fn summary(report: SyncReport) -> NoteSyncSummary {
    NoteSyncSummary {
        nodes_taken_in: report.nodes_taken_in,
        nodes_sent: report.nodes_sent,
        changed_on_both_sides: report
            .changed_on_both_sides
            .into_iter()
            .map(|changed| app::ChangedOnBothSides {
                title: changed.title,
                copy_title: changed.copy_title,
            })
            .collect(),
        records_left_alone: report.records_that_are_no_nodes.len(),
    }
}

const CHECKLIST: &str = "plan";

fn laptop_ticks_a_box_and_writes_a_note(space: &mut SpaceRepositoryInMemory) {
    laptop_edits_checklist(space, |text| {
        text.replace("- [ ] Receipts are sent", "- [x] Receipts are sent")
    });
    space.write_as_another_computer(
        "fair",
        Some(json!({
            "$type": "io.github.chaoky.cipo.node",
            "kind": "note",
            "title": "Bike fair stand",
            "text": "Written on the laptop.\n\n- [ ] Bring the card reader\n- [ ] Print the repair price list",
            "edges": [],
            "archived": false,
        })),
    );
}

/// The line that a user may be changing too, to see a clash.
fn laptop_changes_one_more_line(space: &mut SpaceRepositoryInMemory, sync: u32) {
    laptop_edits_checklist(space, |text| {
        let line = "- [ ] Repairs prices confirmed with the workshop";
        let first_done = text
            .lines()
            .find(|found| found.starts_with(line))
            .unwrap_or(line);
        let asked = match sync {
            1 => "(asked on the laptop)".to_owned(),
            times => format!("(asked on the laptop, {times} times)"),
        };
        text.replace(first_done, &format!("{line} {asked}"))
    });
}

fn laptop_edits_checklist(space: &mut SpaceRepositoryInMemory, edit: impl Fn(&str) -> String) {
    let Some(mut record) = space.record(CHECKLIST).cloned() else {
        return;
    };
    let text = record["text"].as_str().unwrap_or_default().to_owned();
    record["text"] = edit(&text).into();
    space.write_as_another_computer(CHECKLIST, Some(record));
}
