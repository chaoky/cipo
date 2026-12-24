//! Against a real Rex server that lives as long as the test.

use anyhow::Result;
use rex::{
    Action, Activity, Block, Client, Event, Input, Key, Mods, Output, Program, Session, Size,
    Status, Stream,
    testing::{Server, plain_shell, text_when},
};
use std::time::Duration;

async fn press(
    client: &Client,
    block: &Block,
    name: Option<&'static str>,
    text: &str,
    mods: Mods,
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
        press(client, block, None, &c.to_string(), Mods::default()).await?;
    }
    press(client, block, Some("enter"), "", Mods::default()).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_takes_input_and_reports_back() -> Result<()> {
    let server = Server::start().await?;
    let (client, mut events) = Client::connect(&server.socket()).await?;
    let session = client.open_session("teia").await?;
    let again = client.open_session("teia").await?;
    assert_eq!(session, again, "the session is reused");

    let block = client.spawn(&session, &plain_shell()).await?;
    assert_eq!(client.blocks(&session).await?, std::slice::from_ref(&block));

    type_line(&client, &block, "echo \"ação A $((40+2))\"").await?;
    text_when(&client, &block, |t| t.contains("ação A 42")).await?;

    // Ctrl+C reaches the program.
    type_line(&client, &block, "sleep 60").await?;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(client.activity(&block).await?, Activity::Busy);
    let ctrl = Mods {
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

#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_outlives_its_connection() -> Result<()> {
    let server = Server::start().await?;
    let relay = server.relay()?;
    let (client, mut events) = Client::connect(&relay.path).await?;
    let session = client.open_session("teia").await?;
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
    let same = client.open_session("teia").await?;
    assert_eq!(same, session);
    assert_eq!(client.blocks(&session).await?, std::slice::from_ref(&block));
    text_when(&client, &block, |t| t.contains("still-2")).await?;
    assert!(Stream::open(&client, &block).await?.next().await.is_some());
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restarted_server_has_a_new_name() -> Result<()> {
    let mut server = Server::start().await?;
    let (client, _events) = Client::connect(&server.socket()).await?;
    let before = client.open_session("teia").await?.server;
    drop(client);
    server.restart().await?;
    let (client, _events) = Client::connect(&server.socket()).await?;
    let after = client.open_session("teia").await?.server;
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
            client.open_session("teia").await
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
    let session = client.open_session("teia").await?;
    let line = "\\033[3%dm%d words and more words, until the line is long ─── é\\033[0m\\r\\n";
    let print = format!("BEGIN {{ for (i = 0; i < 40000; i++) printf \"{line}\", i % 8, i }}");
    let script = format!("awk '{print}'; printf 'the end'; exec cat");
    let mut spawn = plain_shell();
    spawn.program = Program::Direct(["/bin/sh", "-c", &script].map(Into::into).into());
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

async fn run(client: &Client, session: &Session, script: &str) -> Result<Block> {
    let mut spawn = plain_shell();
    spawn.program = Program::Direct(["/bin/sh", "-c", script].map(Into::into).into());
    client.spawn(session, &spawn).await
}

/// Once the output ends with this.
async fn output(client: &Client, block: &Block, most: usize, end: &str) -> Result<String> {
    for _ in 0..200 {
        if let Output::Text(text) = client.output(block, most).await?
            && text.ends_with(end)
        {
            return Ok(text);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    anyhow::bail!("the output never ended with {end:?}")
}

#[tokio::test(flavor = "multi_thread")]
async fn output_is_whole_or_starts_at_a_line() -> Result<()> {
    let server = Server::start().await?;
    let (client, _events) = Client::connect(&server.socket()).await?;
    let session = client.open_session("teia").await?;
    // Longer than the terminal is wide, with letters of one to four bytes.
    let words = "é→日本😀 and more of it, so that it takes two rows of the terminal at least";
    let print = format!("BEGIN {{ for (i = 0; i < 30000; i++) printf \"%d {words}\\r\\n\", i }}");
    let script = format!("awk '{print}'; printf 'the end'; exec cat");
    let block = run(&client, &session, &script).await?;
    let lines = |from: usize| -> String {
        let lines = (from..30000).map(|i| format!("{i} {words}\r\n"));
        lines.chain(["the end".into()]).collect()
    };
    let whole = output(&client, &block, usize::MAX / 2, "the end").await?;
    assert!(whole.len() > 2_000_000, "{}", whole.len());
    assert!(whole == lines(0), "every part follows the one before");
    // Each of these begins at another byte of a letter or a line.
    for most in (0..12).map(|more| 1_500_000 + more) {
        let end = output(&client, &block, most, "the end").await?;
        assert!(end.len() <= most && end.len() > most - 200, "{most}");
        let first = end.split(' ').next().unwrap().parse()?;
        assert!(end == lines(first), "{most}");
    }

    let short = run(&client, &session, "seq 1 9; printf end; exec cat").await?;
    assert!(
        output(&client, &short, 1000, "end")
            .await?
            .starts_with("1\r\n")
    );
    let end = output(&client, &short, 25, "end").await?;
    assert!(end.starts_with("3\r\n"), "{end:?}");
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_very_long_line_is_kept_up_to_the_limit() -> Result<()> {
    let server = Server::start().await?;
    let (client, _events) = Client::connect(&server.socket()).await?;
    let session = client.open_session("teia").await?;
    let print =
        "BEGIN { for (i = 0; i < 300000; i++) printf \"\\033[3%dm%d, \\033[0m\", i % 8, i }";
    let script = format!("awk '{print}'; echo; printf '$'; exec cat");
    let block = run(&client, &session, &script).await?;
    let whole = output(&client, &block, usize::MAX / 2, "$").await?;
    assert!(whole.len() > 3_000_000, "{}", whole.len());
    for most in 2_000_000..2_000_012 {
        let Output::Text(end) = client.output(&block, most).await? else {
            panic!("no full-screen program");
        };
        assert!(end.len() <= most && end.len() > most - 100, "{most}");
        assert!(whole.ends_with(&end));
        let is_in_code = end.starts_with(['[', ';', 'm']);
        assert!(!is_in_code, "{:?}", &end[..20]);
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn output_of_a_full_screen_program_is_not_taken_for_history() -> Result<()> {
    let server = Server::start().await?;
    let (client, _events) = Client::connect(&server.socket()).await?;
    let session = client.open_session("teia").await?;
    for mode in [47, 1047, 1049] {
        let script =
            format!("echo before; printf '\\033[?{mode}hpage'; read x; printf '\\033[?{mode}l'");
        let block = run(&client, &session, &script).await?;
        text_when(&client, &block, |text| text.contains("page")).await?;
        assert_eq!(client.output(&block, 1000).await?, Output::FullScreen);
        type_line(&client, &block, "").await?;
        while client.activity(&block).await? != Activity::Ended {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let Output::Text(after) = client.output(&block, 1000).await? else {
            panic!("it has ended, and the history is back");
        };
        assert!(after.starts_with("before"), "{after:?}");
        client.close(&block).await?;
        assert!(client.output(&block, 1000).await.is_err());
    }
    Ok(())
}
