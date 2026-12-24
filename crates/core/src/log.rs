//! The changes made to a project on this computer, one JSON object per line and the oldest first.

use crate::files::{inside, local_folder, remove, teia_folder, without_link};
use anyhow::Result;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};

const NAME: &str = "log.jsonl";
const OLD: &str = "log.old.jsonl";
/// There while the latest change isn't in the log, so that nobody takes the one before it for the latest.
const BEHIND: &str = ".local/log.behind";
/// When it's this long, the next change starts a new one. The one before it is kept.
pub const FULL: u64 = 8 * 1024 * 1024;
/// How much of its end is read first. Most changes are shorter.
const CHUNK: u64 = 32 * 1024;

/// Adds a line, unless it's the last one already.
pub fn append(project: &Path, line: &str, full: u64) -> Result<()> {
    let folder = local_folder(project)?;
    let path = folder.join(NAME);
    // Only a project from somebody else has a link here, and it could lead to any file.
    without_link(&path)?;
    let mut log = open(&path)?;
    let line = format!("{line}\n");
    if ends_with(&mut log, &line)? {
        return Ok(());
    }
    cut_torn_line(&mut log)?;
    if log.metadata()?.len() >= full {
        fs::rename(&path, folder.join(OLD))?;
        log = open(&path)?;
    }
    log.seek(SeekFrom::End(0))?;
    log.write_all(line.as_bytes())?;
    log.sync_all()?;
    Ok(())
}

/// Notes that the latest change is in the log again.
pub fn catch_up(project: &Path) -> Result<()> {
    remove(&inside(project, BEHIND)?)
}

/// Notes that the latest change couldn't be added.
pub fn fall_behind(project: &Path) -> Result<()> {
    File::create(inside(project, BEHIND)?)?;
    Ok(())
}

fn is_behind(project: &Path) -> bool {
    let note = teia_folder(project).join(BEHIND);
    note.symlink_metadata().is_ok()
}

/// The latest lines, back to the first one that will do, and the newest first. `None` without such a line, or
/// if the last one isn't whole.
pub fn since(project: &Path, will_do: impl Fn(&str) -> bool) -> Result<Option<Vec<String>>> {
    let path = teia_folder(project).join(".local").join(NAME);
    if is_behind(project) || !path.symlink_metadata().is_ok_and(|about| about.is_file()) {
        return Ok(None);
    }
    let mut log = File::open(path)?;
    let length = log.metadata()?.len();
    let mut size = CHUNK;
    loop {
        let start = length.saturating_sub(size);
        let mut end = vec![];
        log.seek(SeekFrom::Start(start))?;
        log.read_to_end(&mut end)?;
        if end.pop() != Some(b'\n') {
            return Ok(None);
        }
        let mut lines = end.rsplit(|byte| *byte == b'\n').peekable();
        let mut found = vec![];
        while let Some(line) = lines.next() {
            // The first one read can be the end of a longer line.
            if start > 0 && lines.peek().is_none() {
                break;
            }
            let line = String::from_utf8(line.to_vec())?;
            let is_enough = will_do(&line);
            found.push(line);
            if is_enough {
                return Ok(Some(found));
            }
        }
        if start == 0 {
            return Ok(None);
        }
        size *= 8;
    }
}

fn open(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    Ok(options.open(path)?)
}

fn ends_with(log: &mut File, line: &str) -> Result<bool> {
    let Some(start) = log.metadata()?.len().checked_sub(line.len() as u64) else {
        return Ok(false);
    };
    let mut end = vec![];
    log.seek(SeekFrom::Start(start))?;
    log.read_to_end(&mut end)?;
    Ok(end == line.as_bytes())
}

/// Writing the last line may have been interrupted.
fn cut_torn_line(log: &mut File) -> Result<()> {
    if log.metadata()?.len() == 0 || ends_with(log, "\n")? {
        return Ok(());
    }
    let mut text = vec![];
    log.rewind()?;
    log.read_to_end(&mut text)?;
    let whole = text.iter().rposition(|byte| *byte == b'\n');
    log.set_len(whole.map_or(0, |end| end as u64 + 1))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(folder: &Path, name: &str) -> String {
        fs::read_to_string(folder.join(".teia/.local").join(name)).unwrap_or_default()
    }

    #[test]
    fn a_line_is_added_once_and_a_torn_one_is_cut() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let append = |line| append(folder, line, FULL).unwrap();
        append("one");
        append("one");
        append("two");
        assert_eq!(read(folder, NAME), "one\ntwo\n");
        let path = folder.join(".teia/.local").join(NAME);
        for (torn, whole) in [("one\ntw", "one\nthree\n"), ("on", "three\n")] {
            fs::write(&path, torn).unwrap();
            append("three");
            assert_eq!(read(folder, NAME), whole);
        }
    }

    #[test]
    fn the_last_line_is_found_unless_it_is_torn() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let last = || {
            since(folder, |_| true)
                .unwrap()
                .map(|lines| lines[0].clone())
        };
        assert_eq!(last(), None);
        for size in [1, CHUNK - 1, CHUNK, 20 * CHUNK] {
            let line = "x".repeat(size as usize);
            append(folder, &line, FULL).unwrap();
            assert_eq!(last(), Some(line));
        }
        let path = folder.join(".teia/.local").join(NAME);
        for (text, line) in [("", None), ("one\ntw", None), ("one\n", Some("one"))] {
            fs::write(&path, text).unwrap();
            assert_eq!(last().as_deref(), line);
        }
    }

    #[test]
    fn lines_that_will_not_do_are_passed_over() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let back_to = |start: &str| since(folder, |line| line.starts_with(start)).unwrap();
        let long = "x".repeat(3 * CHUNK as usize);
        for line in ["one", &long, "two", "three"] {
            append(folder, line, FULL).unwrap();
        }
        assert_eq!(back_to("t").unwrap(), ["three"]);
        assert_eq!(back_to("two").unwrap(), ["three", "two"]);
        assert_eq!(back_to("x").unwrap(), ["three", "two", &long]);
        assert_eq!(back_to("one").unwrap().len(), 4);
        assert_eq!(back_to("four"), None);
    }

    #[test]
    fn a_full_log_makes_way_for_a_new_one() {
        let folder = tempfile::tempdir().unwrap();
        for n in 0..5 {
            append(folder.path(), &format!("line {n}"), 10).unwrap();
        }
        assert_eq!(read(folder.path(), OLD), "line 2\nline 3\n");
        assert_eq!(read(folder.path(), NAME), "line 4\n");
    }

    #[test]
    fn a_link_is_not_followed() {
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("precious");
        fs::write(&target, "mine\n").unwrap();
        let path = local_folder(folder.path()).unwrap().join(NAME);
        std::os::unix::fs::symlink(&target, path).unwrap();
        append(folder.path(), "one", FULL).unwrap();
        assert_eq!(fs::read_to_string(target).unwrap(), "mine\n");
        assert_eq!(read(folder.path(), NAME), "one\n");
    }
}
