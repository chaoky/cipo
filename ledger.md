# Overnight ledger

Questions that came up while you slept, what a subagent recommended, what was done, and how to reverse it.

Paid prompts used: 2 of about 10, both short Haiku ones for the sleep step: one to make a conversation that used a tool, one to
summarise it. Both worked. They left a transcript in `~/.claude/projects/-tmp-claude-1000-s-539340423341-scratchpad-step5-paid/`.

## Your decisions, 24 December

These replace the entries they name.

- **Cipó never messages your agents by itself.** Replaces 20, 24, 24a and 24b: no summaries when Cipó opens, and none written just because an
  agent goes to sleep. You ask for one with **Recap** in the `…` menu.
- **Recap uses the way Claude Code's agents message each other**, not typing and not a separate copy of the conversation.
- **Cipó never types into agents.** Settles 36 and 37: `send_input` isn't built at all.
- **No inbox for agents.** Replaces 35: `leave_message` isn't built.
- **Every destructive action shows a toast with Undo**, from the window or from Claude. Extends 14c and 18: saving a note's
  text no longer ends the offer.
- **Cipó doesn't save scrollback.** It uses only what Rex provides. Replaces 28, 29, 29a, 29b and 29c, and commit `5003886` gets reverted.
  "Delete anyway" isn't needed then. Archive won't save output either.
- **Archive has one rule for every node.** It takes the node and everything inside it, and terminals simply close. Restoring one
  gives a new shell in its folder. No special case or extra text for terminals.
- The second click in the tree (9) and Ctrl+K in a terminal (25) stay as they are. I suggested that, and you didn't object.

## Decisions

Each one follows the subagent's recommendation unless it says otherwise.

**Items B, 5 and 30 to 45 aren't built yet**, apart from 34a and 34b. There, "Done" means decided, so changing them costs nothing now.

### Reliability
A. **With a broken `cipo.toml`, which limit do messages between agents use?** Done: the default of 9, even if you had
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
8. **Cipó drops comments in a node's header when it saves.** Done: fix with `toml_edit` in the note editing step.

9a. **May `.cipo` itself be a symlink?** Done: allowed, since you may do that on purpose. Links inside it are refused.
9b. **An interrupted deletion that you then edited over is taken back.** Nobody is told; the node is simply still there.

### Editing and undo
9. **Does a second click on a tree row still open it?** `idea.md` and the mock-up both use double-click there to rename.
   Done: a click selects, a double-click renames, Enter opens. On the map, clicking again still opens. **This changes
   something you may be used to.** To reverse: open on the second click in `sidebar.slint`, and rename with F2 only.
10. **May `edit_node` change an agent's text?** Done: no, notes only, because an agent's text is its summary.
11. **Is Rename in the `…` menu?** Done: no, neither design has it. Double-click or F2 on the title.
12. **Enter after naming a new node** should open the edges table, which comes a step later. Done: it opens the table, since the
    edges step.
13. **Saving while typing fills the change log** by about 10 kB per save of a 5 kB note. Done: accepted, the log is capped.
14. **Changing an agent's folder may break resuming its conversation.** Done: allowed. Checked with Claude Code 2.1.355:
    `--resume` works from any folder.

14a. **Long notes were slow to type in.** Done: notes over 8,000 bytes are edited in one colour, which halves the time per key
    (20 kB: 57 to 27 ms, measured with software drawing). At 100 kB it's still slow, about 110 ms.
14b. **Retry a save that failed?** Done: yes, every 10 seconds, for texts. An unsaved name keeps its field open instead.

14c. **Your typing can end the offer to undo Claude's deletion**, because saving the note is a newer change and undo only covers
    the latest. Done: kept, as `idea.md` says "until the next change". The deleted file is still in the trash folder.
    If it annoys you, text saves could stop counting.
14d. **The undo toast lies over Focus** for 8 seconds instead of shrinking the terminal, so it can cover part of a prompt.

14e. **Ctrl+Z undoes whatever changed last**, even if Claude changed something just before you pressed it. Done: kept, as
    `idea.md` defines it.

### Edges
15. **A shortcut for the edges table?** `idea.md` has none. Done: Ctrl+Shift+E, so it can be reached from a terminal.
16. **Colours in `cipo.toml`: names or hex?** Done: seven names, because hex would allow unreadable colours.
17. **Can the user pick a kind's colour in the window?** Done: no, only in the file. `idea.md` says Cipó picks it.
18. **Can adding edges and changing kinds be undone?** `idea.md` lists only removing one. Done: yes, with Ctrl+Z.
19. **Two kinds that differ only in capitals** (after a hand edit or merge)? Done: both are shown, and renaming one into
    the other is refused.

19a. **A project with many cross-linked edges never finished opening**, because the tree listed every path to each node. Done:
    what's inside a node is listed once, where the map has its card. Its other places show an arrow that leads there.
    The cost: you can't unfold it under its second source.
19b. **You're renaming a kind while Claude renames it too.** Done: Cipó asks before your name replaces Claude's, as for nodes.

### Sleep and resume
20. **Write summaries still owed when Cipó opens?** `idea.md` says so. Done: yes, one at a time, once per opening. **This
    can spend money without you asking**: 9 busy agents before a reboot means 9 requests. To reverse: only write
    them when an agent is put to sleep or retried.
21. **Unsent text in an agent's prompt: refuse Sleep, or save the text?** Done: refuse, and say why. Saving would lose
    pasted images and depends on an undocumented flag.
22. **Does an agent with only a background shell left count as working?** Done: yes, as Rex reports it.
23. **Which model writes summaries?** Done: the conversation's own. A long conversation is read at full price.
24. **Hold back a summary when the working limit is reached?** Done: no, it only counts in the pill.

24a. **A cap on how many summaries are written when Cipó opens?** Done: no cap, but one at a time and once each per opening.
     See 20: this is the part that can spend money without you asking.

24b. **Which failed summaries are tried again by themselves?** Done: only those that probably cost nothing, such as no network.
     After a wrong answer or a timeout, Cipó waits for a new turn, or for Resume and then Sleep.
24c. **Agents from before this change have no note of whether they were ever used.** Done: if such an agent has no saved
     conversation, it shows as expired instead of quietly starting a new one. Make a new agent in that case.

### Search, saved output and archive
25. **Ctrl+K while in a terminal** opens search, as `idea.md` says. **You may notice**: it takes "delete to end of line"
    away from the shell and Claude Code.
26. **Should searching `acao` find `ação`?** Done: not yet. It's a small change if you want it.
26a. **A second Escape after searching** goes to the selected card, where Enter opens it. The design said the map's shortcuts;
     they work there too.
27. **Save a sleeping agent's terminal output?** Done: no, as `idea.md` says; its conversation is kept anyway.
28. **May Claude read a terminal's output?** Done: yes, through `read_node`, only when asked for and at most 500 lines.
29. **Save the output of busy terminals that aren't on screen?** Done: every 5 minutes, and when a command ends.
29a. **When does an ended terminal close in Rex?** Done: once its output is saved and it's off the screen, as `idea.md` says.
29b. **If a terminal's output can't be saved,** it isn't closed and its node isn't deleted; the bar says why.
29c. **A way on when output can never be saved** (full disk, or something in the way)? Open: the reviewer recommends a "Delete
     anyway" step for you, not for Claude. Waiting for your answer.
30. **Archiving a branch also takes nodes inside it that others lead to.** Done: yes, as `idea.md` says. The menu shows how
    many, and Undo brings them back.
31. **Undo for Restore?** Done: no, archive it again instead.
32. **Which edges does Claude's `archive_node` follow?** Done: `branches` unless it names another kind. The answer lists
    everything archived.
33. **A node whose file just broke** stays visible, greyed out. Otherwise Focus would close in the middle of a hand edit.
34. **Undoing an archive brings the still running shell back** only in the window, for terminals, within 60 seconds.

34a. **Where does the tree go in a narrow window?** Done: above the map at 700px and below, as in the mock-up, not laid over it.
34b. **After Undo, which node has the keyboard?** Done: the restored one, so Enter acts on what's selected.

### Pins, dragging, forks, tools and polish
35. **Claude's messages: Cipó's inbox, Claude Code's `SendMessage`, or both?** Done: both. `SendMessage` needs a running agent
    and starts a paid turn; the inbox reaches sleeping agents and starts nothing. Cipó's tool is called
    `leave_message` instead of `idea.md`'s `send_message`, so Claude doesn't mix them up.
36. **May Claude's `send_input` type into agents?** Done: no, stricter than `idea.md`. One agent could otherwise approve
    another's permission prompt. Also refused at password prompts and while you're typing there.
37. **`send_input` gets around your `Bash(…)` permission rules**, because it types into a shell. Can't be prevented: Claude
    Code's own permission check for the tool applies, and its description says so. To reverse: remove the tool.
38. **Alt+Left when the source is already at the top?** Done: refused, saying how to remove the edge instead.
39. **Moving a node into something inside it?** Done: refused. With Ctrl it's allowed, which adds an edge.
40. **A `move_edge` tool for Claude?** Done: no, add and remove are enough.
41. **What is a fork called?** Done: `<title> fork`.
42. **New shortcuts no design names:** Ctrl+Shift+O lists links, Ctrl+Shift+F searches the terminal.
43. **A terminal link whose text names a different site?** Done: Cipó asks first. Only http and https links open.
44. **A folder without a map, inside a project that has one?** Done: offers the one above, doesn't open it by itself.
45. **Two agents with the same title:** Claude Code renames the newer one, so messages could reach the wrong agent. This
    happens today. Done: Cipó gives each session a unique name, such as `New agent (7f3a)`.

## Slips

- The check script I wrote ran the formatter on your own checkout, not the worktree: the `treefmt` in this shell always points
  there. No contents changed (`git status` is clean), but 13 `.slint` files have new timestamps. It also means commits
  `5b9a8dc` to `f10f2d0` weren't format checked. Fixed at the edges step: the script now names the worktree,
  and the real `devenv test` passes.
- The run stopped at your 5-hour usage limit twice: during the edges step, until 6:50, and during the review of saved
  scrollback, in the late morning.
- The scout for steps 9 to 11 started a helper agent, which its instructions forbade. It stopped the helper and used nothing
  from it, but that may have used some of your Claude quota. It isn't in the paid prompt count above.

## Blocked or unverified

- Dead keys and input methods haven't been tried with a real keyboard. Please type `ã`, `ç` and `é` in a note.
- Deleting a node and undoing that in the instant its program starts may show "it was deleted" although it's back.
  Found by reading, not reproduced.
- The `→` on a repeated tree row, and patterned lines on a real graphics card, haven't been looked at.
- Unsent text in an agent's prompt is recognised from how Claude Code 2.1.355 draws its screen. If a later version looks different,
  Sleep may close an agent without warning about unsent text.
- A summary refused because someone changed its text meanwhile was paid for, and is still tried again at the next opening.
- A line on the map can pass behind a card and look as if it starts there. Left as it is.
- A command running out of sight has its output saved every 5 minutes, so a crash of Rex can lose that much. Nothing is saved
  while a full-screen program is open.
- A cloned project that already tracks `running.toml`, the change log or the trash in `.cipo/.local/` would show Cipó's changes to them
  in git, because ignore rules don't apply to tracked files. That was so before this run for `running.toml` and the trash.
