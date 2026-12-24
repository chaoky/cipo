//! What a terminal has printed, from a shell in the window to when Rex is gone, on a real Rex server.

use app::{App, Config, Message, ui::Teia};
use i_slint_backend_testing::{ElementHandle, init_integration_test_with_system_time};
use rex::testing::Server;
use slint::{ComponentHandle, Model, SharedString, platform::WindowEvent};
use std::{collections::BTreeSet, fs, path::Path, rc::Rc, time::Duration};
use teia_core::{Local, Verb, output};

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

fn saved(folder: &Path) -> String {
    let saved = output::load(folder, "dev").unwrap();
    output::plain(&saved.unwrap_or_default(), 500)
}

fn is_on(folder: &Path) -> bool {
    let local = Local::load(folder).unwrap();
    let own = local.nodes.get("dev");
    own.is_some_and(|own| own.terminal.is_some())
}

/// The rows as raw pixels.
fn pixels(app: &App) -> Vec<Vec<u8>> {
    let rows = app.window().global::<Teia>().get_screen();
    let pixels = |row: slint::Image| row.to_rgba8().map(|p| p.as_bytes().to_vec());
    rows.iter().filter_map(pixels).collect()
}

fn has(app: &App, label: &str) -> bool {
    ElementHandle::find_by_accessible_label(app.window(), label).count() > 0
}

#[test]
fn output_outlives_its_shell_its_node_and_rex() {
    init_integration_test_with_system_time();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let server = runtime.block_on(Server::start()).unwrap();
    let folder = tempfile::tempdir().unwrap();
    fs::create_dir_all(folder.path().join(".teia/nodes")).unwrap();
    for (id, kind) in [("root", "note"), ("dev", "terminal"), ("never", "terminal")] {
        let text = format!("+++\nkind = \"{kind}\"\ntitle = \"{id}\"\n+++\n");
        fs::write(folder.path().join(format!(".teia/nodes/{id}.md")), text).unwrap();
    }
    let mut config = Config::new(folder.path().into()).unwrap();
    config.socket = server.socket();
    config.stand_in = Some(vec!["/bin/sh".into()]);
    config.teia = env!("CARGO_BIN_EXE_teia").into();

    let app = App::new(config).unwrap();
    app.window().show().unwrap();
    let test = {
        let app = app.clone();
        let folder = folder.path().to_owned();
        let runtime = runtime.handle().clone();
        async move {
            let teia = app.window().global::<Teia>();
            let problem = || teia.get_problem().to_string();
            let file = folder.join(".teia/nodes/dev.md");
            let above = folder.join(".teia/.local/output");
            let delete = || {
                let (verb, node) = (Verb::Delete, "dev".into());
                app.send(Message::Do { verb, node });
            };

            until(&app, "Rex is there", || problem().is_empty()).await;
            app.send(Message::Open("dev".into()));
            until(&app, "a shell", || is_on(&folder)).await;
            type_text(&app, "echo quiet-$((1+1))\n");
            until(&app, "it's saved when quiet", || {
                saved(&folder).contains("quiet-2")
            })
            .await;

            // It ends while it's on the screen, and goes once it isn't.
            type_text(&app, "echo last-$((1+1)); exit\n");
            until(&app, "it's saved when it ends", || {
                saved(&folder).contains("last-2")
            })
            .await;
            sleep(300).await;
            assert!(is_on(&folder), "it can still be read");
            app.send(Message::Deselect);
            until(&app, "it's closed", || !is_on(&folder)).await;

            app.send(Message::Open("dev".into()));
            until(&app, "a new shell", || is_on(&folder)).await;
            sleep(500).await;
            type_text(&app, "echo again-$((1+1))\n");
            sleep(500).await;

            // It can't be saved when it ends. The user is told, and can still start it again.
            let terminal = || Local::load(&folder).unwrap().nodes["dev"].terminal.clone();
            let restart = async |what: &str| {
                let ended = terminal();
                type_text(&app, "\n");
                until(&app, what, || {
                    terminal().is_some_and(|now| Some(now) != ended)
                })
                .await;
            };
            let rules = output::folder(&folder).unwrap().join(".gitignore");
            fs::remove_file(&rules).unwrap();
            fs::create_dir(&rules).unwrap();
            type_text(&app, "exit\n");
            until(&app, "the bar says so", || {
                let start = "The output of \"dev\" can't be saved: ";
                problem().starts_with(start) && problem().contains(".gitignore")
            })
            .await;
            restart("a shell all the same").await;
            fs::remove_dir(&rules).unwrap();
            until(&app, "it's saved, and the bar is clear", || {
                problem().is_empty()
            })
            .await;

            // A program was stopped before it could close its screen.
            type_text(&app, "exit\n");
            until(&app, "it has ended", || {
                teia.get_selected().tip.starts_with("Off")
            })
            .await;
            restart("a shell for that").await;
            sleep(500).await;
            type_text(&app, "printf '\\033[?1049h'\n");
            until(&app, "it hides the rest", || {
                problem().contains("full-screen program")
            })
            .await;
            assert!(saved(&folder).contains("last-2"));
            type_text(&app, "exit\n");
            until(&app, "it has ended too", || {
                teia.get_selected().tip.starts_with("Off")
            })
            .await;
            restart("a shell after that").await;
            until(&app, "that's saved", || problem().is_empty()).await;
            type_text(&app, "echo again-$((1+1))\n");
            sleep(500).await;

            // It can't be saved, so nothing happens to it.
            fs::rename(&above, folder.join("away")).unwrap();
            fs::write(&above, "in the way").unwrap();
            delete();
            until(&app, "the user is told", || {
                problem().starts_with("Nothing was closed: the output of \"dev\" can't be saved")
            })
            .await;
            assert!(file.exists() && is_on(&folder));
            fs::remove_file(&above).unwrap();
            fs::rename(folder.join("away"), &above).unwrap();

            delete();
            until(&app, "it's deleted", || !file.exists()).await;
            until(&app, "it's closed too", || !is_on(&folder)).await;
            app.send(Message::Undo);
            until(&app, "it's back", || file.exists()).await;
            let text = saved(&folder);
            assert!(
                text.contains("last-2") && text.contains("again-2"),
                "{text}"
            );

            // The window closes before it's quiet.
            app.send(Message::Open("dev".into()));
            until(&app, "a third shell", || is_on(&folder)).await;
            sleep(500).await;
            type_text(&app, "echo closing-$((1+1))\n");
            sleep(300).await;
            app.save_output();
            assert!(saved(&folder).contains("closing-2"));

            let on_screen = pixels(&app);
            let drawn: BTreeSet<_> = on_screen.iter().collect();
            assert!(drawn.len() > 5, "different rows: {}", drawn.len());

            // Without Rex, what's on the screen stays. After that, there's what was saved.
            runtime.spawn(async move { drop(server) }).await.unwrap();
            until(&app, "Rex is gone", || !problem().is_empty()).await;
            assert!(has(&app, "Terminal of dev"));
            app.send(Message::Deselect);
            app.send(Message::Open("dev".into()));
            until(&app, "it can be read", || has(&app, "Saved output of dev")).await;
            until(&app, "it's drawn", || teia.get_screen().row_count() > 10).await;
            // The same rows as before, without the one that had the cursor.
            until(&app, "it's what was printed", || {
                let rows = pixels(&app);
                on_screen.iter().filter(|row| !rows.contains(row)).count() < 2
            })
            .await;
            let (rows, file) = (pixels(&app), saved(&folder));
            type_text(&app, "x\n");
            sleep(300).await;
            assert!(rows == pixels(&app) && file == saved(&folder));
            app.send(Message::Open("never".into()));
            until(&app, "another", || has(&app, "Saved output of never")).await;
            until(&app, "it says so", || teia.get_screen().row_count() > 10).await;
            slint::quit_event_loop().unwrap();
        }
    };
    slint::spawn_local(test).unwrap();
    slint::run_event_loop_until_quit().unwrap();
    let _keep: Rc<App> = app;
}
