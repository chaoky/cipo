# Overnight ledger

Questions that came up while you slept, what a subagent recommended, what was done, and how to reverse it.

Paid prompts used: 0 of about 10.

## Decisions

Each one follows the subagent's recommendation unless it says otherwise.

### Reliability
A. **With a broken `teia.toml`, which limit do messages between agents use?** Done: the default of 9, even if you had
   set 3. The limit is soft, and the bar shows the mistake.
B. **A mistake in one node file still stops the window from opening.** Recommended: skip that node and report it.
   To do in the archive step, together with edges to missing nodes (5), because both change loading.

### Command core
1. **When does the window get Delete?** Options: with the `…` menu, or with undo. Done: with undo, so a slip can be taken back.
2. **What is a node's version?** Options: the plain number in `idea.md`, or the number plus a hash of title, folder and
   text. Done: number plus hash, because the number alone misses edits by hand and by git. Edges don't count. To
   reverse: compare only the number.
3. **Must `delete_node` name a version?** Done: optional, checked when given. `edit_node` requires it.
4. **How much of the change log is kept?** Done: two files of 8 MiB. Undo needs only the last entry.
5. **An edge to a missing node makes the whole project unreadable** (for example after a git merge). Done: unchanged for
   now; look again in the archive step, which changes loading anyway.
6. **Delete while Rex can't be reached?** Done: refused if the node has a saved terminal, as before.
7. **Should `read_node` say what can't be done to a node?** Done: not until sleep and archive exist.
8. **Teia drops comments in a node's header when it saves.** Done: fix with `toml_edit` in the note editing step.

9a. **May `.teia` itself be a symlink?** Done: allowed, since you may do that on purpose. Links inside it are refused.
9b. **An interrupted deletion that you then edited over is taken back.** Nobody is told; the node is simply still there.

### Editing and undo
9. **Does a second click on a tree row still open it?** `idea.md` and the mock-up both use double-click there to rename.
   Done: a click selects, a double-click renames, Enter opens. On the map, clicking again still opens. **This changes
   something you may be used to.** To reverse: open on the second click in `sidebar.slint`, and rename with F2 only.
10. **May `edit_node` change an agent's text?** Done: no, notes only, because an agent's text is its summary.
11. **Is Rename in the `…` menu?** Done: no, neither design has it. Double-click or F2 on the title.
12. **Enter after naming a new node** should open the edges table, which comes a step later. Done: returns to the row until
    the table exists.
13. **Saving while typing fills the change log** by about 10 kB per save of a 5 kB note. Done: accepted, the log is capped.
14. **Changing an agent's folder may break resuming its conversation.** Done: allowed. Checked with Claude Code 2.1.355:
    `--resume` works from any folder.

### Edges
15. **A shortcut for the edges table?** `idea.md` has none. Done: Ctrl+Shift+E, so it can be reached from a terminal.
16. **Colours in `teia.toml`: names or hex?** Done: seven names, because hex would allow unreadable colours.
17. **Can the user pick a kind's colour in the window?** Done: no, only in the file. `idea.md` says teia picks it.
18. **Can adding edges and changing kinds be undone?** `idea.md` lists only removing one. Done: yes, with Ctrl+Z.
19. **Two kinds that differ only in capitals** (after a hand edit or merge)? Done: both are shown, and renaming one into
    the other is refused.

### Sleep and resume
20. **Write summaries still owed when teia opens?** `idea.md` says so. Done: yes, one at a time, once per opening. **This
    can spend money without you asking**: 9 busy agents before a reboot means 9 requests. To reverse: only write
    them when an agent is put to sleep or retried.
21. **Unsent text in an agent's prompt: refuse Sleep, or save the text?** Done: refuse, and say why. Saving would lose
    pasted images and depends on an undocumented flag.
22. **Does an agent with only a background shell left count as working?** Done: yes, as Rex reports it.
23. **Which model writes summaries?** Done: the conversation's own. A long conversation is read at full price.
24. **Hold back a summary when the working limit is reached?** Done: no, it only counts in the pill.

## Blocked or unverified
