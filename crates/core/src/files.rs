//! Changing the project's files safely while other programs use them.

use anyhow::{Context, Result};
use std::{
    fs::{self, File, Permissions},
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

/// Everything Cipó keeps is in here, so the rest of the project's folder is the user's.
pub fn cipo_folder(project: &Path) -> PathBuf {
    project.join(".cipo")
}

/// Held while changing the project's files. Released when dropped.
pub fn lock(project: &Path) -> Result<File> {
    let file = File::create(local_folder(project)?.join("lock"))?;
    file.lock()?;
    Ok(file)
}

/// Waits for a change that's being made, and holds off the next one. Without a lock file, nothing has
/// ever changed the project.
pub fn lock_for_reading(project: &Path) -> Result<Option<File>> {
    let Ok(file) = File::open(cipo_folder(project).join(".local/lock")) else {
        return Ok(None);
    };
    file.lock_shared()?;
    Ok(Some(file))
}

/// Replaces a file in one step, so nobody reads half of it.
pub fn write(path: &Path, text: &str) -> Result<()> {
    let folder = path.parent().context("no folder")?;
    let mut file = tempfile::Builder::new()
        .prefix(".new-")
        .tempfile_in(folder)?;
    file.write_all(text.as_bytes())?;
    file.as_file().sync_all()?;
    // Temporary files are private. These are ordinary ones.
    file.as_file()
        .set_permissions(Permissions::from_mode(0o644))?;
    file.persist(path)?;
    Ok(())
}

/// Takes a file out of the project, but keeps it until someone empties the trash. Returns where.
pub fn trash(project: &Path, file: &Path) -> Result<PathBuf> {
    let folder = local_folder(project)?.join("trash");
    fs::create_dir_all(&folder)?;
    let kept = folder.join(file.file_name().context("no file name")?);
    fs::rename(file, &kept)?;
    Ok(kept)
}

/// The folder for what only means something on this computer. It keeps itself out of git, whatever
/// the project's own rules say.
pub fn local_folder(project: &Path) -> Result<PathBuf> {
    let local = cipo_folder(project).join(".local");
    fs::create_dir_all(&local)?;
    let ignore = local.join(".gitignore");
    if !ignore.exists() {
        fs::write(ignore, "*\n")?;
    }
    Ok(local)
}
