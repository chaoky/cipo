//! The sync of the open project with its space on the user's AT Protocol PDS: where it stands, when it runs by
//! itself, and how the sidebar and the bar tell about it. The sync itself runs behind `backend::NoteSyncWithPds`:
//! on a thread of its own, or in the browser mock against a space kept in memory.
//!
//! What a sync brings in is one change in the project's log, so the toast names it and can undo it, like a change
//! that Claude makes. Nothing says that a sync worked. The bar tells what went wrong, and about a node that was
//! changed here and on the PDS, whose copy from the PDS is now beside it.

use crate::{model::Model, ui, update::Effect};

/// How often a project syncs by itself, as `config.lua` says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoteSyncSchedule {
    /// 0 syncs only when asked.
    pub minutes_between_syncs: u32,
}

/// What the sync tells the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteSyncNews {
    /// The PDS's page to sign in is open in the browser.
    WaitingForSignInInBrowser,
    /// With what it did, or why it didn't.
    Finished(Result<NoteSyncSummary, String>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteSyncSummary {
    pub nodes_taken_in: usize,
    pub nodes_sent: usize,
    pub changed_on_both_sides: Vec<ChangedOnBothSides>,
    /// Records in the space that aren't nodes Cipó can read, left as they are.
    pub records_left_alone: usize,
}

/// A node that both sides changed differently, and the note beside it with the PDS's version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedOnBothSides {
    pub title: String,
    pub copy_title: String,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct NoteSyncStatus {
    /// `None` for a project that `config.lua` doesn't name: it doesn't sync, and nothing shows.
    pub schedule: Option<NoteSyncSchedule>,
    pub activity: NoteSyncActivity,
    /// In seconds since 1970.
    pub last_started_at: Option<u64>,
    pub last_synced_at: Option<u64>,
    /// Why the last sync didn't go through.
    pub failure: Option<String>,
    /// The time the window last knew, for "3 minutes ago": it's told once a minute.
    pub clock_seconds: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum NoteSyncActivity {
    #[default]
    Resting,
    Syncing,
    WaitingForSignIn,
}

impl NoteSyncStatus {
    pub(crate) fn new(schedule: Option<NoteSyncSchedule>) -> Self {
        Self {
            schedule,
            ..Self::default()
        }
    }

    fn is_running(&self) -> bool {
        self.activity != NoteSyncActivity::Resting
    }
}

/// The key, the row in the sidebar, or the project just opened. One sync at a time.
pub(crate) fn sync_now(model: &mut Model, now: u64) -> Vec<Effect> {
    let status = &mut model.note_sync;
    status.clock_seconds = now;
    if status.schedule.is_none() || status.is_running() {
        return vec![];
    }
    status.activity = NoteSyncActivity::Syncing;
    status.last_started_at = Some(now);
    vec![Effect::SyncNotesWithPds]
}

/// Once a minute: syncs when it's time, counted from the start of the last one.
pub(crate) fn minute_passed(model: &mut Model, now: u64) -> Vec<Effect> {
    model.note_sync.clock_seconds = now;
    let Some(schedule) = model.note_sync.schedule else {
        return vec![];
    };
    let every = u64::from(schedule.minutes_between_syncs) * 60;
    let is_due = model
        .note_sync
        .last_started_at
        .is_none_or(|started| now.saturating_sub(started) >= every);
    if every == 0 || !is_due {
        return vec![];
    }
    sync_now(model, now)
}

pub(crate) fn heard(model: &mut Model, news: NoteSyncNews, now: u64) -> Vec<Effect> {
    let status = &mut model.note_sync;
    status.clock_seconds = now;
    match news {
        NoteSyncNews::WaitingForSignInInBrowser => {
            status.activity = NoteSyncActivity::WaitingForSignIn;
            vec![]
        }
        NoteSyncNews::Finished(Ok(summary)) => {
            status.activity = NoteSyncActivity::Resting;
            status.last_synced_at = Some(now);
            status.failure = None;
            model.problems.note_sync = changed_on_both_sides_notice(&summary.changed_on_both_sides);
            // The files changed; a watcher notices too, but not in a browser.
            (summary.nodes_taken_in > 0)
                .then_some(Effect::ReadProjectAgain)
                .into_iter()
                .collect()
        }
        NoteSyncNews::Finished(Err(reason)) => {
            status.activity = NoteSyncActivity::Resting;
            status.failure = Some(reason.clone());
            model.problems.note_sync = Some(format!("Couldn't sync with your PDS: {reason}"));
            vec![]
        }
    }
}

fn changed_on_both_sides_notice(changed: &[ChangedOnBothSides]) -> Option<String> {
    match changed {
        [] => None,
        [one] => Some(format!(
            "\"{}\" was changed here and on your PDS, differently. Your PDS's version is in \"{}\".",
            one.title, one.copy_title
        )),
        many => Some(format!(
            "{} nodes were changed here and on your PDS, differently. Each has a note with your PDS's version beside it.",
            many.len()
        )),
    }
}

/// The row in the sidebar: how the sync stands, with the tip's second line.
pub(crate) fn indicator(status: &NoteSyncStatus, now: u64) -> ui::NoteSyncIndicator {
    let Some(_) = status.schedule else {
        return ui::NoteSyncIndicator {
            activity: ui::NoteSyncActivity::NotSetUp,
            status: "".into(),
            tip: "".into(),
        };
    };
    let (activity, shown, tip) = match (status.activity, &status.failure) {
        (NoteSyncActivity::Syncing, _) => (
            ui::NoteSyncActivity::Syncing,
            "Syncing".to_owned(),
            "Syncing this project's nodes with its space on your PDS.".to_owned(),
        ),
        (NoteSyncActivity::WaitingForSignIn, _) => (
            ui::NoteSyncActivity::WaitingForSignIn,
            "Sign in".to_owned(),
            "Sign in to your PDS on the page that opened in your browser. Cipó never sees your password.".to_owned(),
        ),
        (NoteSyncActivity::Resting, Some(failure)) => (
            ui::NoteSyncActivity::Failed,
            "Failed".to_owned(),
            format!("{failure} Click to try again."),
        ),
        (NoteSyncActivity::Resting, None) => (
            ui::NoteSyncActivity::Resting,
            String::new(),
            synced_when(status, now),
        ),
    };
    ui::NoteSyncIndicator {
        activity,
        status: shown.into(),
        tip: tip.into(),
    }
}

fn synced_when(status: &NoteSyncStatus, now: u64) -> String {
    let every = status
        .schedule
        .map_or(0, |schedule| schedule.minutes_between_syncs);
    let by_itself = match every {
        0 => "It syncs when you click here.".to_owned(),
        1 => "It syncs every minute by itself.".to_owned(),
        minutes => format!("It syncs every {minutes} minutes by itself."),
    };
    let Some(synced) = status.last_synced_at else {
        return format!("Not synced yet. {by_itself}");
    };
    let minutes = now.saturating_sub(synced) / 60;
    let when = match minutes {
        0 => "Synced just now.".to_owned(),
        1 => "Synced a minute ago.".to_owned(),
        minutes => format!("Synced {minutes} minutes ago."),
    };
    format!("{when} {by_itself}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::tests::sample;

    fn syncing_every(minutes: u32) -> Model {
        let mut model = sample();
        model.note_sync = NoteSyncStatus::new(Some(NoteSyncSchedule {
            minutes_between_syncs: minutes,
        }));
        model
    }

    #[test]
    fn a_project_that_the_config_doesnt_name_never_syncs_or_shows() {
        let mut model = sample();
        assert!(sync_now(&mut model, 100).is_empty());
        assert!(minute_passed(&mut model, 100).is_empty());
        let shown = indicator(&model.note_sync, 100);
        assert_eq!(shown.activity, ui::NoteSyncActivity::NotSetUp);
    }

    #[test]
    fn one_sync_runs_at_a_time_and_the_next_comes_when_it_is_due() {
        let mut model = syncing_every(5);
        assert!(matches!(
            minute_passed(&mut model, 1_000)[..],
            [Effect::SyncNotesWithPds]
        ));
        assert!(sync_now(&mut model, 1_010).is_empty(), "one is running");
        heard(
            &mut model,
            NoteSyncNews::Finished(Ok(NoteSyncSummary::default())),
            1_020,
        );
        assert!(
            minute_passed(&mut model, 1_200).is_empty(),
            "not five minutes yet"
        );
        assert!(!minute_passed(&mut model, 1_300).is_empty());
        let mut asked_only = syncing_every(0);
        assert!(minute_passed(&mut asked_only, 1_000).is_empty());
        assert!(!sync_now(&mut asked_only, 1_000).is_empty());
    }

    #[test]
    fn the_row_and_the_bar_tell_how_it_stands() {
        let mut model = syncing_every(5);
        assert_eq!(
            indicator(&model.note_sync, 0).tip,
            "Not synced yet. It syncs every 5 minutes by itself."
        );
        sync_now(&mut model, 0);
        heard(&mut model, NoteSyncNews::WaitingForSignInInBrowser, 1);
        assert_eq!(
            indicator(&model.note_sync, 1).activity,
            ui::NoteSyncActivity::WaitingForSignIn
        );
        heard(
            &mut model,
            NoteSyncNews::Finished(Err("your PDS can't be reached".into())),
            2,
        );
        let failed = indicator(&model.note_sync, 2);
        assert_eq!(failed.activity, ui::NoteSyncActivity::Failed);
        assert_eq!(
            model.problems.note_sync.as_deref(),
            Some("Couldn't sync with your PDS: your PDS can't be reached")
        );
        sync_now(&mut model, 3);
        let summary = NoteSyncSummary {
            nodes_taken_in: 2,
            changed_on_both_sides: vec![ChangedOnBothSides {
                title: "Plan".into(),
                copy_title: "Plan (from your PDS)".into(),
            }],
            ..NoteSyncSummary::default()
        };
        let effects = heard(&mut model, NoteSyncNews::Finished(Ok(summary)), 190);
        assert!(matches!(effects[..], [Effect::ReadProjectAgain]));
        assert_eq!(
            model.problems.note_sync.as_deref(),
            Some(
                "\"Plan\" was changed here and on your PDS, differently. Your PDS's version is in \"Plan (from your PDS)\"."
            )
        );
        assert_eq!(
            indicator(&model.note_sync, 310).tip,
            "Synced 2 minutes ago. It syncs every 5 minutes by itself."
        );
    }
}
