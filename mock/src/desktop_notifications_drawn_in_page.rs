//! A browser has no desktop for Cipó's notifications, so the page draws them itself, at the top right of the frame,
//! where most desktops show theirs. A click on one opens its node, and its ✕ closes it, as on a desktop.
//!
//! The page's `cipoDesktopNotifications` (in `web/index.html`) draws them. Rust gives the page three functions
//! back: `cipoDesktopNotificationClicked(node)`, `cipoDesktopNotificationClosed(node)`, and `cipoMockWindowLeft()`,
//! which the page calls when it loses the keyboard, so that a made-up program asks for the user a moment later.

use crate::rex::Rex;
use app::{App, DesktopNotification, DesktopNotifier};
use std::{cell::RefCell, rc::Rc};

thread_local! {
    /// The example's made-up programs, which ask for the user when the page is left.
    static EXAMPLE_PROGRAMS: RefCell<Option<Rex>> = const { RefCell::new(None) };
}

/// Shows the window's notifications in the page, and has the example's programs ask for the user whenever the page
/// is left.
pub fn draw_desktop_notifications_in_page(app: &App, example: Rex) {
    app.show_desktop_notifications_with(
        Rc::new(NotificationsDrawnInPage),
        cipo_keybinds::DesktopNotificationSettings::default(),
    );
    EXAMPLE_PROGRAMS.with(|programs| *programs.borrow_mut() = Some(example));
    #[cfg(target_arch = "wasm32")]
    page::answer_the_page();
}

/// The page lost the keyboard: a moment later, the next of the example's programs in `script::attention_requests`
/// asks for the user. `shot` calls it too, to draw what the window shows then.
pub fn have_the_next_program_ask_for_you_soon() {
    EXAMPLE_PROGRAMS.with(|programs| {
        if let Some(programs) = &*programs.borrow() {
            programs.window_left();
        }
    });
}

struct NotificationsDrawnInPage;

impl DesktopNotifier for NotificationsDrawnInPage {
    fn show(&self, notification: &DesktopNotification) {
        #[cfg(target_arch = "wasm32")]
        page::show(notification);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = notification;
    }

    fn withdraw(&self, node: &str) {
        #[cfg(target_arch = "wasm32")]
        page::withdraw(node);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = node;
    }

    fn withdraw_all(&self) {
        #[cfg(target_arch = "wasm32")]
        page::withdraw_all();
    }
}

#[cfg(target_arch = "wasm32")]
mod page {
    use app::{DesktopNotification, Message};
    use wasm_bindgen::{JsValue, closure::Closure, prelude::wasm_bindgen};

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(catch, js_namespace = cipoDesktopNotifications, js_name = show)]
        fn show_in_page(
            node: &str,
            summary: &str,
            body: &str,
            project: &str,
        ) -> Result<(), JsValue>;
        #[wasm_bindgen(catch, js_namespace = cipoDesktopNotifications, js_name = withdraw)]
        fn withdraw_in_page(node: &str) -> Result<(), JsValue>;
        #[wasm_bindgen(catch, js_namespace = cipoDesktopNotifications, js_name = withdrawAll)]
        fn withdraw_all_in_page() -> Result<(), JsValue>;
    }

    /// A page without `cipoDesktopNotifications`, such as an older copy of `index.html`, shows none.
    pub(super) fn show(notification: &DesktopNotification) {
        let DesktopNotification {
            node,
            summary,
            body,
            project,
        } = notification;
        let _ = show_in_page(node, summary, body, project);
    }

    pub(super) fn withdraw(node: &str) {
        let _ = withdraw_in_page(node);
    }

    pub(super) fn withdraw_all() {
        let _ = withdraw_all_in_page();
    }

    pub(super) fn answer_the_page() {
        let send_about_node = |message: fn(String) -> Message| {
            move |node: String| {
                if let Some(app) = app::current_app() {
                    app.send(message(node));
                }
            }
        };
        give_the_page(
            "cipoDesktopNotificationClicked",
            Closure::<dyn Fn(String)>::new(send_about_node(Message::DesktopNotificationClicked))
                .into_js_value(),
        );
        give_the_page(
            "cipoDesktopNotificationClosed",
            Closure::<dyn Fn(String)>::new(send_about_node(Message::DesktopNotificationClosed))
                .into_js_value(),
        );
        give_the_page(
            "cipoMockWindowLeft",
            Closure::<dyn Fn()>::new(super::have_the_next_program_ask_for_you_soon).into_js_value(),
        );
    }

    /// A function that the page can call, for as long as it's open: `into_js_value` never frees its closure.
    fn give_the_page(name: &str, function: JsValue) {
        let _ = js_sys::Reflect::set(&js_sys::global(), &name.into(), &function);
    }
}
