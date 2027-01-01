//! Desktop notifications on Linux, through the notification server that every desktop runs on the session bus:
//! `org.freedesktop.Notifications`, as the Desktop Notifications Specification describes it. GNOME, KDE, Sway's
//! mako, dunst and the others all answer there.
//!
//! One thread talks to the server, because its calls block, and another waits for what the user does: a click on a
//! notification (`ActionInvoked`) or its closing (`NotificationClosed`). Both go back to the window as
//! [`NewsFromNotificationServer`]. The server numbers notifications; this keeps the number of each node's, so that a
//! newer one takes its place and `withdraw` can close it.

use super::{DesktopNotification, DesktopNotifier};
use anyhow::{Context, Result};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};
use zbus::{
    blocking::{Connection, Proxy},
    zvariant::Value,
};

const SERVER_NAME: &str = "org.freedesktop.Notifications";
const SERVER_PATH: &str = "/org/freedesktop/Notifications";
const SERVER_INTERFACE: &str = "org.freedesktop.Notifications";
/// The action that a click on the notification itself invokes.
const CLICK_ON_THE_NOTIFICATION: &str = "default";
/// How long closing the window waits for the server to take the notifications away.
const WITHDRAW_ALL_WAITS_AT_MOST: Duration = Duration::from_millis(500);

/// What the user did with a notification, or why none can be shown.
pub(crate) enum NewsFromNotificationServer {
    Clicked { node: String },
    Closed { node: String },
    CantBeShown { reason: String },
}

/// The notifications of one window. Dropping it takes them all away.
pub(crate) struct FreedesktopNotifications {
    requests: mpsc::Sender<RequestToNotificationServer>,
}

enum RequestToNotificationServer {
    Show(DesktopNotification),
    Withdraw(String),
    /// Answers once they're gone.
    WithdrawAll(mpsc::Sender<()>),
}

/// The server's number for each node's notification.
type NotificationIdsByNode = Arc<Mutex<BTreeMap<String, u32>>>;

impl FreedesktopNotifications {
    /// Connects on a thread of its own, so that a slow or missing server never holds up the window.
    pub(crate) fn start(news: impl Fn(NewsFromNotificationServer) + Send + Sync + 'static) -> Self {
        let (requests, asked) = mpsc::channel();
        let news: Arc<dyn Fn(NewsFromNotificationServer) + Send + Sync> = Arc::new(news);
        let started = std::thread::Builder::new()
            .name("desktop-notifications".into())
            .spawn(move || serve(&asked, &news));
        if let Err(error) = started {
            eprintln!("Desktop notifications can't start: {error}");
        }
        Self { requests }
    }

    fn ask(&self, request: RequestToNotificationServer) {
        // Fails only once the thread has stopped, when no notification can be shown anyway.
        let _ = self.requests.send(request);
    }
}

impl DesktopNotifier for FreedesktopNotifications {
    fn show(&self, notification: &DesktopNotification) {
        self.ask(RequestToNotificationServer::Show(notification.clone()));
    }

    fn withdraw(&self, node: &str) {
        self.ask(RequestToNotificationServer::Withdraw(node.to_owned()));
    }

    fn withdraw_all(&self) {
        let (done, gone) = mpsc::channel();
        self.ask(RequestToNotificationServer::WithdrawAll(done));
        let _ = gone.recv_timeout(WITHDRAW_ALL_WAITS_AT_MOST);
    }
}

impl Drop for FreedesktopNotifications {
    /// A notification that outlives its window would open nothing when clicked.
    fn drop(&mut self) {
        self.withdraw_all();
    }
}

/// Until the window is gone. Without a server, it tells why once and then only keeps up with the window.
fn serve(
    asked: &mpsc::Receiver<RequestToNotificationServer>,
    news: &Arc<dyn Fn(NewsFromNotificationServer) + Send + Sync>,
) {
    let ids = NotificationIdsByNode::default();
    let server = match NotificationServer::connect() {
        Ok(server) => server,
        Err(error) => {
            let reason = format!("{error:#}");
            news(NewsFromNotificationServer::CantBeShown { reason });
            return answer_without_a_server(asked);
        }
    };
    let listening = server.listen(ids.clone(), news.clone());
    if let Err(error) = listening {
        eprintln!("Clicks on desktop notifications won't reach Cipó: {error:#}");
    }
    for request in asked {
        let done = carry_out(&server, &ids, request);
        if let Err(error) = done {
            let reason = format!("{error:#}");
            news(NewsFromNotificationServer::CantBeShown { reason });
        }
    }
}

fn answer_without_a_server(asked: &mpsc::Receiver<RequestToNotificationServer>) {
    for request in asked {
        if let RequestToNotificationServer::WithdrawAll(done) = request {
            let _ = done.send(());
        }
    }
}

fn carry_out(
    server: &NotificationServer,
    ids: &NotificationIdsByNode,
    request: RequestToNotificationServer,
) -> Result<()> {
    match request {
        RequestToNotificationServer::Show(notification) => {
            let shown_before = ids.lock().unwrap().get(&notification.node).copied();
            let id = server.notify(&notification, shown_before)?;
            ids.lock().unwrap().insert(notification.node, id);
        }
        RequestToNotificationServer::Withdraw(node) => {
            let id = ids.lock().unwrap().remove(&node);
            if let Some(id) = id {
                server.close(id)?;
            }
        }
        RequestToNotificationServer::WithdrawAll(done) => {
            let all = std::mem::take(&mut *ids.lock().unwrap());
            let closed = all.into_values().try_for_each(|id| server.close(id));
            let _ = done.send(());
            closed?;
        }
    }
    Ok(())
}

/// The server on the session bus.
struct NotificationServer {
    proxy: Proxy<'static>,
    /// Whether it reads `<b>` and `&amp;` in a body. Without it, the body is shown as it's sent.
    reads_markup_in_bodies: bool,
}

impl NotificationServer {
    fn connect() -> Result<Self> {
        let bus = Connection::session().context("there's no session bus")?;
        let proxy = Proxy::new(&bus, SERVER_NAME, SERVER_PATH, SERVER_INTERFACE)?;
        // Asking starts a server that D-Bus starts on demand, before anything waits for its signals.
        let capabilities: Vec<String> = proxy
            .call("GetCapabilities", &())
            .with_context(|| format!("no notification server answers as {SERVER_NAME}"))?;
        let reads_markup_in_bodies = capabilities.iter().any(|c| c == "body-markup");
        Ok(Self {
            proxy,
            reads_markup_in_bodies,
        })
    }

    /// Shows it in place of the one numbered `replaces`, if that's still there, and gives its number.
    fn notify(&self, notification: &DesktopNotification, replaces: Option<u32>) -> Result<u32> {
        let app_name = format!("Cipó · {}", notification.project);
        let body = match self.reads_markup_in_bodies {
            true => escaped_for_markup(&notification.body),
            false => notification.body.clone(),
        };
        let actions = [CLICK_ON_THE_NOTIFICATION, "Open in Cipó"];
        // Normal urgency: it waits for the user, but nothing is on fire.
        let hints: HashMap<&str, Value<'_>> = HashMap::from([("urgency", Value::U8(1))]);
        // The server decides how long it stays.
        let lasts_as_the_server_decides = -1_i32;
        let asked = (
            app_name.as_str(),
            replaces.unwrap_or(0),
            "",
            notification.summary.as_str(),
            body.as_str(),
            &actions[..],
            hints,
            lasts_as_the_server_decides,
        );
        let id = self.proxy.call("Notify", &asked)?;
        Ok(id)
    }

    fn close(&self, id: u32) -> Result<()> {
        self.proxy.call::<_, _, ()>("CloseNotification", &(id,))?;
        Ok(())
    }

    /// Waits on a thread of its own for clicks and closings, and tells them by node.
    fn listen(
        &self,
        ids: NotificationIdsByNode,
        news: Arc<dyn Fn(NewsFromNotificationServer) + Send + Sync>,
    ) -> Result<()> {
        let signals = self.proxy.receive_all_signals()?;
        std::thread::Builder::new()
            .name("desktop-notification-clicks".into())
            .spawn(move || {
                for signal in signals {
                    if let Some(told) = news_in_signal(&signal, &ids) {
                        news(told);
                    }
                }
            })?;
        Ok(())
    }
}

/// A click or a closing of one of this window's notifications.
fn news_in_signal(
    signal: &zbus::Message,
    ids: &NotificationIdsByNode,
) -> Option<NewsFromNotificationServer> {
    let header = signal.header();
    let node_numbered = |id: u32| {
        let ids = ids.lock().unwrap();
        let node = ids.iter().find(|(_, shown)| **shown == id);
        node.map(|(node, _)| node.clone())
    };
    match header.member()?.as_str() {
        "ActionInvoked" => {
            let (id, _action): (u32, String) = signal.body().deserialize().ok()?;
            let node = node_numbered(id)?;
            Some(NewsFromNotificationServer::Clicked { node })
        }
        "NotificationClosed" => {
            let (id, _reason): (u32, u32) = signal.body().deserialize().ok()?;
            let node = node_numbered(id)?;
            ids.lock().unwrap().remove(&node);
            Some(NewsFromNotificationServer::Closed { node })
        }
        _ => None,
    }
}

/// `&`, `<` and `>` as the markup that some servers read in a body.
fn escaped_for_markup(body: &str) -> String {
    body.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_with_markup_characters_shows_them_as_they_are() {
        assert_eq!(
            escaped_for_markup("Run `a < b && c`?"),
            "Run `a &lt; b &amp;&amp; c`?"
        );
    }
}
