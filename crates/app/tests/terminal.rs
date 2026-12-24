//! From a key in the window, through a real Rex server, to pixels on the screen and back again after
//! the connection drops.

use app::{App, Config, Message, ui::Teia};
use i_slint_backend_testing::{ElementHandle, init_integration_test_with_system_time};
use rex::{
    Block, Client,
    testing::{Server, text_when},
};
use slint::{
    ComponentHandle, Model, SharedString,
    platform::{Key, WindowEvent},
};
use std::{fs, rc::Rc, time::Duration};
use teia_core::Local;

async fn sleep(milliseconds: u64) {
    let (done, wait) = tokio::sync::oneshot::channel();
    slint::Timer::single_shot(Duration::from_millis(milliseconds), move || {
        let _ = done.send(());
    });
    let _ = wait.await;
}

async fn until(app: &App, what: &str, test: impl Fn() -> bool) {
    for _ in 0..200 {
        // Nothing is drawn here, and that's what would otherwise build newly shown parts.
        let _ = ElementHandle::find_by_accessible_label(app.window(), "").count();
        if test() {
            return;
        }
        sleep(50).await;
    }
    panic!("never happened: {what}");
}

fn type_text(app: &App, text: &str) {
    for c in text.chars() {
        let text = SharedString::from(c.to_string());
        let window = app.window().window();
        window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window.dispatch_event(WindowEvent::KeyReleased { text });
    }
}

/// The rows as raw pixels.
fn pixels(app: &App) -> Vec<Vec<u8>> {
    let rows = app.window().global::<Teia>().get_screen();
    rows.iter()
        .map(|row| {
            row.to_rgba8()
                .map(|p| p.as_bytes().to_vec())
                .unwrap_or_default()
        })
        .collect()
}

#[test]
fn a_shell_in_the_window() {
    init_integration_test_with_system_time();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let server = runtime.block_on(Server::start()).unwrap();
    let relay = {
        let _inside = runtime.enter();
        server.relay().unwrap()
    };
    let folder = tempfile::tempdir().unwrap();
    fs::create_dir_all(folder.path().join(".teia/nodes")).unwrap();
    for (id, rest) in [
        ("root", "kind = \"note\"\ntitle = \"Shop\"\n+++\n"),
        ("dev", "kind = \"terminal\"\ntitle = \"Dev\"\n+++\n"),
    ] {
        let text = format!("+++\n{rest}");
        fs::write(folder.path().join(format!(".teia/nodes/{id}.md")), text).unwrap();
    }
    let mut config = Config::new(folder.path().into()).unwrap();
    config.socket = relay.path.clone();
    config.stand_in = Some(vec!["/bin/sh".into()]);
    config.teia = env!("CARGO_BIN_EXE_teia").into();

    let app = App::new(config).unwrap();
    app.window().show().unwrap();
    let socket = server.socket();
    let test = {
        let app = app.clone();
        let folder = folder.path().to_owned();
        let handle = runtime.handle().clone();
        async move {
            // Asks Rex directly, over a connection of its own.
            let shows = async |expected: &'static str| {
                let local = Local::load(&folder).unwrap();
                let terminal = local.nodes["dev"].terminal.clone().unwrap();
                let (session, id) = (terminal.session, terminal.block);
                let socket = socket.clone();
                handle
                    .spawn(async move {
                        let (client, _events) = Client::connect(&socket).await?;
                        client.open_session("teia").await?;
                        text_when(&client, &Block { session, id }, |t| t.contains(expected)).await
                    })
                    .await
                    .unwrap()
                    .unwrap()
            };
            let teia = app.window().global::<Teia>();
            let status = {
                let app = app.clone();
                move || app.window().global::<Teia>().get_selected().tip.to_string()
            };

            until(&app, "Rex is there", || teia.get_problem().is_empty()).await;
            app.send(Message::Open("dev".into()));
            until(&app, "the first frame", || {
                teia.get_screen().row_count() > 10
            })
            .await;
            shows("$").await;
            type_text(&app, "echo \"olá $((6*7))\"\n");
            shows("olá 42").await;

            type_text(&app, "sleep 30\n");
            until(&app, "Running", || status().starts_with("Running")).await;
            let window = app.window().window();
            let ctrl = SharedString::from(char::from(Key::Control).to_string());
            window.dispatch_event(WindowEvent::KeyPressed { text: ctrl.clone() });
            type_text(&app, "c");
            window.dispatch_event(WindowEvent::KeyReleased { text: ctrl });
            until(&app, "Idle", || status().starts_with("Idle")).await;

            // The size follows the window.
            let rows = teia.get_screen().row_count();
            window.set_size(slint::LogicalSize::new(900., 500.));
            until(&app, "fewer rows", || teia.get_screen().row_count() < rows).await;
            sleep(300).await;
            // Each row is drawn below the last one.
            let tops: Vec<_> = ElementHandle::find_by_element_id(app.window(), "Terminal::line")
                .map(|row| row.absolute_position().y)
                .collect();
            assert!(tops.len() > 10, "{tops:?}");
            assert!(tops.is_sorted_by(|a, b| a < b), "{tops:?}");
            let before = pixels(&app);
            assert!(before.iter().all(|row| !row.is_empty()));

            relay.cut();
            until(&app, "the loss is noticed", || {
                !teia.get_problem().is_empty()
            })
            .await;
            until(&app, "it's back", || teia.get_problem().is_empty()).await;
            sleep(500).await;
            let after = pixels(&app);
            assert!(before == after, "the same screen comes back");
            type_text(&app, "echo back-$((1+1))\n");
            shows("back-2").await;

            // Leaving doesn't end the program, and a new window finds it again.
            app.send(Message::Deselect);
            assert_eq!(teia.get_screen().row_count(), 0);
            app.send(Message::Open("dev".into()));
            shows("back-2").await;

            until(&app, "shown again", || teia.get_screen().row_count() > 0).await;

            // The connection drops while the terminal opens.
            app.send(Message::Deselect);
            relay.cut_at_next();
            app.send(Message::Open("dev".into()));
            until(&app, "the loss is noticed", || {
                !teia.get_problem().is_empty()
            })
            .await;
            until(&app, "opened after all", || {
                teia.get_problem().is_empty() && teia.get_screen().row_count() > 0
            })
            .await;

            // Rex sends something that isn't a terminal, once.
            app.send(Message::Deselect);
            relay.garble_next();
            app.send(Message::Open("dev".into()));
            until(&app, "the user is told", || {
                teia.get_problem().starts_with("Dev can't be shown")
            })
            .await;
            assert_eq!(teia.get_screen().row_count(), 0);
            until(&app, "a new stream", || {
                teia.get_problem().is_empty() && teia.get_screen().row_count() > 0
            })
            .await;

            type_text(&app, "exit\n");
            until(&app, "Off", || status().starts_with("Off")).await;
            type_text(&app, "\n");
            until(&app, "a new shell", || status().starts_with("Idle")).await;
            // Below what the one before has printed.
            shows("── earlier output ──").await;
            type_text(&app, "echo new-$((1+1))\n");
            let text = shows("new-2").await;
            let place = |part: &str| text.rfind(part).unwrap_or_else(|| panic!("{part}: {text}"));
            assert!(place("back-2") < place("── earlier output ──"));
            assert!(place("── earlier output ──") < place("new-2"));
            slint::quit_event_loop().unwrap();
        }
    };
    slint::spawn_local(test).unwrap();
    slint::run_event_loop_until_quit().unwrap();
    let _keep: (Rc<App>, Server) = (app, server);
}
