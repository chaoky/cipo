//! Which colours the window uses on this computer. Appearance is a personal choice, so it's kept in
//! `.local/running.toml`, beside the pins, and never in `cipo.toml`, which a whole team may share.
use serde::{Deserialize, Serialize};

/// Like Obsidian, Cipó follows the light or dark setting of the system unless the user picks one of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ColorThemeChoice {
    #[default]
    FollowSystem,
    Light,
    Dark,
}

impl ColorThemeChoice {
    /// The default, which the file leaves out.
    pub(crate) fn is_follow_system(&self) -> bool {
        *self == Self::FollowSystem
    }
}
