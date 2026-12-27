//! Started in a folder that has no map, inside a project that has one, Cipó offers the map above
//! instead of quietly starting a second, empty one. It only offers: the folder the user named wins
//! unless they say otherwise, the way git finds a repository's root but never moves the user there.
//!
//! This is the pure part: what to ask, and what an answer means. `main.rs` asks in the terminal, and
//! `parent_map_offer_window` asks in a small window when there's no terminal.

use std::path::{Path, PathBuf};

/// A folder without a map, and the nearest folder above it with one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParentMapOffer {
    pub folder_without_map: PathBuf,
    pub folder_with_map_above: PathBuf,
}

/// What the user chose when offered the map above.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParentMapOfferAnswer {
    /// Enter or `y`: the offer itself.
    OpenMapAbove,
    /// `h`: an empty `.cipo` folder in the folder they named, so the map above isn't offered there again.
    StartNewMapInFolderWithoutMap,
    /// `n`, Escape in the window, or the end of input: nothing opens.
    OpenNothing,
}

impl ParentMapOffer {
    /// `None` when the folder has a map of its own, or no folder above it has one.
    pub fn for_folder(folder: &Path) -> Option<Self> {
        let folder_with_map_above = cipo_core::map_above(folder)?;
        Some(Self {
            folder_without_map: folder.to_owned(),
            folder_with_map_above,
        })
    }

    /// Printed before reading the answer, without a final line break so the answer goes after it.
    pub fn question_for_terminal(&self) -> String {
        let (without, above) = self.folders_as_text();
        format!(
            "{without} has no map, but {above} has one.\n  \
             Enter or y: open the map in {above}\n  \
             h or here: start a new map in {without}\n  \
             n or no: open nothing\n\
             To open that map without this question: cipo {above}\n\
             > "
        )
    }

    /// After an answer that means none of them. Asking again is kinder than quitting over a typo.
    pub const QUESTION_AGAIN_FOR_TERMINAL: &str = "Enter or y, h or n? ";

    /// Where no window can be shown either, such as without a display: what the user can do instead.
    pub fn explanation_without_terminal(&self) -> String {
        let (without, above) = self.folders_as_text();
        format!(
            "{without} has no map, but {above} has one. To open that: cipo {above}\n\
             To start a map here anyway, make an empty .cipo folder in it."
        )
    }

    fn folders_as_text(&self) -> (String, String) {
        (
            self.folder_without_map.display().to_string(),
            self.folder_with_map_above.display().to_string(),
        )
    }
}

impl ParentMapOfferAnswer {
    /// `None` for an answer that means none of them, so it's asked again. A line of `None` is the end of
    /// input, such as Ctrl+D, which mustn't count as Enter.
    pub fn understood_from_terminal_line(line: Option<&str>) -> Option<Self> {
        let Some(line) = line else {
            return Some(Self::OpenNothing);
        };
        match line.trim().to_lowercase().as_str() {
            "" | "y" | "yes" => Some(Self::OpenMapAbove),
            "h" | "here" => Some(Self::StartNewMapInFolderWithoutMap),
            "n" | "no" => Some(Self::OpenNothing),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_folder_inside_a_project_is_offered_the_map_above() {
        let top = tempfile::tempdir().unwrap();
        let inner = top.path().join("shop/src");
        fs::create_dir_all(&inner).unwrap();
        assert_eq!(ParentMapOffer::for_folder(&inner), None, "no map anywhere");

        fs::create_dir(top.path().join(".cipo")).unwrap();
        let offer = ParentMapOffer::for_folder(&inner).unwrap();
        assert_eq!(offer.folder_without_map, inner);
        assert_eq!(offer.folder_with_map_above, top.path());
        assert_eq!(
            ParentMapOffer::for_folder(top.path()),
            None,
            "it has its own"
        );
    }

    #[test]
    fn the_question_names_both_folders_and_every_answer() {
        let offer = ParentMapOffer {
            folder_without_map: "/home/leo/shop/api".into(),
            folder_with_map_above: "/home/leo/shop".into(),
        };
        assert_eq!(
            offer.question_for_terminal(),
            "/home/leo/shop/api has no map, but /home/leo/shop has one.\n  \
             Enter or y: open the map in /home/leo/shop\n  \
             h or here: start a new map in /home/leo/shop/api\n  \
             n or no: open nothing\n\
             To open that map without this question: cipo /home/leo/shop\n\
             > "
        );
        assert!(
            offer
                .explanation_without_terminal()
                .contains("To open that: cipo /home/leo/shop\n")
        );
    }

    #[test]
    fn enter_takes_the_offer_a_typo_asks_again_and_the_end_of_input_takes_nothing() {
        use ParentMapOfferAnswer::*;
        let answers = [
            (Some("\n"), Some(OpenMapAbove)),
            (Some("  Y \n"), Some(OpenMapAbove)),
            (Some("yes\n"), Some(OpenMapAbove)),
            (Some("h\n"), Some(StartNewMapInFolderWithoutMap)),
            (Some("HERE\n"), Some(StartNewMapInFolderWithoutMap)),
            (Some("n\n"), Some(OpenNothing)),
            (Some("No\n"), Some(OpenNothing)),
            (Some("yse\n"), None),
            (Some("maybe\n"), None),
            (None, Some(OpenNothing)),
        ];
        for (line, expected) in answers {
            assert_eq!(
                ParentMapOfferAnswer::understood_from_terminal_line(line),
                expected,
                "{line:?}"
            );
        }
    }
}
