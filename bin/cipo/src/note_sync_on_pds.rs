//! The real sync: on a thread of its own, with the user's PDS, through `atproto-note-sync`. Signing in opens the
//! PDS's page in the user's browser.

use crate::{
    NoteSyncWithPds,
    note_sync::{ChangedOnBothSides, NoteSyncNews, NoteSyncSchedule, NoteSyncSummary},
    tell_note_sync,
};
use anyhow::{Context, Result};
use atproto_note_sync::{
    SyncReport,
    oauth::{DEFAULT_PLC_DIRECTORY_URL, OAuthClientKind, SignInSettings},
    pds::{PdsSyncSettings, SyncProgress, sync_project_on_pds},
};
use cipo_keybinds::AtprotoNoteSyncConfig;
use std::{
    path::{Path, PathBuf},
    process::Command,
    thread,
};

pub(crate) struct NoteSyncOnPds {
    project: PathBuf,
    /// `None` where the project doesn't sync.
    settings: Option<PdsSyncSettings>,
    schedule: Option<NoteSyncSchedule>,
}

impl NoteSyncOnPds {
    /// The project syncs if `config.lua` names its folder, and there's somewhere to keep the sign-in.
    pub(crate) fn for_project(
        project: &Path,
        config: Option<&AtprotoNoteSyncConfig>,
        session_file: Option<&Path>,
    ) -> Self {
        let synced = config.zip(session_file).and_then(|(config, session_file)| {
            let space_key = config.space_key_for(project)?;
            let settings = PdsSyncSettings {
                sign_in: SignInSettings {
                    pds_url: config.pds_url.clone(),
                    handle: config.handle.clone(),
                    client: match &config.oauth_client_metadata_url {
                        Some(client_id) => OAuthClientKind::Published {
                            client_id: client_id.clone(),
                        },
                        None => OAuthClientKind::LoopbackForDevelopment,
                    },
                    plc_directory_url: DEFAULT_PLC_DIRECTORY_URL.into(),
                },
                space_key: space_key.into(),
                session_file: session_file.to_owned(),
            };
            let schedule = NoteSyncSchedule {
                minutes_between_syncs: config.minutes_between_syncs,
            };
            Some((settings, schedule))
        });
        Self {
            project: project.to_owned(),
            schedule: synced.as_ref().map(|(_, schedule)| *schedule),
            settings: synced.map(|(settings, _)| settings),
        }
    }
}

impl NoteSyncWithPds for NoteSyncOnPds {
    fn schedule(&self) -> Option<NoteSyncSchedule> {
        self.schedule
    }

    fn sync_now(&self) {
        let Some(settings) = self.settings.clone() else {
            return;
        };
        let project = self.project.clone();
        thread::spawn(move || {
            let progress = |progress: SyncProgress| match progress {
                SyncProgress::WaitingForSignInInBrowser => {
                    tell_note_sync(NoteSyncNews::WaitingForSignInInBrowser)
                }
            };
            let done = sync_project_on_pds(&project, &settings, &open_in_browser, &progress);
            let done = done.map(summary).map_err(|error| format!("{error:#}"));
            tell_note_sync(NoteSyncNews::Finished(done));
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
            .map(|changed| ChangedOnBothSides {
                title: changed.title,
                copy_title: changed.copy_title,
            })
            .collect(),
        records_left_alone: report.records_that_are_no_nodes.len(),
    }
}

/// With the desktop's own opener: `xdg-open` on Linux, `open` on macOS.
fn open_in_browser(page: &str) -> Result<()> {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    Command::new(opener)
        .arg(page)
        .spawn()
        .with_context(|| format!("the browser can't be opened with {opener}"))?;
    Ok(())
}
