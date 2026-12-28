use crate::{
    AsyncCall, McpToolServer, Readiness, Started,
    params::{
        Change, ChangeKind, Create, Delete, EdgeEnds, LineColor, LinePattern, NewKind, Program,
        Read, Search, WithInside,
    },
};
use anyhow::Result;
use cipo_core::{Actor, Command, ProgramStatuses, Refusal, store};
use rmcp::handler::server::wrapper::Parameters;
use serde_json::{Value, json};

use cipo_core::LocalRunningState;

fn tools() -> (tempfile::TempDir, McpToolServer) {
    let folder = tempfile::tempdir().unwrap();
    let nodes = folder.path().join(".cipo/nodes");
    std::fs::create_dir_all(&nodes).unwrap();
    for (id, rest, body) in [
        (
            "root",
            "title = \"Shop\"\nedges = [{ to = \"pay\", kind = \"branches\" }]\n",
            "",
        ),
        ("pay", "title = \"Checkout\"\n", "Card payments"),
    ] {
        let text = format!("+++\nkind = \"agent\"\n{rest}+++\n{body}\n");
        std::fs::write(nodes.join(format!("{id}.md")), text).unwrap();
    }
    let tools = McpToolServer {
        project: folder.path().into(),
        node: "pay".into(),
        start_agent: Box::new(|id| {
            Box::pin(async move {
                Ok(Started {
                    name: "Tests".into(),
                    session: format!("session of {id}"),
                    readiness: Readiness::Ready,
                })
            })
        }),
        start_terminal: Box::new(|_| Box::pin(async { Ok(()) })),
        stop: Box::new(|_| Box::pin(async { Ok(()) })),
        ask: Box::new(|_| Box::pin(async { anyhow::bail!("Rex isn't running") })),
        close: Box::new(|_| Box::pin(async { anyhow::bail!("Rex isn't running") })),
    };
    (folder, tools)
}

fn json(answer: Result<String, String>) -> Value {
    serde_json::from_str(&answer.unwrap()).unwrap()
}

#[test]
fn searches_titles_and_text() {
    let (_folder, tools) = tools();
    let search = |query: &str| {
        let (query, archived) = (query.into(), false);
        let found = json(tools.search_nodes(Parameters(Search { query, archived })));
        found["nodes"].as_array().unwrap().len()
    };
    assert_eq!(search(""), 2);
    assert_eq!(search("CARD checkout"), 1);
    assert_eq!(search("card shop"), 0);
}

async fn delete(tools: &McpToolServer, id: &str, version: Option<&str>) -> Result<String, String> {
    let (id, version) = (id.into(), version.map(Into::into));
    tools.delete_node(Parameters(Delete { id, version })).await
}

fn give_terminal(folder: &tempfile::TempDir, id: &str) {
    LocalRunningState::update(folder.path(), |local| {
        let terminal = ("s".to_owned(), "b".to_owned()).into();
        local.nodes.entry(id.into()).or_default().terminal = Some(terminal);
    })
    .unwrap();
}

fn says(program: cipo_core::ProgramStatus) -> AsyncCall<Vec<String>, ProgramStatuses> {
    Box::new(move |_| {
        let terminal = ("s".to_owned(), "b".to_owned()).into();
        let programs = [(terminal, program.clone())].into();
        Box::pin(async move { Ok(programs) })
    })
}

#[tokio::test]
async fn deletes_what_is_not_in_use() {
    let (folder, mut tools) = tools();
    let own = delete(&tools, "pay", None).await.unwrap_err();
    assert!(own.starts_with("This is your own node"), "{own}");
    let nobody = delete(&tools, "x", None).await.unwrap_err();
    assert!(nobody.ends_with("search_nodes lists them."), "{nobody}");

    give_terminal(&folder, "root");
    let unknown = delete(&tools, "root", None).await.unwrap_err();
    assert!(unknown.contains("Rex isn't answering"), "{unknown}");
    tools.ask = says(cipo_core::ProgramStatus::Working("a test".into()));
    let working = delete(&tools, "root", None).await.unwrap_err();
    assert!(
        working.contains("ask the user to interrupt it"),
        "{working}"
    );
    assert_eq!(tools.load().unwrap().nodes.len(), 2);

    // It's idle, but Rex goes away before it can be closed.
    tools.ask = says(cipo_core::ProgramStatus::Resting);
    let gone = json(delete(&tools, "root", None).await);
    let still_open = gone["still_open"].as_str().unwrap();
    assert!(still_open.starts_with("Rex isn't running. Cipó closes it"));
    assert_eq!(tools.load().unwrap().nodes.len(), 1);
    assert_eq!(
        LocalRunningState::load(folder.path())
            .unwrap()
            .closing
            .len(),
        1
    );
}

#[tokio::test]
async fn archives_with_everything_inside_and_restores() {
    let (folder, mut tools) = tools();
    let inside = |id: &str| {
        let (id, edge) = (id.into(), Some("Branches".into()));
        Parameters(WithInside { id, edge })
    };
    let own = tools.archive_node(inside("root")).await.unwrap_err();
    assert!(own.contains("has it inside"), "{own}");
    tools.node = "x".into();
    give_terminal(&folder, "pay");
    let unknown = tools.archive_node(inside("root")).await.unwrap_err();
    assert_eq!(unknown, "Rex isn't answering.");
    tools.ask = says(cipo_core::ProgramStatus::Unsent);
    let unsent = tools.archive_node(inside("root")).await.unwrap_err();
    assert!(unsent.contains("unsent text in \"Checkout\""), "{unsent}");
    assert_eq!(tools.load().unwrap().archived, []);

    let resting = says(cipo_core::ProgramStatus::Resting);
    tools.ask = Box::new(move |ids| {
        assert_eq!(ids, ["root", "pay"]);
        resting(ids)
    });
    let done = json(tools.archive_node(inside("root")).await);
    let both = json!([
        { "id": "pay", "title": "Checkout" },
        { "id": "root", "title": "Shop" },
    ]);
    assert_eq!(done["archived"], both);
    assert!(done["still_open"].is_string());

    let search = |archived| {
        let query = "shop".into();
        json(tools.search_nodes(Parameters(Search { query, archived })))
    };
    assert_eq!(search(false), json!({ "nodes": [], "in_archive": 1 }));
    assert_eq!(search(true)["archived_nodes"][0]["id"], "root");
    let read = |id: &str| {
        json(tools.read_node(Parameters(Read {
            id: Some(id.into()),
        })))
    };
    assert_eq!(read("root")["archived"], true);
    assert_eq!(read("root")["edges"][0]["archived"], true);
    let id = "pay".into();
    let refused = tools.start_node(Parameters(Program { id })).await;
    let refused = refused.unwrap_err();
    assert_eq!(
        refused,
        "\"Checkout\" is archived. restore_node brings it back."
    );

    assert_eq!(json(tools.restore_node(inside("root")))["restored"], both);
    assert_eq!(read("root")["archived"], Value::Null);
    let again = tools.restore_node(inside("root")).unwrap_err();
    assert_eq!(again, "\"Shop\" isn't archived.");
}

#[tokio::test]
async fn takes_back_its_own_deletion_and_nobody_elses() {
    let (folder, mut tools) = tools();
    tools.node = "root".into();
    let nothing = tools.undo().unwrap_err();
    assert!(nothing.starts_with("There's nothing to undo. Only deleting"));

    delete(&tools, "pay", None).await.unwrap();
    let undone = json(tools.undo());
    let expected = json!({ "undone": "delete", "node": "pay", "title": "Checkout" });
    assert_eq!(undone, expected);
    let project = tools.load().unwrap();
    assert_eq!(project.incoming("pay").count(), 1);
    assert!(tools.undo().unwrap_err().starts_with("There's nothing"));

    let (node, seen) = ("pay".into(), None);
    let command = Command::Delete { node, seen };
    let done = store::change(
        folder.path(),
        command,
        &Actor::User,
        &ProgramStatuses::new(),
    );
    done.unwrap().unwrap();
    assert!(tools.undo().unwrap_err().starts_with("There's nothing"));
    assert_eq!(tools.load().unwrap().nodes.len(), 1);
}

#[tokio::test]
async fn the_answer_says_what_was_deleted() {
    let (folder, mut tools) = tools();
    tools.node = "root".into();
    // Somebody edits it while Rex is being asked. What's deleted is what the answer describes.
    let file = folder.path().join(".cipo/nodes/pay.md");
    tools.ask = Box::new(move |_| {
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text + "And cash\n").unwrap();
        Box::pin(async { Ok(ProgramStatuses::new()) })
    });
    let gone = json(delete(&tools, "pay", None).await);
    assert_eq!(gone["deleted"]["incoming"][0]["node"], "root");
    assert_eq!(gone["deleted"]["text"], "Card payments\nAnd cash");
    assert_eq!(gone["still_open"], Value::Null);
    assert_eq!(gone["warning"], Value::Null);
    let kept = std::fs::read_to_string(gone["kept_at"].as_str().unwrap());
    assert!(kept.unwrap().contains("Card payments"));
    assert_eq!(tools.load().unwrap().nodes.len(), 1);
}

#[tokio::test]
async fn a_broken_file_is_told_about_and_no_tool_changes_it() {
    let (folder, tools) = tools();
    let file = folder.path().join(".cipo/nodes/root.md");
    let good = std::fs::read_to_string(&file).unwrap();
    let version = tools.load().unwrap().get("root").unwrap().version();
    give_terminal(&folder, "root");
    let broken = good.replace("agent", "agnet");
    std::fs::write(&file, &broken).unwrap();
    let is_told = |answer: Result<String, String>| {
        let reason = answer.unwrap_err();
        let mistake = "root.md, line 2: \"agnet\" isn't a kind of node";
        assert!(reason.contains(mistake), "{reason}");
    };
    let id = || "root".to_owned();
    let ends = |from: &str, to: &str| {
        Parameters(EdgeEnds {
            from: Some(from.into()),
            to: to.into(),
            kind: "branches".into(),
        })
    };

    is_told(tools.read_node(Parameters(Read { id: Some(id()) })));
    is_told(delete(&tools, "root", None).await);
    is_told(tools.edit_node(Parameters(Change {
        id: id(),
        version: version.to_string(),
        title: Some("New".into()),
        text: None,
        dir: None,
    })));
    is_told(tools.add_edge(ends("pay", "root")));
    is_told(tools.remove_edge(ends("root", "pay")));
    is_told(tools.start_node(Parameters(Program { id: id() })).await);
    is_told(tools.stop_node(Parameters(Program { id: id() })).await);
    let create = Create {
        kind: NewKind::Note,
        title: "New".into(),
        text: String::new(),
        from: Some(id()),
        edge: None,
    };
    is_told(tools.create_node(Parameters(create)).await);

    let search = || {
        let (query, archived) = (String::new(), false);
        json(tools.search_nodes(Parameters(Search { query, archived })))
    };
    let found = search();
    assert_eq!(found["nodes"].as_array().unwrap().len(), 1);
    assert_eq!(found["mistakes_in_files"].as_array().unwrap().len(), 1);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
    assert_eq!(LocalRunningState::load(folder.path()).unwrap().closing, []);

    // An edge to a node that isn't there can be removed.
    std::fs::write(&file, good.replace("pay", "gone")).unwrap();
    assert_eq!(
        search()["mistakes_in_files"],
        json!(["root.md: there is no node \"gone\""])
    );
    json(tools.remove_edge(ends("root", "gone")));
    assert_eq!(search()["mistakes_in_files"], Value::Null);
}

#[tokio::test]
async fn a_version_protects_what_changed_since() {
    let (folder, mut tools) = tools();
    tools.node = "root".into();
    let read = || {
        let id = Some("pay".into());
        let node = json(tools.read_node(Parameters(Read { id })));
        node["version"].as_str().unwrap().to_owned()
    };
    let old = read();
    // By hand, which leaves the number.
    let file = folder.path().join(".cipo/nodes/pay.md");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("Card", "Cash")).unwrap();
    let error = delete(&tools, "pay", Some(&old)).await.unwrap_err();
    assert!(error.contains("Read it again with read_node"), "{error}");
    let error = delete(&tools, "pay", Some("latest")).await.unwrap_err();
    assert!(error.starts_with("\"latest\" isn't a version"), "{error}");
    delete(&tools, "pay", Some(&read())).await.unwrap();
    assert_eq!(tools.load().unwrap().nodes.len(), 1);
}

#[tokio::test]
async fn an_edit_needs_the_version_that_was_read() {
    let (folder, tools) = tools();
    std::fs::create_dir(folder.path().join("shop")).unwrap();
    let version = |id: &str| {
        let id = Some(id.into());
        let node = json(tools.read_node(Parameters(Read { id })));
        node["version"].as_str().unwrap().to_owned()
    };
    let change = |id: &str, version: &str| Change {
        id: id.into(),
        version: version.into(),
        title: None,
        text: None,
        dir: None,
    };
    let edit = |change| tools.edit_node(Parameters(change));
    let some = |text: &str| Some(text.to_owned());

    let first = version("pay");
    let renamed = Change {
        title: some("Till"),
        dir: some("shop"),
        text: some("## About\nA till"),
        ..change("pay", &first)
    };
    let second = json(edit(renamed))["version"].as_str().unwrap().to_owned();
    assert_eq!(second, version("pay"));
    let own = json(tools.read_node(Parameters(Read { id: None })));
    assert_eq!(
        (&own["title"], &own["dir"], &own["text"]),
        (&json!("Till"), &json!("shop"), &json!("## About\nA till"))
    );

    for (wrong, reason) in [
        (
            Change {
                title: some("X"),
                ..change("pay", &first)
            },
            "\"Till\" has changed since you read it.",
        ),
        (
            Change {
                dir: some("nowhere"),
                ..change("pay", &second)
            },
            "There is no folder \"nowhere\".",
        ),
        (
            Change {
                text: some("X"),
                ..change("pay", &first)
            },
            "\"Till\" has changed since you read it.",
        ),
        (change("pay", &second), "Give a title, a text or a folder"),
        (
            Change {
                dir: some("shop"),
                ..change("x", &second)
            },
            "There is no node \"x\".",
        ),
        (change("pay", "2"), "\"2\" isn't a version"),
    ] {
        let error = edit(wrong).unwrap_err();
        assert!(error.starts_with(reason), "{error}");
    }
    assert_eq!(version("pay"), second);
}

#[tokio::test]
async fn a_new_agent_can_be_messaged() {
    let (_folder, tools) = tools();
    let create = |kind| Create {
        kind,
        title: "Tests".into(),
        text: String::new(),
        from: None,
        edge: None,
    };
    let made = json(tools.create_node(Parameters(create(NewKind::Agent))).await);
    let id = made["created"].as_str().unwrap();
    assert_eq!(made["agent"]["name"], "Tests");
    assert_eq!(made["agent"]["session_id"], format!("session of {id}"));
    let made = json(
        tools
            .create_node(Parameters(create(NewKind::Terminal)))
            .await,
    );
    assert_eq!(made["agent"], Value::Null);
}

#[tokio::test]
async fn starts_and_stops_what_has_a_program() {
    let (folder, mut tools) = tools();
    let nodes = folder.path().join(".cipo/nodes");
    for kind in ["note", "terminal"] {
        let text = format!("+++\nkind = \"{kind}\"\ntitle = \"{kind}\"\n+++\n");
        std::fs::write(nodes.join(format!("{kind}.md")), text).unwrap();
    }
    let id = |id: &str| Parameters(Program { id: id.into() });
    let agent = json(tools.start_node(id("root")).await);
    assert_eq!(agent["agent"]["session_id"], "session of root");
    assert_eq!(
        json(tools.start_node(id("terminal")).await),
        json!({ "started": "terminal" })
    );
    assert_eq!(
        json(tools.stop_node(id("root")).await),
        json!({ "stopped": "root" })
    );
    assert_eq!(
        tools.start_node(id("note")).await.unwrap_err(),
        "A note has nothing to start."
    );
    assert!(tools.stop_node(id("note")).await.is_err());
    assert!(
        tools
            .start_node(id("x"))
            .await
            .unwrap_err()
            .contains("search_nodes")
    );

    let title = || "Checkout".to_owned();
    tools.start_agent =
        Box::new(move |_| Box::pin(async move { Err(Refusal::Expired { title: title() }.into()) }));
    assert_eq!(
        tools.start_node(id("pay")).await.unwrap_err(),
        "\"Checkout\" can't be resumed: transcript expired. Its recap is in read_node; create a new \
         agent to go on from it."
    );
    let none = tools.start_node(id("root")).await.unwrap_err();
    assert!(!none.contains("recap"), "it has none: {none}");
    tools.start_agent = Box::new(|_| Box::pin(async { anyhow::bail!("there is no folder x") }));
    assert_eq!(
        tools.start_node(id("root")).await.unwrap_err(),
        "\"Shop\" didn't start: there is no folder x"
    );
    tools.stop =
        Box::new(move |_| Box::pin(async move { Err(Refusal::Unsent { title: title() }.into()) }));
    assert_eq!(
        tools.stop_node(id("root")).await.unwrap_err(),
        "The user has unsent text in \"Checkout\". Leave it on."
    );
}

#[tokio::test]
async fn creates_under_the_asking_agent_and_reads_it_back() {
    let (_folder, tools) = tools();
    let create = Create {
        kind: NewKind::Note,
        title: "Refunds".into(),
        text: "Same card".into(),
        from: None,
        edge: Some("depends on".into()),
    };
    let made = json(tools.create_node(Parameters(create)).await);
    let id = made["created"].as_str().map(str::to_owned);
    let note = json(tools.read_node(Parameters(Read { id })));
    assert_eq!(note["text"], "Same card");
    assert_eq!(
        note["incoming"],
        json!([{ "kind": "depends on", "node": "pay", "title": "Checkout" }])
    );
    let own = json(tools.read_node(Parameters(Read { id: None })));
    assert_eq!(own["title"], "Checkout");
    assert_eq!(own["edges"][0]["title"], "Refunds");
    let missing = Read {
        id: Some("x".into()),
    };
    assert!(tools.read_node(Parameters(missing)).is_err());
}

fn ends(from: Option<&str>, to: &str, kind: &str) -> Parameters<EdgeEnds> {
    Parameters(EdgeEnds {
        from: from.map(Into::into),
        to: to.into(),
        kind: kind.into(),
    })
}

#[test]
fn adds_and_removes_edges() {
    let (_folder, tools) = tools();
    let added = json(tools.add_edge(ends(None, "root", "blocks")));
    assert_eq!(
        added,
        json!({
            "added": { "from": "pay", "to": "root", "kind": "blocks" },
            "new_kind": true,
            "other_kinds": ["branches"],
        })
    );
    let same = tools.add_edge(ends(None, "root", "Blocks")).unwrap_err();
    assert_eq!(
        same,
        "\"Blocks\" already leads from \"Checkout\" to \"Shop\"."
    );
    let own = tools.add_edge(ends(None, "pay", "blocks")).unwrap_err();
    assert_eq!(own, "An edge can't lead to its own node.");
    let nobody = tools.add_edge(ends(None, "x", "blocks")).unwrap_err();
    assert!(nobody.ends_with("search_nodes lists them."), "{nobody}");

    let wrong = tools
        .remove_edge(ends(None, "root", "branches"))
        .unwrap_err();
    assert!(
        wrong
            .ends_with("Between them: \"blocks\" from pay to root, \"branches\" from root to pay."),
        "{wrong}"
    );
    let removed = json(tools.remove_edge(ends(None, "root", "blocks")));
    assert_eq!(removed["kind_gone"], true);
    assert_eq!(json(tools.undo())["undone"], "remove_edge");
    assert!(tools.load().unwrap().find_kind("blocks").is_some());
}

#[test]
fn a_known_kind_is_not_called_new() {
    let (_folder, tools) = tools();
    let added = json(tools.add_edge(ends(None, "root", "Branches")));
    assert_eq!(added["added"]["kind"], "branches");
    assert_eq!(added["new_kind"], Value::Null);
}

#[test]
fn renames_and_restyles_a_kind() {
    let (_folder, tools) = tools();
    let change = |kind: &str, name: Option<&str>, line| {
        let (kind, name) = (kind.into(), name.map(Into::into));
        let color = None;
        tools.edit_edge_kind(Parameters(ChangeKind {
            kind,
            name,
            line,
            color,
        }))
    };
    let changed = json(change(
        "branches",
        Some("leads to"),
        Some(LinePattern::DashDot),
    ));
    let expected =
        json!({ "kind": "leads to", "line": "dash-dot", "color": "rose", "nodes_changed": 1 });
    assert_eq!(changed, expected);
    let recolored = tools.edit_edge_kind(Parameters(ChangeKind {
        kind: "leads to".into(),
        name: None,
        line: None,
        color: Some(LineColor::Green),
    }));
    let expected =
        json!({ "kind": "leads to", "line": "dash-dot", "color": "green", "nodes_changed": 0 });
    assert_eq!(json(recolored), expected);
    assert_eq!(json(tools.undo())["undone"], "edit_kind");
    let gone = change("branches", None, Some(LinePattern::Dots)).unwrap_err();
    assert_eq!(
        gone,
        "There is no kind of edge called \"branches\". In use: leads to."
    );
    assert_eq!(json(tools.undo())["undone"], "edit_kind");
    assert!(tools.load().unwrap().find_kind("branches").is_some());
}

#[test]
fn pins_a_node_for_the_tree() {
    let (_folder, tools) = tools();
    let pin = |id: &str| Parameters(Program { id: id.into() });
    tools.pin_node(pin("root")).unwrap();
    assert!(tools.pin_node(pin("gone")).is_err());
    let local = LocalRunningState::load(&tools.project).unwrap();
    assert_eq!(local.pinned(), ["root"]);
    tools.unpin_node(pin("root")).unwrap();
    assert!(
        LocalRunningState::load(&tools.project)
            .unwrap()
            .pins
            .is_empty()
    );
}
