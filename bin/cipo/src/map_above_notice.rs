//! Started in a folder without a map, inside a project that has one, Cipó opens the folder it was given:
//! a new, empty map, which writes nothing until its first node. It says where the map above is, the way
//! git would find a repository's root, so opening that one is one command away.
//!
//! This is the pure part: whether to say it, and what. `main.rs` prints it.

use std::path::{Path, PathBuf};

/// A folder without a map, and the nearest folder above it with one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapAboveNotice {
    pub folder_without_map: PathBuf,
    pub folder_with_map_above: PathBuf,
}

impl MapAboveNotice {
    /// `None` when the folder has a map of its own, or no folder above it has one.
    pub fn for_folder(folder: &Path) -> Option<Self> {
        let folder_with_map_above = cipo_core::map_above(folder)?;
        Some(Self {
            folder_without_map: folder.to_owned(),
            folder_with_map_above,
        })
    }

    /// What opens, and the command for the map above.
    pub fn text_for_terminal(&self) -> String {
        let without = self.folder_without_map.display();
        let above = self.folder_with_map_above.display();
        format!(
            "Opening a new map in {without}. It's saved once you add a node.\n\
             The project's map is in {above}. To open it: cipo {above}"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_folder_inside_a_project_is_told_of_the_map_above() {
        let top = tempfile::tempdir().unwrap();
        let inner = top.path().join("shop/src");
        fs::create_dir_all(&inner).unwrap();
        assert_eq!(MapAboveNotice::for_folder(&inner), None, "no map anywhere");

        fs::create_dir(top.path().join(".cipo")).unwrap();
        let notice = MapAboveNotice::for_folder(&inner).unwrap();
        assert_eq!(notice.folder_without_map, inner);
        assert_eq!(notice.folder_with_map_above, top.path());
        assert_eq!(
            MapAboveNotice::for_folder(top.path()),
            None,
            "it has its own"
        );
    }

    #[test]
    fn the_notice_names_both_folders_and_the_command() {
        let notice = MapAboveNotice {
            folder_without_map: "/home/leo/shop/api".into(),
            folder_with_map_above: "/home/leo/shop".into(),
        };
        assert_eq!(
            notice.text_for_terminal(),
            "Opening a new map in /home/leo/shop/api. It's saved once you add a node.\n\
             The project's map is in /home/leo/shop. To open it: cipo /home/leo/shop"
        );
    }
}
