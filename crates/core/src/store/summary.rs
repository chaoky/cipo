//! Which summaries are asked for, and what became of them. Each costs the user something, so it's decided here,
//! in one step, who asks for which.

use super::lock;
use crate::{
    Covered, Kind, Local, NewSummary, Project, Running, Summary,
    entry::Entry,
    files::{inside, remove},
    write_local,
};
use anyhow::Result;
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// Asks for a summary of a node's conversation, unless somebody has done that since `last`, the try before.
/// `None` as well if there's nothing to write, or nobody to write it for.
pub fn begin_summary(folder: &Path, id: &str, last: Try) -> Result<Option<SummaryJob>> {
    let _lock = lock(folder)?;
    let project = Project::read(folder)?;
    let node = project.get(id).filter(|node| node.kind == Kind::Agent);
    let Some(node) = node else {
        return Ok(None);
    };
    let mut job = None;
    Local::update_locked(folder, |local| {
        let Some(running) = local.nodes.get_mut(id) else {
            return;
        };
        forget_if_covered(running);
        let running = Some(running).filter(|r| r.owes_summary() && last.is(r.tried));
        job = running.and_then(|running| {
            Some(SummaryJob {
                session: running.claude_session.clone()?,
                covers: Covered {
                    turn: running.prompted?,
                    tried: running.begin_summary(),
                },
                previous: node.body.clone(),
                dir: project.dir_of(node),
            })
        });
    })?;
    Ok(job)
}

/// Which try comes before a new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Try {
    /// The user asks for it, so any.
    Any,
    /// This one, or none yet.
    After(Option<u64>),
}

impl Try {
    fn is(self, last: Option<u64>) -> bool {
        self == Self::Any || self == Self::After(last)
    }
}

/// A summary to write.
#[derive(Clone, Debug)]
pub struct SummaryJob {
    pub session: String,
    pub covers: Covered,
    pub previous: String,
    /// Where the node's program runs.
    pub dir: PathBuf,
}

/// A summary was asked for once more while the last one was being written, and that one covers everything. So
/// there's nothing to write, and nothing that went wrong.
fn forget_if_covered(running: &mut Running) {
    if !running.owes_summary() {
        running.summary = None;
    }
}

/// Notes how it ended without a summary, unless another try has begun or the conversation has made way for
/// another.
pub fn end_summary(folder: &Path, id: &str, job: &SummaryJob, how: Summary) -> Result<()> {
    Local::update(folder, |local| {
        let running = local.nodes.get_mut(id).filter(|running| {
            running.tried == Some(job.covers.tried)
                && running.claude_session.as_ref() == Some(&job.session)
        });
        if let Some(running) = running {
            let has_gone_on = running.prompted != Some(job.covers.turn);
            running.summary = Some(match how {
                Summary::Rejected(reason) if has_gone_on => Summary::Failed(reason),
                how => how,
            });
        }
    })
    .map(drop)
}

/// Another try may have begun meanwhile. That one says itself how it goes.
pub fn note(folder: &Path, entry: &Entry) -> Result<()> {
    let Some(covered) = entry.summarised else {
        return Ok(());
    };
    Local::update_locked(folder, |local| {
        if let Some(running) = local.nodes.get_mut(&entry.node) {
            running.summarised = Some(covered.turn);
            if running.tried == Some(covered.tried) {
                running.summary = None;
            }
            forget_if_covered(running);
        }
    })
    .map(drop)
}

/// Keeps a summary that can't be saved now, because it's paid for.
pub fn keep_summary(folder: &Path, summary: &NewSummary) -> Result<()> {
    let text = serde_json::to_string(summary)?;
    write_local(folder, &format!("{KEPT}/{}.json", summary.node), &text)
}

pub fn kept_summary(folder: &Path, id: &str) -> Result<Option<NewSummary>> {
    match fs::read_to_string(kept_file(folder, id)?) {
        // One that can't be read is of no use to anybody.
        Ok(text) => Ok(serde_json::from_str(&text).ok()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub fn drop_kept(folder: &Path, id: &str) -> Result<()> {
    remove(&kept_file(folder, id)?)
}

/// The folder for them.
const KEPT: &str = "summaries";

fn kept_file(folder: &Path, id: &str) -> Result<PathBuf> {
    inside(folder, &format!(".local/{KEPT}/{id}.json"))
}
