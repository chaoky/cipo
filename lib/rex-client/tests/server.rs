//! Against a real Rex server that lives as long as the test.

use anyhow::Result;
use rex_client::{
    Action, Activity, Block, Client, Event, Input, Key, Modifiers, ProgramToRun, Size, Status,
    TerminalOutputStream,
    testing::{Server, plain_shell, text_when},
};
use std::time::Duration;

async fn press(
    client: &Client,
    block: &Block,
    name: Option<&'static str>,
    text: &str,
    mods: Modifiers,
) -> Result<()> {
    let key = Key {
        name,
        text: text.into(),
        mods,
        action: Action::Press,
    };
    client.input(block, &Input::Key(key)).await
}

async fn type_line(client: &Client, block: &Block, line: &str) -> Result<()> {
    for c in line.chars() {
        press(client, block, None, &c.to_string(), Modifiers::default()).await?;
    }
    press(client, block, Some("enter"), "", Modifiers::default()).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_takes_input_and_reports_back() -> Result<()> {
    let server = Server::start().await?;
    let (client, mut events) = Client::connect(&server.socket()).await?;
    let session = client.open_session("cipo").await?;
    let again = client.open_session("cipo").await?;
    assert_eq!(session, again, "the session is reused");

    let block = client.spawn(&session, &plain_shell()).await?;
    assert_eq!(client.blocks(&session).await?, std::slice::from_ref(&block));

    type_line(&client, &block, "echo \"ação A $((40+2))\"").await?;
    text_when(&client, &block, |t| t.contains("ação A 42")).await?;

    // Ctrl+C reaches the program.
    type_line(&client, &block, "sleep 60").await?;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(client.activity(&block).await?, Activity::Busy);
    let ctrl = Modifiers {
        ctrl: true,
        ..Default::default()
    };
    press(&client, &block, None, "c", ctrl).await?;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(client.activity(&block).await?, Activity::Quiet);

    let size = Size {
        cols: 91,
        rows: 17,
        cell: (9, 18),
    };
    client.resize(&block, size).await?;
    type_line(&client, &block, "stty size").await?;
    text_when(&client, &block, |t| t.contains("17 91")).await?;

    // The status a program such as Claude Code reports.
    type_line(
        &client,
        &block,
        r"printf '\033]7501;state=blocked:kind=question:msg=cGljayBvbmU=\007'",
    )
    .await?;
    let asks = Status::Blocked("pick one".into());
    let seen = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(event) = events.recv().await {
            if event == Event::Changed(block.id.clone())
                && client.status(&block).await?.as_ref() == Some(&asks)
            {
                return anyhow::Ok(true);
            }
        }
        Ok(false)
    });
    assert!(seen.await??);

    type_line(&client, &block, "exit").await?;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(client.activity(&block).await?, Activity::Ended);
    while events.try_recv().is_ok() {}
    client.close(&block).await?;
    assert_eq!(client.blocks(&session).await?, []);
    while events.recv().await.expect("still connected") != Event::Closed(block.id.clone()) {}
    Ok(())
}

/// The next bell or desktop notification that Rex tells of, within 5 seconds.
async fn next_attention_request(events: &mut rex_client::Events) -> Option<Event> {
    let waited = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(event) = events.recv().await {
            if matches!(
                event,
                Event::RangTheBell(_) | Event::AskedForDesktopNotification { .. }
            ) {
                return Some(event);
            }
        }
        None
    });
    waited.await.ok().flatten()
}

/// What Claude Code does when it waits for the user: it rings the bell, or asks for a desktop notification with
/// OSC 9 (a body alone) or OSC 777 (a title and a body). This checks the names that Rex gives those events.
#[tokio::test(flavor = "multi_thread")]
async fn a_program_can_ring_the_bell_and_ask_for_a_desktop_notification() -> Result<()> {
    let server = Server::start().await?;
    let (client, mut events) = Client::connect(&server.socket()).await?;
    let session = client.open_session("cipo").await?;
    let block = client.spawn(&session, &plain_shell()).await?;
    type_line(&client, &block, r"printf '\a'").await?;
    assert_eq!(
        next_attention_request(&mut events).await,
        Some(Event::RangTheBell(block.id.clone()))
    );
    type_line(&client, &block, r"printf '\033]9;waiting for you\007'").await?;
    assert_eq!(
        next_attention_request(&mut events).await,
        Some(Event::AskedForDesktopNotification {
            block: block.id.clone(),
            title: String::new(),
            body: "waiting for you".into(),
        })
    );
    type_line(
        &client,
        &block,
        r"printf '\033]777;notify;Claude Code;Claude needs your permission\007'",
    )
    .await?;
    assert_eq!(
        next_attention_request(&mut events).await,
        Some(Event::AskedForDesktopNotification {
            block: block.id.clone(),
            title: "Claude Code".into(),
            body: "Claude needs your permission".into(),
        })
    );
    client.close(&block).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_outlives_its_connection() -> Result<()> {
    let server = Server::start().await?;
    let relay = server.relay()?;
    let (client, mut events) = Client::connect(&relay.path).await?;
    let session = client.open_session("cipo").await?;
    let block = client.spawn(&session, &plain_shell()).await?;
    let mut stream = TerminalOutputStream::open(&client, &block).await?;
    assert!(stream.next().await.unwrap().starts_with(b"GHOSTSNP"));
    type_line(&client, &block, "echo still-$((1+1))").await?;
    text_when(&client, &block, |t| t.contains("still-2")).await?;

    relay.cut();
    while stream.next().await.is_some() {}
    while events.recv().await.is_some() {}
    assert!(client.is_closed());
    assert!(client.blocks(&session).await.is_err());

    let (client, _events) = Client::connect(&relay.path).await?;
    let same = client.open_session("cipo").await?;
    assert_eq!(same, session);
    assert_eq!(client.blocks(&session).await?, std::slice::from_ref(&block));
    text_when(&client, &block, |t| t.contains("still-2")).await?;
    assert!(
        TerminalOutputStream::open(&client, &block)
            .await?
            .next()
            .await
            .is_some()
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restarted_server_has_a_new_name() -> Result<()> {
    let mut server = Server::start().await?;
    let (client, _events) = Client::connect(&server.socket()).await?;
    let before = client.open_session("cipo").await?.server;
    drop(client);
    server.restart().await?;
    let (client, _events) = Client::connect(&server.socket()).await?;
    let after = client.open_session("cipo").await?.server;
    assert_ne!(before, after);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn programs_that_connect_at_once_share_a_session() -> Result<()> {
    let server = Server::start().await?;
    let mut programs = tokio::task::JoinSet::new();
    for _ in 0..8 {
        let socket = server.socket();
        programs.spawn(async move {
            let (client, _events) = Client::connect(&socket).await?;
            client.open_session("cipo").await
        });
    }
    let sessions = programs.join_all().await;
    let sessions = sessions.into_iter().collect::<Result<Vec<_>>>()?;
    assert!(sessions.iter().all(|session| *session == sessions[0]));
    Ok(())
}

/// Rex gives a long scrollback in parts, and the screen is in the last one.
#[tokio::test(flavor = "multi_thread")]
async fn the_screen_is_read_below_a_long_scrollback() -> Result<()> {
    let server = Server::start().await?;
    let (client, _events) = Client::connect(&server.socket()).await?;
    let session = client.open_session("cipo").await?;
    let line = "\\033[3%dm%d words and more words, until the line is long ─── é\\033[0m\\r\\n";
    let print = format!("BEGIN {{ for (i = 0; i < 40000; i++) printf \"{line}\", i % 8, i }}");
    let script = format!("awk '{print}'; printf 'the end'; exec cat");
    let mut spawn = plain_shell();
    spawn.program = ProgramToRun::Direct(["/bin/sh", "-c", &script].map(Into::into).into());
    let block = client.spawn(&session, &spawn).await?;
    for _ in 0..100 {
        let screen = client.screen(&block).await?;
        if screen.contains("the end") {
            assert!(screen.len() > 2_000_000, "{}", screen.len());
            assert!(screen.contains("39999 words"));
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the end never came");
}
