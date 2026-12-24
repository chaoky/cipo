//! Who is doing something with a node that takes a while. Such a lock goes by itself when its program is
//! stopped, so nobody has to notice that.

use crate::files::{inside, local_folder, teia_folder};
use anyhow::{Result, ensure};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    path::Path,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    /// Starting or closing its program, so that it never gets two.
    Program,
    /// Writing its summary, so that nobody pays for it twice.
    Summary,
    /// Reading what its terminal has printed and saving it, so that nothing older comes after it.
    Output,
}

/// Released when dropped.
#[derive(Debug)]
pub struct Held(#[allow(dead_code, reason = "it's held, not read")] File);

/// Waits until nobody else does this with the node.
pub fn hold(project: &Path, node: &str, task: Task) -> Result<Held> {
    let file = open(project, node, task)?;
    file.lock()?;
    Ok(Held(file))
}

/// `None` while somebody else does this with the node.
pub fn try_hold(project: &Path, node: &str, task: Task) -> Result<Option<Held>> {
    let file = open(project, node, task)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(Held(file))),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

/// Holds it for an instant to find out, so whoever wants it for longer has to wait for it.
pub fn is_held(project: &Path, node: &str, task: Task) -> bool {
    let path = teia_folder(project).join(name(node, task));
    let Ok(file) = File::open(path) else {
        return false;
    };
    matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock))
}

fn open(project: &Path, node: &str, task: Task) -> Result<File> {
    ensure!(
        !node.contains(['/', '\0']) && !node.starts_with('.'),
        "{node:?} can't be the ID of a node"
    );
    fs::create_dir_all(local_folder(project)?.join("locks"))?;
    let path = inside(project, &name(node, task))?;
    let mut options = OpenOptions::new();
    Ok(options
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?)
}

fn name(node: &str, task: Task) -> String {
    let task = match task {
        Task::Program => "program",
        Task::Summary => "summary",
        Task::Output => "output",
    };
    format!(".local/locks/{node}.{task}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_at_a_time_for_each_node_and_task() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        assert!(!is_held(folder, "a", Task::Summary));
        let held = try_hold(folder, "a", Task::Summary).unwrap();
        assert!(held.is_some() && is_held(folder, "a", Task::Summary));
        assert!(try_hold(folder, "a", Task::Summary).unwrap().is_none());
        assert!(try_hold(folder, "a", Task::Program).unwrap().is_some());
        assert!(try_hold(folder, "b", Task::Summary).unwrap().is_some());
        drop(held);
        assert!(!is_held(folder, "a", Task::Summary));
        hold(folder, "a", Task::Summary).unwrap();
        assert!(try_hold(folder, "../a", Task::Summary).is_err());
    }
}
