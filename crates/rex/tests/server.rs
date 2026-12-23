//! Against a real Rex server that lives as long as the test.

use anyhow::Result;
use rex::{
    Client, Size, Status, Stream, block_event,
    input::{self, Action, Mods},
    testing::{Server, plain_shell, text_when},
};
use std::time::Duration;

async fn type_line(client: &Client, block: &rex::Block, line: &str) -> Result<()> {
    for c in line.chars() {
        let event = input::key(None, &c.to_string(), Mods::default(), Action::Press);
        client.input(block, event).await?;
    }
    let enter = input::key(Some("enter"), "", Mods::default(), Action::Press);
    client.input(block, enter).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_takes_input_and_reports_back() -> Result<()> {
    let server = Server::start().await?;
    let (client, mut events) = Client::connect(&server.socket()).await?;
    let (session, _) = client.open_session("teia").await?;
    let (again, _) = client.open_session("teia").await?;
    assert_eq!(session, again, "the session is reused");

    let mut spawn = plain_shell();
    spawn.typed = "echo typed-$((1+1))".into();
    let block = client.spawn(&session, &spawn).await?;
    assert_eq!(client.blocks(&session).await?, std::slice::from_ref(&block));

    // The start command is typed, not run.
    let text = text_when(&client, &block, |t| t.contains("echo typed")).await?;
    assert!(!text.contains("typed-2"), "{text}");
    type_line(&client, &block, "").await?;
    text_when(&client, &block, |t| t.contains("typed-2")).await?;

    type_line(&client, &block, "echo \"ação A $((40+2))\"").await?;
    text_when(&client, &block, |t| t.contains("ação A 42")).await?;

    // Ctrl+C reaches the program.
    type_line(&client, &block, "sleep 60").await?;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(client.activity(&block).await?, (true, false));
    let ctrl = Mods {
        ctrl: true,
        ..Default::default()
    };
    client
        .input(&block, input::key(None, "c", ctrl, Action::Press))
        .await?;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(client.activity(&block).await?, (false, false));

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
    let seen = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(event) = events.recv().await {
            if let Some((id, "program_status_changed", _)) = block_event(&event) {
                return id == block.id;
            }
        }
        false
    });
    assert!(seen.await?);
    assert_eq!(
        client.status(&block).await?,
        Some(Status {
            state: "blocked".into(),
            message: "pick one".into()
        })
    );

    type_line(&client, &block, "exit").await?;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(client.activity(&block).await?, (false, true));
    client.close(&block).await?;
    assert_eq!(client.blocks(&session).await?, []);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_outlives_its_connection() -> Result<()> {
    let server = Server::start().await?;
    let relay = server.relay()?;
    let (client, mut events) = Client::connect(&relay.path).await?;
    let (session, instance) = client.open_session("teia").await?;
    let block = client.spawn(&session, &plain_shell()).await?;
    let mut stream = Stream::open(&client, &block).await?;
    assert!(stream.next().await.unwrap().starts_with(b"GHOSTSNP"));
    type_line(&client, &block, "echo still-$((1+1))").await?;
    text_when(&client, &block, |t| t.contains("still-2")).await?;

    relay.cut();
    while stream.next().await.is_some() {}
    while events.recv().await.is_some() {}
    assert!(client.is_closed());
    assert!(client.blocks(&session).await.is_err());

    let (client, _events) = Client::connect(&relay.path).await?;
    let (same, still) = client.open_session("teia").await?;
    assert_eq!((same, still), (session.clone(), instance));
    assert_eq!(client.blocks(&session).await?, std::slice::from_ref(&block));
    text_when(&client, &block, |t| t.contains("still-2")).await?;
    assert!(Stream::open(&client, &block).await?.next().await.is_some());
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restarted_server_has_a_new_name() -> Result<()> {
    let mut server = Server::start().await?;
    let (client, _events) = Client::connect(&server.socket()).await?;
    let (_, before) = client.open_session("teia").await?;
    drop(client);
    server.restart().await?;
    let (client, _events) = Client::connect(&server.socket()).await?;
    let (_, after) = client.open_session("teia").await?;
    assert_ne!(before, after);
    Ok(())
}
