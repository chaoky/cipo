//! What programs in a terminal may do with the computer's clipboard, as `config.lua` sets it in
//! `cipo.clipboard`:
//!
//! ```lua
//! cipo.clipboard.programs_can_copy = true
//! cipo.clipboard.show_when_a_program_copies = true
//! ```
//!
//! A program copies with OSC 52, as Claude Code's `/copy` and Neovim's yank do. Only the terminal that's open in
//! Focus can copy at all, whatever is set here: a program in a terminal that isn't on the screen never reaches
//! the clipboard.

/// Both are on without a config.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProgramClipboardSettings {
    /// Whether a copy made by the program in the terminal that's open in Focus goes on the clipboard.
    pub programs_can_copy_to_clipboard: bool,
    /// Whether the terminal says so, for a moment, when a program's copy went on the clipboard.
    pub show_confirmation_when_a_program_copies: bool,
}

impl Default for ProgramClipboardSettings {
    fn default() -> Self {
        Self {
            programs_can_copy_to_clipboard: true,
            show_confirmation_when_a_program_copies: true,
        }
    }
}

/// One setting in `cipo.clipboard`, by the name that `config.lua` gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramClipboardSettingName {
    ProgramsCanCopy,
    ShowWhenAProgramCopies,
}

impl ProgramClipboardSettingName {
    /// In the order the default config lists them.
    pub const ALL: &[Self] = &[Self::ProgramsCanCopy, Self::ShowWhenAProgramCopies];

    /// As in `cipo.clipboard.programs_can_copy`.
    pub fn config_name(self) -> &'static str {
        match self {
            Self::ProgramsCanCopy => "programs_can_copy",
            Self::ShowWhenAProgramCopies => "show_when_a_program_copies",
        }
    }

    /// What it does, for the default config.
    pub fn what_it_does(self) -> &'static str {
        match self {
            Self::ProgramsCanCopy => {
                "A copy that the program in the terminal open in Focus makes, as with Claude Code's /copy or Neovim's yank, goes on the clipboard."
            }
            Self::ShowWhenAProgramCopies => {
                "The terminal says so for a moment when a program's copy went on the clipboard."
            }
        }
    }

    pub fn from_config_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|setting| setting.config_name() == name)
    }
}

impl ProgramClipboardSettings {
    pub fn value_of(self, setting: ProgramClipboardSettingName) -> bool {
        match setting {
            ProgramClipboardSettingName::ProgramsCanCopy => self.programs_can_copy_to_clipboard,
            ProgramClipboardSettingName::ShowWhenAProgramCopies => {
                self.show_confirmation_when_a_program_copies
            }
        }
    }

    pub fn set(&mut self, setting: ProgramClipboardSettingName, value: bool) {
        match setting {
            ProgramClipboardSettingName::ProgramsCanCopy => {
                self.programs_can_copy_to_clipboard = value
            }
            ProgramClipboardSettingName::ShowWhenAProgramCopies => {
                self.show_confirmation_when_a_program_copies = value
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_is_found_by_its_name() {
        for &setting in ProgramClipboardSettingName::ALL {
            let name = setting.config_name();
            assert_eq!(
                ProgramClipboardSettingName::from_config_name(name),
                Some(setting)
            );
        }
        assert_eq!(ProgramClipboardSettingName::from_config_name("on"), None);
    }

    #[test]
    fn setting_one_leaves_the_other() {
        let mut settings = ProgramClipboardSettings::default();
        settings.set(ProgramClipboardSettingName::ProgramsCanCopy, false);
        assert!(!settings.programs_can_copy_to_clipboard);
        assert!(settings.show_confirmation_when_a_program_copies);
    }
}
