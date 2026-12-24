//! Which node the output of a terminal is saved for, and for how long.

use super::{lock, trash_file};
use crate::{
    Local, Project, Terminal, Verb,
    command::{Change, Write},
    files::teia_folder,
    output,
    undo::undoable,
};
use anyhow::Result;
use std::path::Path;

/// Saves what a node's terminal has printed, if that's still its terminal. `false` if it isn't, or if it's
/// still printing what was saved before. `server` is the Rex that said it: a restarted one can have an empty
/// shell with the same ID.
///
/// Hold [`Task::Output`](crate::locks::Task) from before asking Rex, or something older could come after this.
pub fn save_output(
    folder: &Path,
    node: &str,
    server: &str,
    terminal: &Terminal,
    vt: &str,
) -> Result<bool> {
    // Before the lock, because it takes a while.
    let packed = output::pack(folder, vt)?;
    let _lock = lock(folder)?;
    let local = Local::load(folder)?;
    let own = local.nodes.get(node).and_then(|own| own.terminal.as_ref());
    let is_its = local.rex == server && own == Some(terminal);
    if !is_its || output::is_replaying(folder, node) {
        return Ok(false);
    }
    output::place(folder, node, packed)?;
    Ok(true)
}

/// Removes the output of deleted nodes, once the deletion can't be undone. A file can also be missing because
/// git has switched to another branch, so only the trash says that a node was deleted.
pub fn tidy_outputs(folder: &Path) -> Result<()> {
    if !output::is_any(folder) {
        return Ok(());
    }
    let _lock = lock(folder)?;
    // The user is told of that anyway, and it stays for the next time.
    let Ok(project) = Project::read(folder) else {
        return Ok(());
    };
    let local = Local::load(folder)?;
    let undo = undoable(folder).filter(|latest| latest.did == Verb::Delete);
    output::tidy(folder, |node| {
        let archived = teia_folder(folder).join(format!("archive/{node}.md"));
        let is_there = project.get(node).is_some() || archived.exists();
        let can_come_back = undo.as_ref().is_some_and(|latest| latest.node == node);
        let running = local.nodes.get(node);
        let is_open = running.is_some_and(|running| running.terminal.is_some());
        !is_there && !can_come_back && !is_open && trash_file(folder, node).exists()
    })
}

/// Whether a new node would find the output of an older one with the same ID.
pub fn has_old_output(folder: &Path, before: &Project, change: &Change) -> bool {
    change.writes.iter().any(|write| match write {
        Write::Save(node) => before.get(&node.id).is_none() && output::exists(folder, &node.id),
        Write::Remove(_) => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Actor, Command, Edit, Programs,
        project::tests::sample,
        store::{self, Started, note_started, start_closing},
    };

    fn terminal(block: &str) -> Terminal {
        ("s".to_owned(), block.to_owned()).into()
    }

    /// With a terminal for each of these nodes, which is called the same.
    fn shop(nodes: &[&str]) -> tempfile::TempDir {
        let files: Vec<_> = nodes.iter().map(|id| (*id, "")).collect();
        let folder = sample(&files);
        for id in nodes {
            start(folder.path(), id, id);
        }
        folder
    }

    fn start(folder: &Path, id: &str, block: &str) {
        let started = Started {
            terminal: terminal(block),
            claude_session: None,
            is_new: false,
        };
        note_started(folder, id, started, |local| local.rex = "rex".into()).unwrap();
    }

    fn save(folder: &Path, id: &str, block: &str, text: &str) -> bool {
        save_output(folder, id, "rex", &terminal(block), text).unwrap()
    }

    fn saved(folder: &Path, id: &str) -> Option<String> {
        output::load(folder, id).unwrap()
    }

    fn change(folder: &Path, command: Command) -> store::Done {
        let done = store::change(folder, command, &Actor::User, &programs(folder));
        done.unwrap().unwrap()
    }

    fn programs(folder: &Path) -> Programs {
        let local = Local::load(folder).unwrap();
        let terminals = local.terminals().cloned();
        terminals.map(|t| (t, crate::Program::Resting)).collect()
    }

    fn delete(folder: &Path, id: &str) -> store::Done {
        let (node, seen) = (id.into(), None);
        change(folder, Command::Delete { node, seen })
    }

    #[test]
    fn only_the_terminal_that_a_node_has_now_is_saved_for_it() {
        let shop = shop(&["a", "b"]);
        let folder = shop.path();
        assert!(save(folder, "a", "a", "of a"));
        assert!(!save(folder, "a", "b", "of b"), "another node's");
        assert!(!save(folder, "gone", "a", "of a"));
        assert!(!save_output(folder, "a", "restarted", &terminal("a"), "$ ").unwrap());
        // Its answer took so long that the node has another one.
        start(folder, "a", "newer");
        assert!(!save(folder, "a", "a", "late"));
        assert_eq!(saved(folder, "a").as_deref(), Some("of a"));
        assert!(save(folder, "a", "newer", "of the newer one"));
        assert_eq!(saved(folder, "b"), None);
    }

    #[test]
    fn half_a_replay_does_not_replace_what_it_prints() {
        let shop = shop(&["a"]);
        let folder = shop.path();
        assert!(save(folder, "a", "a", "one\r\ntwo"));
        assert!(output::begin_replay(folder, "a").unwrap());
        assert!(!save(folder, "a", "a", "one"));
        assert_eq!(saved(folder, "a").as_deref(), Some("one\r\ntwo"));
        output::end_replay(folder, "a").unwrap();
        assert!(save(folder, "a", "a", "one\r\ntwo\r\nthree"));
    }

    #[test]
    fn a_deleted_node_keeps_its_output_until_that_is_final() {
        let shop = shop(&["a", "b", "c"]);
        let folder = shop.path();
        for id in ["a", "b", "c"] {
            assert!(save(folder, id, id, id));
        }
        let offer = delete(folder, "a").loaded.undo.unwrap();
        // It's being closed, and belongs to nobody then.
        let closing = start_closing(folder, &terminal("a")).unwrap().unwrap();
        assert!(!save(folder, "a", "a", "late"));
        closing.end(folder, true).unwrap();
        tidy_outputs(folder).unwrap();
        store::undo(folder, &offer, &Actor::User).unwrap().unwrap();
        tidy_outputs(folder).unwrap();
        assert_eq!(saved(folder, "a").as_deref(), Some("a"));

        delete(folder, "a");
        let b = store::load(folder)
            .unwrap()
            .project
            .get("b")
            .unwrap()
            .clone();
        change(
            folder,
            Command::Edit(Edit {
                node: "b".into(),
                seen: b.version(),
                title: Some("Bikes".into()),
                text: None,
                dir: None,
            }),
        );
        // Switching to another branch takes a file away too, but not to the trash.
        std::fs::remove_file(folder.join(".teia/nodes/c.md")).unwrap();
        tidy_outputs(folder).unwrap();
        assert_eq!(saved(folder, "a"), None);
        assert!(saved(folder, "b").is_some() && saved(folder, "c").is_some());

        // Its terminal couldn't be closed, so the next save would only bring it back.
        delete(folder, "b");
        tidy_outputs(folder).unwrap();
        assert!(saved(folder, "b").is_some());
    }

    #[test]
    fn a_new_node_does_not_get_the_output_of_an_old_one() {
        let shop = shop(&["a"]);
        let folder = shop.path();
        assert!(save(folder, "a", "a", "secret"));
        let project = Project::load(folder).unwrap();
        let node = |id: &str| Change {
            writes: vec![Write::Save(crate::Node {
                id: id.into(),
                ..project.get("a").unwrap().clone()
            })],
            ..Change::new(Verb::Create)
        };
        assert!(
            !has_old_output(folder, &project, &node("a")),
            "it's its own"
        );
        assert!(!has_old_output(folder, &project, &node("new")));
        let without = project.with_nodes(vec![]).unwrap();
        assert!(has_old_output(folder, &without, &node("a")));
    }
}
