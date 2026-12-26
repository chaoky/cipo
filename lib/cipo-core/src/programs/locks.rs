//! Who is starting or closing a node's program, so that it never gets two. Such a lock goes by itself when its
//! holder is stopped, so nobody has to notice that.

use crate::files::{inside, local_folder};
use crate::fs::{self, File, OpenOptions, TryLockError};
use anyhow::{Result, ensure};
use std::path::Path;

/// Released when dropped.
#[derive(Debug)]
pub struct NodeProgramLock(#[allow(dead_code, reason = "it's held, not read")] File);

/// `None` while somebody else has the node's program.
pub fn try_lock_node_program(project: &Path, node: &str) -> Result<Option<NodeProgramLock>> {
    let file = open(project, node)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(NodeProgramLock(file))),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

fn open(project: &Path, node: &str) -> Result<File> {
    ensure!(
        !node.contains(['/', '\0']) && !node.starts_with('.'),
        "{node:?} can't be the ID of a node"
    );
    fs::create_dir_all(local_folder(project)?.join("locks"))?;
    let path = inside(project, &format!(".local/locks/{node}.program"))?;
    let mut options = OpenOptions::new();
    Ok(options
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_at_a_time_for_each_node() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let held = try_lock_node_program(folder, "a").unwrap();
        assert!(held.is_some());
        assert!(try_lock_node_program(folder, "a").unwrap().is_none());
        assert!(try_lock_node_program(folder, "b").unwrap().is_some());
        drop(held);
        assert!(try_lock_node_program(folder, "a").unwrap().is_some());
        assert!(try_lock_node_program(folder, "../a").is_err());
    }
}
