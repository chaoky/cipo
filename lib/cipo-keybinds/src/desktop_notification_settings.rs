//! Whether Cipó shows a desktop notification when a program in a node asks for the user, as `config.lua` sets it
//! with `cipo.notifications`:
//!
//! ```lua
//! cipo.notifications.enabled = false
//! ```
//!
//! Each setting is true or false, and has a name in `config.lua`.

use std::fmt;

/// The settings, as `config.lua` leaves them. Without a config, every one is as `Default` has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesktopNotificationSettings {
    /// `enabled`: any desktop notification at all.
    pub show_desktop_notifications: bool,
    /// `when_a_program_rings_the_bell`: a terminal's bell counts, not only a program that asks for a notification
    /// itself.
    pub notify_when_a_program_rings_the_bell: bool,
    /// `while_cipo_is_focused`: also while Cipó's window has the keyboard, for a node other than the one open in
    /// Focus.
    pub notify_while_cipo_is_focused: bool,
}

impl Default for DesktopNotificationSettings {
    fn default() -> Self {
        Self {
            show_desktop_notifications: true,
            notify_when_a_program_rings_the_bell: true,
            notify_while_cipo_is_focused: false,
        }
    }
}

/// One setting, by its name in `config.lua`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopNotificationSetting {
    ShowDesktopNotifications,
    NotifyWhenAProgramRingsTheBell,
    NotifyWhileCipoIsFocused,
}

impl DesktopNotificationSetting {
    pub const ALL: &[Self] = &[
        Self::ShowDesktopNotifications,
        Self::NotifyWhenAProgramRingsTheBell,
        Self::NotifyWhileCipoIsFocused,
    ];

    /// Its name after `cipo.notifications.`.
    pub fn config_name(self) -> &'static str {
        match self {
            Self::ShowDesktopNotifications => "enabled",
            Self::NotifyWhenAProgramRingsTheBell => "when_a_program_rings_the_bell",
            Self::NotifyWhileCipoIsFocused => "while_cipo_is_focused",
        }
    }

    /// For the default config, after the name.
    pub fn what_it_does(self) -> &'static str {
        match self {
            Self::ShowDesktopNotifications => {
                "Show a desktop notification when a program in a node asks for you"
            }
            Self::NotifyWhenAProgramRingsTheBell => {
                "A terminal's bell counts too, not only a program that asks for a notification itself"
            }
            Self::NotifyWhileCipoIsFocused => {
                "Also while Cipó has the keyboard, for nodes other than the one open in Focus"
            }
        }
    }

    pub fn from_config_name(name: &str) -> Result<Self, DesktopNotificationSettingMistake> {
        Self::ALL
            .iter()
            .copied()
            .find(|setting| setting.config_name() == name)
            .ok_or_else(|| DesktopNotificationSettingMistake::UnknownSetting(name.to_owned()))
    }
}

impl DesktopNotificationSettings {
    pub fn get(&self, setting: DesktopNotificationSetting) -> bool {
        match setting {
            DesktopNotificationSetting::ShowDesktopNotifications => self.show_desktop_notifications,
            DesktopNotificationSetting::NotifyWhenAProgramRingsTheBell => {
                self.notify_when_a_program_rings_the_bell
            }
            DesktopNotificationSetting::NotifyWhileCipoIsFocused => {
                self.notify_while_cipo_is_focused
            }
        }
    }

    pub fn set(&mut self, setting: DesktopNotificationSetting, value: bool) {
        let field = match setting {
            DesktopNotificationSetting::ShowDesktopNotifications => {
                &mut self.show_desktop_notifications
            }
            DesktopNotificationSetting::NotifyWhenAProgramRingsTheBell => {
                &mut self.notify_when_a_program_rings_the_bell
            }
            DesktopNotificationSetting::NotifyWhileCipoIsFocused => {
                &mut self.notify_while_cipo_is_focused
            }
        };
        *field = value;
    }

    /// Sets one by its name in `config.lua`.
    pub fn set_by_name(
        &mut self,
        name: &str,
        value: bool,
    ) -> Result<(), DesktopNotificationSettingMistake> {
        let setting = DesktopNotificationSetting::from_config_name(name)?;
        self.set(setting, value);
        Ok(())
    }
}

/// What's wrong with a line of `cipo.notifications` in `config.lua`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DesktopNotificationSettingMistake {
    UnknownSetting(String),
}

impl fmt::Display for DesktopNotificationSettingMistake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownSetting(name) => {
                let known: Vec<_> = DesktopNotificationSetting::ALL
                    .iter()
                    .map(|setting| setting.config_name())
                    .collect();
                write!(
                    f,
                    "cipo.notifications has no setting \"{name}\". It has {}",
                    known.join(", ")
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn by_default_notifications_show_while_cipo_is_in_the_background() {
        let settings = DesktopNotificationSettings::default();
        assert!(settings.show_desktop_notifications);
        assert!(settings.notify_when_a_program_rings_the_bell);
        assert!(!settings.notify_while_cipo_is_focused);
    }

    #[test]
    fn a_setting_is_set_by_its_name_in_the_config() {
        let mut settings = DesktopNotificationSettings::default();
        settings.set_by_name("enabled", false).unwrap();
        settings
            .set_by_name("when_a_program_rings_the_bell", false)
            .unwrap();
        assert_eq!(
            settings,
            DesktopNotificationSettings {
                show_desktop_notifications: false,
                notify_when_a_program_rings_the_bell: false,
                notify_while_cipo_is_focused: false,
            }
        );
        for &setting in DesktopNotificationSetting::ALL {
            let name = setting.config_name();
            assert_eq!(
                DesktopNotificationSetting::from_config_name(name),
                Ok(setting)
            );
        }
    }

    #[test]
    fn an_unknown_name_lists_the_known_ones() {
        let mistake = DesktopNotificationSettings::default()
            .set_by_name("enabeld", false)
            .unwrap_err();
        assert_eq!(
            mistake.to_string(),
            "cipo.notifications has no setting \"enabeld\". It has enabled, \
             when_a_program_rings_the_bell, while_cipo_is_focused"
        );
    }
}
