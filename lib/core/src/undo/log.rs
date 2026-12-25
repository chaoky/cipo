//! The changes made to a project on this computer, one JSON object per line and the oldest first.

use crate::{
    files::{cipo_folder, inside, local_folder, remove, without_link},
    fs::{self, File, OpenOptions},
};
use anyhow::Result;
use std::{
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};

const NAME: &str = "log.jsonl";
const OLD: &str = "log.old.jsonl";
/// There while the latest change isn't in the log, so that nobody takes the one before it for the latest.
const BEHIND: &str = ".local/log.behind";
/// When it's this long, the next change starts a new one. The one before it is kept.
pub(crate) const FULL: u64 = 8 * 1024 * 1024;
/// How much of its end is read first. Most changes are shorter.
const CHUNK: u64 = 32 * 1024;

/// Adds a line, unless it's the last one already.
pub(crate) fn append(project: &Path, line: &str, full: u64) -> Result<()> {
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
pub(crate) fn catch_up(project: &Path) -> Result<()> {
    remove(&inside(project, BEHIND)?)
}

/// Notes that the latest change couldn't be added.
pub(crate) fn fall_behind(project: &Path) -> Result<()> {
    File::create(inside(project, BEHIND)?)?;
    Ok(())
}

fn is_behind(project: &Path) -> bool {
    let note = cipo_folder(project).join(BEHIND);
    fs::symlink_metadata(&note).is_ok()
}

/// The lines from the newest to the oldest. None if the last one isn't whole, or missing. They end early where the
/// log can't be read.
pub(crate) fn backwards(project: &Path) -> impl Iterator<Item = String> {
    let folder = cipo_folder(project).join(".local");
    let names = (!is_behind(project)).then_some([NAME, OLD]);
    // Without the newer file, nobody knows what came after the older one.
    let files = names.into_iter().flatten();
    let files = files.map_while(move |name| Backwards::open(&folder.join(name)));
    files.flatten()
}

/// One file of the log, read from its end.
struct Backwards {
    file: File,
    /// Where `text` starts in it.
    start: u64,
    /// What's read and not given yet. It ends with a line break, unless it's empty.
    text: Vec<u8>,
    size: u64,
}

impl Backwards {
    fn open(path: &Path) -> Option<Self> {
        let about = fs::symlink_metadata(path).ok()?;
        let mut log = Self {
            file: File::open(path).ok().filter(|_| about.is_file())?,
            start: about.len(),
            text: vec![],
            size: CHUNK,
        };
        log.read_more().ok()?;
        (log.text.last() == Some(&b'\n')).then_some(log)
    }

    /// Each time more than before, because a line can be long.
    fn read_more(&mut self) -> Result<()> {
        let start = self.start.saturating_sub(self.size);
        let mut text = vec![0; (self.start - start) as usize];
        self.file.seek(SeekFrom::Start(start))?;
        self.file.read_exact(&mut text)?;
        text.append(&mut self.text);
        (self.start, self.text, self.size) = (start, text, self.size * 2);
        Ok(())
    }
}

impl Iterator for Backwards {
    type Item = String;

    fn next(&mut self) -> Option<String> {
        loop {
            let line = self.text.strip_suffix(b"\n").unwrap_or_default();
            let at = memchr::memrchr(b'\n', line);
            let from = at.map(|at| at + 1).or((self.start == 0).then_some(0));
            if let Some(from) = from {
                let mut line = self.text.split_off(from);
                line.pop()?;
                return String::from_utf8(line).ok();
            }
            self.read_more().ok()?;
        }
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
        fs::read_to_string(folder.join(".cipo/.local").join(name)).unwrap_or_default()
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
        let path = folder.join(".cipo/.local").join(NAME);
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
        let last = || backwards(folder).next();
        assert_eq!(last(), None);
        for size in [1, CHUNK - 1, CHUNK, 20 * CHUNK] {
            let line = "x".repeat(size as usize);
            append(folder, &line, FULL).unwrap();
            assert_eq!(last(), Some(line));
        }
        let path = folder.join(".cipo/.local").join(NAME);
        for (text, line) in [("", None), ("one\ntw", None), ("one\n", Some("one"))] {
            fs::write(&path, text).unwrap();
            assert_eq!(last().as_deref(), line);
        }
    }

    #[test]
    fn lines_come_back_from_the_newest_on() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let long = "x".repeat(3 * CHUNK as usize);
        let lines = ["one", &long, "two", "three", &long, &long];
        for line in lines {
            append(folder, line, FULL).unwrap();
        }
        // The last one is there already.
        assert!(backwards(folder).eq(lines[..5].iter().rev().copied()));
        fall_behind(folder).unwrap();
        assert_eq!(backwards(folder).next(), None);
    }

    #[test]
    fn a_full_log_makes_way_for_a_new_one() {
        let folder = tempfile::tempdir().unwrap();
        for n in 0..5 {
            append(folder.path(), &format!("line {n}"), 10).unwrap();
        }
        assert_eq!(read(folder.path(), OLD), "line 2\nline 3\n");
        assert_eq!(read(folder.path(), NAME), "line 4\n");
        let all: Vec<_> = backwards(folder.path()).collect();
        assert_eq!(all, ["line 4", "line 3", "line 2"]);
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
