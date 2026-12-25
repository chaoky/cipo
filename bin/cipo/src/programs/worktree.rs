//! A git worktree of its own for a node, so agents can change the same repo at once without getting in
//! each other's way. It's in `.cipo/.local/worktrees/`, which git leaves alone, on a branch `cipo/<id>`.

use anyhow::{Context, Result, bail};
use std::{path::Path, process::Command};

/// Makes the worktree from the repo that `dir` is in, and returns the node's new folder, as it's written
/// in the node: from the project's folder.
pub(crate) fn make(project: &Path, dir: &Path, id: &str) -> Result<String> {
    let relative = format!(".cipo/.local/worktrees/{id}");
    let place = project.join(&relative);
    if place.exists() {
        bail!("{} is there already", place.display());
    }
    let top =
        git(dir, &["rev-parse", "--show-toplevel"]).context("its folder isn't in a git repo")?;
    let branch = format!("cipo/{id}");
    let place = place.to_string_lossy();
    git(
        Path::new(top.trim()),
        &["worktree", "add", "-b", &branch, &place],
    )?;
    Ok(relative)
}

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git").arg("-C").arg(dir).args(args).output()?;
    if !output.status.success() {
        bail!(
            "git {}: {}",
            args[0],
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_node_gets_a_worktree_on_a_branch_of_its_own() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path();
        let run = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(project)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            )
        };
        run(&["init", "-q", "-b", "main"]);
        std::fs::write(project.join(".gitignore"), ".cipo/.local/\n").unwrap();
        run(&["add", "."]);
        run(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "first",
        ]);

        let dir = make(project, project, "7f3a").unwrap();
        assert_eq!(dir, ".cipo/.local/worktrees/7f3a");
        assert!(project.join(&dir).join(".gitignore").is_file());
        let branch = git(&project.join(&dir), &["branch", "--show-current"]).unwrap();
        assert_eq!(branch.trim(), "cipo/7f3a");
        assert!(make(project, project, "7f3a").is_err(), "once");
        let outside = tempfile::tempdir().unwrap();
        assert!(
            make(outside.path(), outside.path(), "a").is_err(),
            "no repo"
        );
    }
}
