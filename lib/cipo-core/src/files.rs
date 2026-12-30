//! Changing the project's files safely while other programs use them.

use crate::fs::{self, File, OpenOptions};
use anyhow::{Context, Result, ensure};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// Everything Cipó keeps is in here, so the rest of the project's folder is the user's.
pub(crate) fn cipo_folder(project: &Path) -> PathBuf {
    project.join(".cipo")
}

/// The nearest folder above this one with a map, when this one has none. Opening a folder inside a
/// project, as a terminal in its repo would, would otherwise start a second, empty map there.
pub fn map_above(folder: &Path) -> Option<PathBuf> {
    if cipo_folder(folder).is_dir() {
        return None;
    }
    let mut above = folder.ancestors().skip(1);
    above
        .find(|above| cipo_folder(above).is_dir())
        .map(Path::to_path_buf)
}

/// A map starts with its `.cipo` folder, which the first change makes, such as a new node. Until then
/// nothing is written, so opening a folder by mistake, or a folder inside a project, leaves nothing behind.
pub fn map_has_started(project: &Path) -> bool {
    fs::exists(cipo_folder(project))
}

/// A path inside Cipó's folder. A link on the way could lead out of the project, and a project from
/// somebody else can bring one, so it's refused.
pub(crate) fn inside(project: &Path, name: &str) -> Result<PathBuf> {
    let mut path = cipo_folder(project);
    for part in name.split('/') {
        path.push(part);
        ensure!(
            !fs::is_symlink(&path),
            "{} is a link, and Cipó doesn't change what's behind one",
            path.display()
        );
    }
    Ok(path)
}

/// Held while changing the project's files. Released when dropped.
pub(crate) fn lock(project: &Path) -> Result<File> {
    start_map_with_first_write(project)?;
    local_folder(project)?;
    let path = inside(project, ".local/lock")?;
    let mut options = OpenOptions::new();
    let file = options
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.lock()?;
    Ok(file)
}

/// Every change takes the lock first, so the first one starts the map: with an empty `nodes` folder, which is
/// what makes a folder read as a map.
fn start_map_with_first_write(project: &Path) -> Result<()> {
    if !map_has_started(project) {
        fs::create_dir_all(cipo_folder(project).join("nodes"))?;
    }
    Ok(())
}

/// Waits for a change that's being made, and holds off the next one. Without a lock file, nothing has
/// ever changed the project.
pub(crate) fn lock_for_reading(project: &Path) -> Result<Option<File>> {
    let Ok(file) = File::open(cipo_folder(project).join(".local/lock")) else {
        return Ok(None);
    };
    file.lock_shared()?;
    Ok(Some(file))
}

/// Replaces a file in one step, so nobody reads half of it.
#[cfg(unix)]
pub(crate) fn write(path: &Path, text: &str) -> Result<()> {
    use std::{fs::Permissions, io::Write, os::unix::fs::PermissionsExt};
    let folder = path.parent().context("no folder")?;
    let mut file = tempfile::Builder::new()
        .prefix(".new-")
        .tempfile_in(folder)
        .map_err(plain)?;
    file.write_all(text.as_bytes())?;
    file.as_file().sync_all()?;
    // Temporary files are private. These are ordinary ones.
    file.as_file()
        .set_permissions(Permissions::from_mode(0o644))?;
    file.persist(path).map_err(|error| plain(error.error))?;
    Ok(())
}

/// Files in memory are replaced in one step anyway.
#[cfg(not(unix))]
pub(crate) fn write(path: &Path, text: &str) -> Result<()> {
    Ok(fs::write(path, text)?)
}

/// Without the name of the temporary file, which means nothing to the user.
#[cfg(unix)]
fn plain(error: std::io::Error) -> anyhow::Error {
    anyhow::anyhow!(error.kind())
}

/// `false` if there's something in its new place already. That stays as it is.
#[cfg(unix)]
pub(crate) fn move_file(from: &Path, to: &Path) -> Result<bool> {
    use rustix::{
        fs::{CWD, RenameFlags, renameat_with},
        io::Errno,
    };
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        Err(Errno::EXIST) => Ok(false),
        // Not every file system can look and move in one step.
        Err(Errno::INVAL | Errno::NOSYS) if !fs::exists(to) => {
            fs::rename(from, to)?;
            Ok(true)
        }
        moved => {
            moved.with_context(|| from.display().to_string())?;
            Ok(true)
        }
    }
}

/// Files in memory have nobody else moving them meanwhile.
#[cfg(not(unix))]
pub(crate) fn move_file(from: &Path, to: &Path) -> Result<bool> {
    if fs::exists(to) {
        return Ok(false);
    }
    fs::rename(from, to).with_context(|| from.display().to_string())?;
    Ok(true)
}

/// What a file holds. `None` when there is no file.
pub(crate) fn read_bytes(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| path.display().to_string()),
    }
}

/// Removes a file, if it's still there.
pub(crate) fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            Err(e).with_context(|| path.display().to_string())
        }
        _ => Ok(()),
    }
}

/// Removes a link, but not what it leads to.
pub(crate) fn without_link(path: &Path) -> Result<()> {
    if fs::is_symlink(path) {
        remove(path)
    } else {
        Ok(())
    }
}

/// Makes sure that files added to a folder, or taken out of it, stay that way after a power cut.
pub(crate) fn sync_folder(folder: &Path) -> Result<()> {
    Ok(File::open(folder)?.sync_all()?)
}

/// The folder for what only means something on this computer. It keeps itself out of git, whatever
/// the project's own rules say.
pub(crate) fn local_folder(project: &Path) -> Result<PathBuf> {
    let local = inside(project, ".local")?;
    fs::create_dir_all(&local)?;
    let ignore = local.join(".gitignore");
    if !fs::exists(&ignore) {
        write(&ignore, "*\n")?;
    }
    Ok(local)
}

#[cfg(test)]
mod map_tests {
    use super::*;

    #[test]
    fn a_folder_without_a_map_finds_the_one_above() {
        let top = tempfile::tempdir().unwrap();
        let inner = top.path().join("shop/src");
        fs::create_dir_all(&inner).unwrap();
        assert_eq!(map_above(&inner), None, "nothing anywhere");
        fs::create_dir(top.path().join(".cipo")).unwrap();
        assert_eq!(map_above(&inner).as_deref(), Some(top.path()));
        assert_eq!(map_above(top.path()), None, "it has its own");
        fs::create_dir(inner.join(".cipo")).unwrap();
        assert_eq!(map_above(&inner), None, "started here on purpose");
    }
}
