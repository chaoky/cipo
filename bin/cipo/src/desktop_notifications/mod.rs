//! Desktop notifications for when a program in a node asks for the user: Claude Code waiting for an answer, or a
//! terminal's bell. Rex tells of both, and `programs` passes them on as `ConnectionNews::ProgramAskedForAttention`.
//!
//! The rules are here and pure: whether to show one, what it says, and when it's taken back. `update` runs them, and
//! a [`DesktopNotifier`] shows what they decide: `freedesktop` on Linux, or a stand-in such as the browser mock's. A
//! click on a notification opens its node in Focus and brings the window to the front.
//!
//! - **Only when the user can't see it.** While the window has the keyboard, the bar's counter already says who
//!   needs them, so nothing shows, unless `config.lua` says `while_cipo_is_focused`. Even then, never for the node
//!   that's open in Focus.
//! - **One per node.** A newer one takes the place of the last, so an agent that asks three times leaves one.
//! - **The program's words win.** A bell doesn't replace a notification that the program wrote itself.
//! - **Taken back once seen.** Opening the node in Focus, with the window focused, takes its notification away,
//!   and so does deleting or archiving the node.

#[cfg(feature = "native")]
mod freedesktop;

#[cfg(feature = "native")]
pub(crate) use freedesktop::{FreedesktopNotifications, NewsFromNotificationServer};

use crate::{model::Model, programs::ProgramActivity, update::Effect};
use cipo_core::Kind;
use cipo_keybinds::DesktopNotificationSettings;
use std::collections::BTreeMap;

/// What a program in a node's terminal did to ask for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttentionRequestFromProgram {
    /// It rang the terminal's bell.
    RangTheBell,
    /// It asked for a desktop notification itself, with OSC 9 or OSC 777. OSC 9 has no title.
    AskedForDesktopNotification { title: String, body: String },
}

/// One notification on the desktop, about a node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopNotification {
    pub node: String,
    /// The node's title.
    pub summary: String,
    /// What the program said, or what it's waiting for.
    pub body: String,
    /// The project's name, for the line that says where a notification comes from.
    pub project: String,
}

/// Shows desktop notifications and takes them back. What the user does with one comes back as a message:
/// `Message::DesktopNotificationClicked` or `Message::DesktopNotificationClosed`.
pub trait DesktopNotifier {
    /// Shows it, in place of the node's last one if that's still there.
    fn show(&self, notification: &DesktopNotification);
    /// Takes the node's notification away, if it has one.
    fn withdraw(&self, node: &str);
    /// Takes every notification away, as when the window opens another project.
    fn withdraw_all(&self);
}

/// Shows nothing, for tests and for a window without a desktop.
pub(crate) struct NoDesktopNotifications;

impl DesktopNotifier for NoDesktopNotifications {
    fn show(&self, _: &DesktopNotification) {}
    fn withdraw(&self, _: &str) {}
    fn withdraw_all(&self) {}
}

/// What the window knows about the desktop notifications of its project.
pub(crate) struct DesktopNotificationsOfProject {
    pub settings: DesktopNotificationSettings,
    /// Whether the window has the keyboard, as the desktop last said. Until it says, the window counts as focused,
    /// so that nothing shows while the user may be looking.
    pub window_is_focused: bool,
    /// Those on the desktop now, by node.
    pub showing: BTreeMap<String, ShowingNotification>,
    /// Told once, when the desktop has no way to show them.
    pub told_that_they_cant_be_shown: bool,
}

impl Default for DesktopNotificationsOfProject {
    fn default() -> Self {
        Self {
            settings: DesktopNotificationSettings::default(),
            window_is_focused: true,
            showing: BTreeMap::new(),
            told_that_they_cant_be_shown: false,
        }
    }
}

impl DesktopNotificationsOfProject {
    /// For the project that the window opens in this one's place: the same settings and focus, and none showing,
    /// since the window takes this one's away.
    pub(crate) fn carried_to_next_project(&self) -> Self {
        Self {
            settings: self.settings,
            window_is_focused: self.window_is_focused,
            showing: BTreeMap::new(),
            told_that_they_cant_be_shown: self.told_that_they_cant_be_shown,
        }
    }
}

/// A notification on the desktop, and what asked for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShowingNotification {
    pub asked_by: WhatAskedForTheNotification,
    pub notification: DesktopNotification,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WhatAskedForTheNotification {
    Bell,
    /// The program, with its own words.
    Program,
}

/// Shows a notification for the node, if the user can't see that it asks for them.
pub(crate) fn program_asked_for_attention(
    model: &mut Model,
    node: &str,
    request: &AttentionRequestFromProgram,
) -> Vec<Effect> {
    if !should_notify(model, node, request) {
        return vec![];
    }
    let Some(notification) = notification_for(model, node, request) else {
        return vec![];
    };
    let showing = ShowingNotification {
        asked_by: what_asked(request),
        notification: notification.clone(),
    };
    let notifications = &mut model.desktop_notifications;
    if notifications.showing.get(node) == Some(&showing) {
        return vec![];
    }
    notifications.showing.insert(node.to_owned(), showing);
    vec![Effect::ShowDesktopNotification(notification)]
}

/// The notifications that the user doesn't need any more, because they see the node now or it's gone. Runs after
/// every message.
pub(crate) fn withdraw_those_no_longer_needed(model: &mut Model) -> Vec<Effect> {
    let no_longer_needed: Vec<String> = model
        .desktop_notifications
        .showing
        .keys()
        .filter(|node| user_sees(model, node) || !is_shown_in_window(model, node))
        .cloned()
        .collect();
    no_longer_needed
        .into_iter()
        .map(|node| {
            model.desktop_notifications.showing.remove(&node);
            Effect::WithdrawDesktopNotification(node)
        })
        .collect()
}

/// The desktop went away from the notification, or it was clicked. Whether its node is still there to open.
pub(crate) fn notification_is_gone(model: &mut Model, node: &str) -> bool {
    model.desktop_notifications.showing.remove(node);
    is_shown_in_window(model, node)
}

/// The window got the keyboard, or lost it to another.
pub(crate) fn window_focus_changed(model: &mut Model, focused: bool) {
    model.desktop_notifications.window_is_focused = focused;
}

/// The desktop has no way to show them, for this reason. Told once, with how to stop trying.
pub(crate) fn cant_be_shown(model: &mut Model, reason: &str) {
    let notifications = &mut model.desktop_notifications;
    if std::mem::replace(&mut notifications.told_that_they_cant_be_shown, true) {
        return;
    }
    notifications.showing.clear();
    model.problems.refused = Some(format!(
        "Desktop notifications can't be shown: {reason}. \
         To stop trying, put cipo.notifications.enabled = false in config.lua."
    ));
}

fn should_notify(model: &Model, node: &str, request: &AttentionRequestFromProgram) -> bool {
    let settings = &model.desktop_notifications.settings;
    let is_bell = *request == AttentionRequestFromProgram::RangTheBell;
    let bell_may_notify = !is_bell || settings.notify_when_a_program_rings_the_bell;
    let window_may_notify =
        !model.desktop_notifications.window_is_focused || settings.notify_while_cipo_is_focused;
    settings.show_desktop_notifications
        && bell_may_notify
        && window_may_notify
        && is_shown_in_window(model, node)
        && !user_sees(model, node)
        && !(is_bell && shows_the_programs_own_words(model, node))
}

/// The window has the keyboard, with the node open in Focus.
fn user_sees(model: &Model, node: &str) -> bool {
    model.desktop_notifications.window_is_focused
        && model.focus
        && model.selected.as_deref() == Some(node)
}

/// A node that's archived or deleted has nothing to open.
fn is_shown_in_window(model: &Model, node: &str) -> bool {
    model
        .project
        .node(node)
        .is_some_and(|node| !model.is_archived(node))
}

fn shows_the_programs_own_words(model: &Model, node: &str) -> bool {
    let showing = model.desktop_notifications.showing.get(node);
    showing.is_some_and(|showing| showing.asked_by == WhatAskedForTheNotification::Program)
}

fn what_asked(request: &AttentionRequestFromProgram) -> WhatAskedForTheNotification {
    match request {
        AttentionRequestFromProgram::RangTheBell => WhatAskedForTheNotification::Bell,
        AttentionRequestFromProgram::AskedForDesktopNotification { .. } => {
            WhatAskedForTheNotification::Program
        }
    }
}

fn notification_for(
    model: &Model,
    node: &str,
    request: &AttentionRequestFromProgram,
) -> Option<DesktopNotification> {
    let found = model.project.node(node)?;
    Some(DesktopNotification {
        node: node.to_owned(),
        summary: found.title.clone(),
        body: body_for(model, found, request),
        project: model.project.name(),
    })
}

/// The program's own words. Without any, what it's waiting for, if Rex has said.
fn body_for(
    model: &Model,
    node: &cipo_core::Node,
    request: &AttentionRequestFromProgram,
) -> String {
    let own_words = match request {
        AttentionRequestFromProgram::AskedForDesktopNotification { title, body } => [body, title]
            .into_iter()
            .find(|said| !said.trim().is_empty()),
        AttentionRequestFromProgram::RangTheBell => None,
    };
    if let Some(said) = own_words {
        return said.trim().to_owned();
    }
    match model.doing(node) {
        Some(ProgramActivity::NeedsYou(question)) if !question.trim().is_empty() => {
            question.trim().to_owned()
        }
        _ if node.kind == Kind::Agent => "Waiting for you.".into(),
        _ => "Rang the bell.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::{
        Message,
        tests::{sample, says},
        update,
    };

    fn asked(body: &str) -> AttentionRequestFromProgram {
        AttentionRequestFromProgram::AskedForDesktopNotification {
            title: "Claude Code".into(),
            body: body.into(),
        }
    }

    fn news(node: &str, request: AttentionRequestFromProgram) -> Message {
        Message::News(crate::programs::ConnectionNews::ProgramAskedForAttention {
            node: node.into(),
            request,
        })
    }

    /// The example, with the window behind another one.
    fn in_the_background() -> Model {
        let mut model = sample();
        update(&mut model, Message::WindowFocusChanged(false));
        model
    }

    fn shown(effects: &[Effect]) -> Vec<&DesktopNotification> {
        let shown = effects.iter().filter_map(|effect| match effect {
            Effect::ShowDesktopNotification(notification) => Some(notification),
            _ => None,
        });
        shown.collect()
    }

    fn withdrawn(effects: &[Effect]) -> Vec<&str> {
        let withdrawn = effects.iter().filter_map(|effect| match effect {
            Effect::WithdrawDesktopNotification(node) => Some(node.as_str()),
            _ => None,
        });
        withdrawn.collect()
    }

    #[test]
    fn a_program_that_asks_gets_a_notification_with_its_own_words_under_the_node_title() {
        let mut model = in_the_background();
        let effects = update(
            &mut model,
            news("pay", asked("Claude needs your permission to use Bash")),
        );
        assert_eq!(
            shown(&effects),
            [&DesktopNotification {
                node: "pay".into(),
                summary: "Checkout".into(),
                body: "Claude needs your permission to use Bash".into(),
                project: "bike-shop".into(),
            }]
        );
    }

    #[test]
    fn nothing_shows_while_the_window_has_the_keyboard() {
        let mut model = sample();
        let effects = update(&mut model, news("pay", asked("Waiting")));
        assert!(shown(&effects).is_empty());
        update(&mut model, Message::WindowFocusChanged(false));
        let effects = update(&mut model, news("pay", asked("Waiting")));
        assert_eq!(shown(&effects).len(), 1);
    }

    #[test]
    fn while_focused_if_the_config_says_so_but_never_for_the_node_open_in_focus() {
        let mut model = sample();
        model
            .desktop_notifications
            .settings
            .notify_while_cipo_is_focused = true;
        update(&mut model, Message::Open("pay".into()));
        assert!(shown(&update(&mut model, news("pay", asked("Waiting")))).is_empty());
        assert_eq!(
            shown(&update(&mut model, news("card", asked("Waiting")))).len(),
            1
        );
    }

    #[test]
    fn the_node_open_in_focus_gets_one_while_the_window_is_behind_another() {
        let mut model = sample();
        update(&mut model, Message::Open("pay".into()));
        update(&mut model, Message::WindowFocusChanged(false));
        assert_eq!(
            shown(&update(&mut model, news("pay", asked("Waiting")))).len(),
            1
        );
    }

    #[test]
    fn a_bell_says_what_the_agent_waits_for_or_that_a_terminal_rang() {
        let mut model = in_the_background();
        update(
            &mut model,
            says([("card", ProgramActivity::NeedsYou("Stripe or Adyen?".into()))]),
        );
        let bell = AttentionRequestFromProgram::RangTheBell;
        let card = update(&mut model, news("card", bell.clone()));
        assert_eq!(shown(&card)[0].body, "Stripe or Adyen?");
        let agent = update(&mut model, news("mail", bell.clone()));
        assert_eq!(shown(&agent)[0].body, "Waiting for you.");
        let terminal = update(&mut model, news("feed", bell));
        assert_eq!(shown(&terminal)[0].body, "Rang the bell.");
        assert_eq!(shown(&terminal)[0].summary, "Supplier feed log");
    }

    #[test]
    fn a_bell_doesnt_replace_the_programs_own_words_but_new_words_do() {
        let mut model = in_the_background();
        update(
            &mut model,
            news("pay", asked("Claude needs your permission to use Bash")),
        );
        let bell = update(
            &mut model,
            news("pay", AttentionRequestFromProgram::RangTheBell),
        );
        assert!(shown(&bell).is_empty());
        let newer = update(
            &mut model,
            news("pay", asked("Claude is waiting for your input")),
        );
        assert_eq!(shown(&newer)[0].body, "Claude is waiting for your input");
        let same_again = update(
            &mut model,
            news("pay", asked("Claude is waiting for your input")),
        );
        assert!(shown(&same_again).is_empty());
    }

    #[test]
    fn an_empty_body_falls_back_to_the_title() {
        let mut model = in_the_background();
        let request = AttentionRequestFromProgram::AskedForDesktopNotification {
            title: "Build finished".into(),
            body: " ".into(),
        };
        assert_eq!(
            shown(&update(&mut model, news("dev", request)))[0].body,
            "Build finished"
        );
    }

    #[test]
    fn the_config_can_turn_them_off_or_leave_out_bells() {
        let mut model = in_the_background();
        model
            .desktop_notifications
            .settings
            .notify_when_a_program_rings_the_bell = false;
        let bell = update(
            &mut model,
            news("feed", AttentionRequestFromProgram::RangTheBell),
        );
        assert!(shown(&bell).is_empty());
        assert_eq!(
            shown(&update(&mut model, news("feed", asked("Done")))).len(),
            1
        );
        model
            .desktop_notifications
            .settings
            .show_desktop_notifications = false;
        assert!(shown(&update(&mut model, news("pay", asked("Waiting")))).is_empty());
    }

    #[test]
    fn opening_the_node_in_the_focused_window_takes_its_notification_back() {
        let mut model = in_the_background();
        update(&mut model, news("pay", asked("Waiting")));
        update(&mut model, news("card", asked("Waiting")));
        let back = update(&mut model, Message::WindowFocusChanged(true));
        assert!(withdrawn(&back).is_empty());
        let opened = update(&mut model, Message::Open("pay".into()));
        assert_eq!(withdrawn(&opened), ["pay"]);
        assert!(model.desktop_notifications.showing.contains_key("card"));
    }

    #[test]
    fn a_click_opens_the_node_in_focus_and_brings_the_window_forward() {
        let mut model = in_the_background();
        update(&mut model, news("pay", asked("Waiting")));
        let effects = update(
            &mut model,
            Message::DesktopNotificationClicked("pay".into()),
        );
        assert!(matches!(effects.first(), Some(Effect::BringWindowToFront)));
        assert_eq!(model.selected.as_deref(), Some("pay"));
        assert!(model.focus);
        assert!(model.desktop_notifications.showing.is_empty());
    }

    #[test]
    fn a_click_on_a_deleted_nodes_notification_only_brings_the_window_forward() {
        let mut model = in_the_background();
        let effects = update(
            &mut model,
            Message::DesktopNotificationClicked("gone".into()),
        );
        assert!(matches!(effects[..], [Effect::BringWindowToFront]));
        assert_eq!(model.selected, None);
    }

    #[test]
    fn a_notification_the_user_closed_can_come_again() {
        let mut model = in_the_background();
        update(&mut model, news("pay", asked("Waiting")));
        update(&mut model, Message::DesktopNotificationClosed("pay".into()));
        assert_eq!(
            shown(&update(&mut model, news("pay", asked("Waiting")))).len(),
            1
        );
    }

    #[test]
    fn unknown_or_archived_nodes_get_none() {
        let mut model = in_the_background();
        assert!(shown(&update(&mut model, news("nobody", asked("Hi")))).is_empty());
    }

    #[test]
    fn a_desktop_without_notifications_is_told_once() {
        let mut model = in_the_background();
        let reason = "org.freedesktop.Notifications isn't running";
        update(
            &mut model,
            Message::DesktopNotificationsCantBeShown(reason.into()),
        );
        let told = model.problems.refused.take().unwrap();
        assert!(told.starts_with("Desktop notifications can't be shown: org.freedesktop"));
        assert!(told.ends_with("put cipo.notifications.enabled = false in config.lua."));
        update(
            &mut model,
            Message::DesktopNotificationsCantBeShown(reason.into()),
        );
        assert_eq!(model.problems.refused, None);
    }
}
