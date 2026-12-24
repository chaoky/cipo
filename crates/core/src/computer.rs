//! A name for this computer that a project from somebody else can't guess. What only this computer has goes in
//! a folder with that name, so a project can't bring files of its own there, or have git follow them.

use crate::files::prepare;
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::OnceLock,
};

const MACHINE_ID: &str = "/etc/machine-id";
/// Where a random ID is kept instead, in the user's folder for such things.
const OWN_ID: &str = "teia/computer-id";

/// The same each time, and for every project.
pub fn name() -> Result<&'static str> {
    static NAME: OnceLock<String> = OnceLock::new();
    if NAME.get().is_none() {
        let _ = NAME.set(find(Path::new(MACHINE_ID), state_folder())?);
    }
    NAME.get().map(String::as_str).context("it was just set")
}

fn state_folder() -> Option<PathBuf> {
    let folder = |name| env::var_os(name).map(PathBuf::from);
    let own = folder("XDG_STATE_HOME").or_else(|| Some(folder("HOME")?.join(".local/state")));
    own.filter(|folder| folder.is_absolute())
}

fn find(machine_id: &Path, state: Option<PathBuf>) -> Result<String> {
    if let Some(id) = read(machine_id) {
        return Ok(hide(&id));
    }
    let path = state.context("this computer has no ID, and the user no folder for one")?;
    let path = path.join(OWN_ID);
    if read(&path).is_none() {
        create(&path).with_context(|| path.display().to_string())?;
    }
    let id = read(&path);
    ensure!(id.is_some(), "{} holds no ID", path.display());
    Ok(hide(&id.unwrap_or_default()))
}

/// While a system is being installed, the file can say something else.
fn read(path: &Path) -> Option<String> {
    let id = fs::read_to_string(path).ok()?;
    let id = id.trim();
    let is_id = id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit());
    is_id.then(|| id.to_owned())
}

/// Another teia can do the same now. Whoever is first decides.
fn create(path: &Path) -> Result<()> {
    let folder = path.parent().context("no folder")?;
    fs::create_dir_all(folder)?;
    let id = uuid::Uuid::new_v4().simple().to_string();
    match prepare(folder, id.as_bytes())?.persist_noclobber(path) {
        Err(error) if error.error.kind() != ErrorKind::AlreadyExists => Err(error.into()),
        _ => Ok(()),
    }
}

/// The ID itself is meant to stay secret, and other programs that hash it should get something else.
fn hide(id: &str) -> String {
    let hash = Sha256::digest(format!("teia: folder of this computer\0{id}"));
    hash.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_stays_the_same_and_does_not_give_the_id_away() {
        let folder = tempfile::tempdir().unwrap();
        let machine = folder.path().join("machine-id");
        let id = "0123456789abcdef0123456789abcdef";
        fs::write(&machine, format!("{id}\n")).unwrap();
        let name = find(&machine, None).unwrap();
        assert_eq!(name, find(&machine, None).unwrap());
        assert!(name.len() == 32 && name != id);
        assert_eq!(super::name().unwrap(), super::name().unwrap());
    }

    #[test]
    fn without_a_machine_id_a_random_one_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let machine = folder.path().join("machine-id");
        let (one, other) = (folder.path().join("one"), folder.path().join("other"));
        for text in [None, Some(""), Some("uninitialized\n")] {
            if let Some(text) = text {
                fs::write(&machine, text).unwrap();
            }
            let name = find(&machine, Some(one.clone())).unwrap();
            assert_eq!(name, find(&machine, Some(one.clone())).unwrap());
            assert_ne!(name, find(&machine, Some(other.clone())).unwrap());
        }
        assert!(find(&machine, None).is_err(), "never a name to guess");
        fs::write(one.join(OWN_ID), "damaged").unwrap();
        assert!(find(&machine, Some(one)).is_err());
    }
}
