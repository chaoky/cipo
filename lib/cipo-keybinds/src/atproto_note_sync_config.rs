//! What `cipo.sync.atproto{…}` in `config.lua` says: the user's PDS and handle, and which project syncs with
//! which space. Only projects named there sync, and none without it. No password goes here: signing in happens in
//! the browser, on the PDS's own page.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtprotoNoteSyncConfig {
    /// Such as `https://pds.example.com`.
    pub pds_url: String,
    /// Such as `you.example.com`.
    pub handle: String,
    /// A project's folder, with `~` for the home folder, and the key of its space on the PDS.
    pub space_key_by_project_folder: Vec<(PathBuf, String)>,
    /// How often an open project syncs by itself. 0 syncs only when asked.
    pub minutes_between_syncs: u32,
    /// The address of a published OAuth client metadata document. Without one, Cipó signs in as a development
    /// client on `http://localhost`.
    pub oauth_client_metadata_url: Option<String>,
}

/// Unless `config.lua` says otherwise.
pub const DEFAULT_MINUTES_BETWEEN_SYNCS: u32 = 5;

impl AtprotoNoteSyncConfig {
    /// The space key of the project in this folder, if it's one that syncs.
    pub fn space_key_for(&self, project_folder: &Path) -> Option<&str> {
        let project_folder = same_folder_written_plainly(project_folder);
        self.space_key_by_project_folder
            .iter()
            .find(|(folder, _)| {
                same_folder_written_plainly(&with_home_folder(folder)) == project_folder
            })
            .map(|(_, key)| key.as_str())
    }
}

/// `~/notes` as `/home/you/notes`.
fn with_home_folder(folder: &Path) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match (folder.strip_prefix("~"), home) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => folder.to_owned(),
    }
}

/// Without links and `..`, where the folder is there; else as written, without a `/` at the end.
fn same_folder_written_plainly(folder: &Path) -> PathBuf {
    std::fs::canonicalize(folder).unwrap_or_else(|_| folder.components().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_is_found_by_its_folder_with_or_without_the_home_folder() {
        let home = std::env::var("HOME").unwrap();
        let config = AtprotoNoteSyncConfig {
            pds_url: "https://pds.example.com".into(),
            handle: "you.example.com".into(),
            space_key_by_project_folder: vec![
                ("~/notes".into(), "notes".into()),
                ("/srv/shop/".into(), "shop".into()),
            ],
            minutes_between_syncs: 5,
            oauth_client_metadata_url: None,
        };
        assert_eq!(
            config.space_key_for(&Path::new(&home).join("notes")),
            Some("notes")
        );
        assert_eq!(config.space_key_for(Path::new("/srv/shop")), Some("shop"));
        assert_eq!(config.space_key_for(Path::new("/srv/other")), None);
    }
}
