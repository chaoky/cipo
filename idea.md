# teia

A native desktop mind map of agents, notes and terminals. Agents are Claude Code sessions, and Rex keeps them and the terminals running.

**Building from this:** the mock-up, `ux-overview.html`, is right about what you see: rough behaviour, labels, sizes and line patterns. This document is right about everything behind it: states, storage and Claude's tools. The mock-up runs nothing, and its content is made up.

## Principles

1. **Everything is a node, and a node is a markdown file.** The project is plain text and works with git.
2. **Resting is free.** Only running nodes use a process. Opening a project or reading a summary starts no program. Only a summary that's still owed is written then.
3. **One set of rules.** The UI and Claude use the same commands, on the same state machine.

## Words

| Word | Meaning |
|---|---|
| Project | One folder of nodes and settings, open in one window |
| Followed kind | The kind of edge that the tree and the map show now |
| Root | A node that no edge of the followed kind leads to. Each kind has its own, and any number of them. Where edges only go round in a loop, its first node by title |
| Source, inside | For one kind: the node an edge comes from, and everything that can be reached from a node |
| Loose | A node without an edge of the followed kind |
| Sidebar | Search, the menu of edge kinds, the archive toggle, `New node` and the tree |
| Tree | The rows in the sidebar. It follows one edge kind at a time |
| Map, Focus | The two views: all nodes, or the selected node at full size |
| Edges table | The table docked under either view |

## Nodes

| Kind | What it is | File body |
|---|---|---|
| `agent` | A Claude Code conversation | Its summary, once it has one |
| `note` | Markdown text | The text |
| `terminal` | A Rex shell, such as a dev server. Never sleeps | None |

Any kind can have edges to any other. The file's name is the node's ID.

`.teia/nodes/7f3a.md`:

```md
+++
kind = "agent"
title = "Email receipts"
dir = "~/bike-shop"
version = 12
edges = [
  { to = "c81e", kind = "branches" },
  { to = "9d04", kind = "depends on" },
]
+++
## Where it stopped
The template is ready. **Nothing sends yet.**

## What's next
- [ ] Connect it once card payments work

## Decisions
- **Plain HTML, no images**, so receipts open in every mail app
```

- `dir` is copied from the node it's created from and can be changed, so many nodes can share a repo.
- `outdated = true` is only for agents. It marks a summary as older than its conversation.
- `version` goes up with each change. An edit names the version it was based on, so Claude and the user can't silently overwrite each other. The number alone would miss an edit by hand or a git checkout, so a version is written as `12-3fa9c1d2`: the number, for people, and a hash of the title, `dir` and text, which is what's compared. Edges don't count, so Claude adding a node doesn't get in the way of the user's typing. An edit replaces a note's whole text, and only notes have a text to edit.
- Edges are stored in the node they go out from, one per line, so git diffs stay small. Their order there is the order in the tree and on the map.
- **The header is TOML**, between `+++` lines as in Hugo and Zola. Comments in it are kept when teia saves. Text is always quoted, so an ID such as `1234` can't turn into a number. It's read into Rust types: an unknown field or kind is an error naming the file and line, never a guess. Edge kinds stay open, because users can add their own.
- **A mistake in `teia.toml`** stops nothing. teia uses the default settings, or in an open window the last good ones, and the bar says what's wrong. For every file, that's its name, the line and the reason, such as `teia.toml, line 18: "wavy" isn't a line pattern` or `teia.toml, line 1: max_working_agents must be a whole number, without quotes`.
- **Why not a graph format:** JSON Canvas needs a position and size for every node, and keeps a note's text in one JSON string, which diffs badly. PG Format fits nodes and edges, but not long markdown text. Both put the whole graph in one file, so parallel edits would collide.

**Why terminals don't sleep.** Measured on rex 1.0.1, an idle shell costs about 3 MB with the current fish setup, including Rex's share, and almost no CPU. A Claude Code session costs about 180 MB. Rex keeps the shell running when nobody is viewing it, so teia only has to disconnect its view.

## Edges

A kind of edge is stored as its name, and shown with a capital letter. These are the usual ones, but any name will do:

| Kind | Meaning |
|---|---|
| `branches` | The other node was started from this one |
| `groups` | Puts nodes from anywhere under one node, as a tag would |
| `depends on` | Needs another node's result, or needs it running |

- **All kinds work alike.** A kind is only a name and a line style, and no code may check for a particular one. The only one with a name in the code is `branches`, for when nobody has chosen: a project without edges, or a new node from Claude. A node can have several sources, and edges can form loops. Claude sees the name and direction through MCP and can use them as context.
- An edge has a direction and a kind, and nothing else. Two nodes can have several edges, but only one of each kind in each direction.
- **Direction:** an edge goes from the upper row in the tree to the lower one. A node points to what was started from it, a group to its members, and a node points to what it depends on.
- **New kinds:** typing a new name in the edges table creates one. It's deleted with its last edge, counting archived ones. You choose the line pattern and teia picks the colour: for a new kind, whichever of each is used least.
- **Looks** are stored in `teia.toml`, one section for each kind in use, as soon as the kinds change. Names and not colour codes, so every colour can be read, and a theme can change them. Comments in the file are kept.

  ```toml
  [edges."depends on"]
  line = "dashes"
  color = "lavender"
  ```

  - `line`: `solid`, `dashes`, `dash-dot`, `short-dashes`, `long-dashes`, `dense-dots`, `dash-two-dots`, `dots`.
  - `color`: `rose`, `lavender`, `orange`, `green`, `yellow`, `pink`, `blue`. Only by hand, for now.
- No two kinds can share a name, ignoring upper and lower case. Typing a name in use picks that kind. Renaming to one is refused, with the reason. A renamed kind stays the one that the tree follows.
- For background reading, a note or summary can link to a node in its text (`[Checkout](node:21bc)`). That is a link, not an edge.

**Groups instead of tags.** A group is an ordinary node, usually a note, with `groups` edges to its members. "Holiday sale" groups Stock sync, Email receipts and Opening hours banner, and its text holds the dates and tasks. A node in two groups appears under both. There is no separate tag.

## State machine

| Kind | States | Shown as |
|---|---|---|
| Agent | `asleep` → `starting` → `on` → `stopping` → `asleep` | Asleep; Working while starting and stopping; while `on`, what Rex reports |
| Terminal | `off`, `on` | Off; Idle at the prompt; Running while a command runs |
| Note | None | |

| Rex reports | Shown as |
|---|---|
| `working` | Working |
| `blocked`, `error` | Needs you. The hover tip shows the question or the error |
| `idle`, `done` | Idle |

### Starting and stopping

- **Opening a node in Focus starts it.** There is no start button. A new agent starts with an empty conversation, and a terminal with an empty shell.
- **An agent with a summary** shows the summary instead, and Resume is in the `…` menu. Resuming brings back the whole conversation, for as long as Claude Code keeps the transcript.
- **A sleeping agent without a summary** has Resume in the `…` menu too, for when it's asleep in an open Focus.
- **An agent that can't start** shows its summary, with Resume greyed out and the reason. It never gets a new conversation in place of one that's gone.
- **Sleep** is in the `…` menu of an agent that's on. It closes the agent at once, and the summary is written after that. Text that was typed but not sent would be lost, so then it's refused with the reason. A background shell counts as working.
- **An agent starts only when somebody asks**: by opening it, with Resume, or with `start_node`. One that goes to sleep while it's open in Focus, or is lost when Rex restarts, stays asleep.
- **A terminal** is `off` until first opened, and again after its shell exits or Rex restarts. Opening it gives a new shell in the same directory, with its saved output above.
- **Working and Running block Sleep, Archive and Delete.** Interrupt the agent or command first. This also means an agent can't stop, archive or delete itself, because it's working when it asks. Archive looks at everything inside the node too.
- **Limit:** `max_working_agents` in `teia.toml`, 9 by default. Only agents that are working count, not idle ones or those waiting for the user. It's a soft limit: teia helps to stay within it, but there can be more.
  - An agent can't send a message to one that isn't working yet, and is told why.
  - The pill in the bar shows how much of it is used.
  - The user can always type, and nothing that runs is ever stopped.
- **Closing teia** stops nothing. Rex keeps agents and terminals running, and teia reconnects when it opens again.

### Ways to start an agent

- **New** (default): an empty conversation. It can look up its source with `read_node`.
- **Fork**: a copy of the source agent's conversation (`claude --resume <id> --fork-session`).

### Summaries

- The summary is written once the agent is closed, by `teia summarise <node>`, a process that goes on when the window closes. It asks a fork (`claude -p --resume <id> --fork-session --no-session-persistence`, without tools, hooks or MCP servers), so the request stays out of the real conversation. The previous summary is part of the input, so older decisions are carried forward.
- It's markdown with fixed headings: About, Where it stopped, What's next, Decisions, Files. Decisions records what was chosen and why, which is the hardest part to recover later from the code. The first open item in What's next is shown in the hover tip.
- **A summary is owed** when there were turns since the last one. `teia turn`, a hook, notes each turn in `running.toml`. Without new turns, Sleep costs nothing.
- If writing fails, or the agent crashed, it's asleep all the same, the summary is marked `outdated`, and the hover tip says why. teia tries again the next time it opens, once for each summary, one after the other, while the transcript still exists. An answer that wasn't a summary, or one that took too long, was paid for, so teia doesn't try that again until the conversation goes on. Resume and then Sleep always tries again. A summary that's written but can't be saved is kept in `.local/summaries/`, and saved the next time without asking Claude again.
- **Each request costs something**, so only one is made for each try, however many windows and agents want it: whoever asks has to know which try came last.
- A new summary isn't saved if somebody has changed the text meanwhile, or if `/clear` has started another conversation. A new name or folder doesn't matter.
- Undo leaves summaries as they are.
- **Transcript expired.** Claude Code deletes old transcripts, after 30 days by default (`cleanupPeriodDays`). The agent then keeps only its summary. Resume and Fork are greyed out with `transcript expired`, and it can't receive messages. A new agent can still be started from its summary.
- teia checks for the transcript file each time it lists an agent's commands, so there is no expired state to store. A missing one only counts as a new conversation if teia has noted that nothing was said in it yet. On another computer, the reason shown is `transcript not on this computer`.

### Commands

The rules live in one core crate, with no Rex, Claude or UI code in it:

- `available(node)` lists the commands that are valid now. Menus and MCP replies are built from it.
- `apply(command, actor)` checks again, then returns the new state and the effects to run, or a refusal with a reason. It records who did it.
- What Rex reports comes in as events. They always win, because they have already happened.
- **Destructive** is whatever takes something away or replaces it: deleting, removing an edge, changing a kind of edge, moving and archiving, and Claude's edits of a node. Each of them shows a toast with Undo, whoever did it. Adding something isn't destructive, nor is what the user types or ticks, or an agent's summary. Moving and archiving don't exist yet.
- **Undo** covers all of those, and new edges too. A note that was made together with an edge goes with it. A new node isn't undone but deleted. The latest 100 can be undone one by one, also after a restart, and nothing else ends that. The user can undo anyone's change, Claude only its own. There's no redo.
  - **Only what the change touched is put back**: a title, a folder, a text, or single edges. So what was changed later stays, by whomever and also in the same file. If somebody has changed that very part since, it's refused, and no longer offered. The same goes if a node would lead to one that's gone, or a kind of edge would fall in two.
  - They're found in the change log, where each has a number, and undoing one names it. A missing or damaged log offers nothing.
  - Text that the user gave up with `Use theirs` or `Drop it` can be undone too. It was never in a file, so only until the window closes.
  - If a node comes back before its terminal is closed, it keeps the terminal. Once closing has begun, it comes back without. If a node is deleted while its program starts, the program is closed as soon as it has started.
- **Deleting** removes the node and its edges, and closes its process. Nodes that were only inside it become roots or loose. Undo brings an agent back asleep.

### Saved scrollback

Rex keeps scrollback only in memory, so teia saves it, in one compressed file per terminal.

- `.local/output/<this computer>/<id>.vt.zst` holds the screen and scrollback with colours (`terminal.format` as VT), the last 8 MiB of it. Input isn't saved separately, because the shell already echoes it.
- **When it's saved:** when output has been quiet for 2 seconds, at most once a minute, and every 5 minutes if it never is; when the shell exits; before teia closes a terminal or deletes its node; and when the window closes, for 3 seconds at most. A new file replaces the old one only once it's complete.
- **A terminal that isn't on the screen** tells teia only when a command starts or ends, because Rex has no event for output. While a command runs there, it's saved every 5 minutes.
- **A full-screen program** hides the history, so nothing is saved while one is open. If it's gone and its screen is still there, as after a dropped `ssh`, the bar says so.
- **If saving fails**, the bar says why until it works. A terminal that teia should close stays open, and its node isn't deleted. A shell that has ended can always be started again.
- **After a Rex restart**, Rex reopens each terminal as a blank default shell in the same directory. teia notices the new server `instance_id`, closes those blanks and marks the nodes `off`. Output since the last save is lost.
- Terminals are created with `exit.on_completion: false`, so output is still there to save when a shell exits. teia then closes the block, once the terminal isn't on the screen any more.
- **Opening it again** runs `teia replay`, which prints the saved output and a dim line, and then becomes the shell. So Rex has all of it as one history, and the next save too. While it's printing, `<id>.replaying` keeps half of it from replacing the file. If that never ends, such as when `teia` itself was removed, the bar says that the output can't be saved.
- **Without Rex**, Focus shows the saved output, to read, scroll and copy.
- **Claude** gets the last lines, 500 at most, only if it asks `read_node` for them with `lines`.
- **It can hold secrets**, so only the user can read the files. Git ignores no file that it already follows, and a cloned project can bring such files. So the folder is named after a hash of `/etc/machine-id`, which a project can't guess, and has its own `.gitignore`. Without a machine ID, teia keeps a random one in the user's state folder. It goes with its node, the next time teia opens after the deletion can no longer be undone.
- **Files outside that folder are never read.** Even so, only text, colours, spaces and web links are ever printed from a saved file. Everything else a terminal obeys is left out, and so is a file that's a link or unpacks to more than 16 MiB.
- **Agents don't need this.** Claude Code redraws the conversation when it resumes. After a Rex restart they go to `asleep`, unless Rex has already resumed Claude itself.

### Archive

An archived node is kept forever, uses no RAM and is read-only. Terminals keep their output, agents their summary and notes their text.

- Archiving takes a node and everything inside it, saves the history, then closes the processes. If saving fails, nothing is closed.
- **The archive isn't a separate structure.** Archived nodes keep their edges, so the tree shows them the same way as live ones, for any kind. Live nodes appear there, faded, only where an edge ties them to an archived one.
- **Restoring** a node brings back everything inside it. An edge comes back once both its nodes are live.
- **Deleting** follows the same rule as for live nodes: only that node goes.
- A restored agent can resume if its transcript hasn't expired. A restored terminal is `off`, with its old output.
- Blocks are closed with `undoable`, which only works for blocks in a window, so Rex keeps the live shell for about a minute and an immediate undo loses nothing. After that, undo works like Restore.

## Names

An agent's title and its Claude session name are the same thing, whichever side changes it.

- **teia to Claude:** teia's `SessionStart` and `UserPromptSubmit` hooks return the title as `sessionTitle`, which Claude Code documents as having the same effect as `/rename`. So a running agent gets the new name with its next prompt, and a sleeping one when it resumes. teia never types `/rename` into the terminal, because that could mix with unsent text.
- **Claude to teia:** hooks receive `session_title`. If you use `/rename`, the node's title follows at the next hook.
- teia stores the last name both sides agreed on, so it can tell which side changed. If both did, teia's title wins.

## Claude's tools

`teia mcp` is a subcommand of the same binary. teia passes the node's ID when it starts an agent, so the server knows who is calling.

| Group | Tools |
|---|---|
| Read | `search_nodes`, `read_node` |
| Change | `create_node` (also starts an agent), `edit_node` (title, text, directory), `delete_node`, `archive_node`, `restore_node`, `add_edge`, `remove_edge`, `edit_edge_kind`, `pin_node`, `unpin_node`, `undo` |
| Run | `start_node`, `stop_node` (sleeps an agent, or closes a shell) |
| Talk | `send_message`, `send_input` |

- Claude can do anything the UI can. Approval is left to Claude Code's permissions, which is why these are separate tools.
- **`edit_node`** needs the `version` that was read, and is refused if the node has changed since. Text is replaced as a whole, and only in notes.
- **`undo`** takes back the agent's own latest change, also if others have changed something since, and answers with what it was. If that can't be undone, such as a new node, it doesn't go further back. A program isn't started again.
- **`create_node` with an agent starts it**, without the window. It answers with the session ID, the session's name, and whether it's ready or waits for the user. The agent that asked then gives it work with Claude Code's own `SendMessage`, which takes the name as the address and needs the session to be running.
- **`delete_node`** also removes the edges that lead to the node, and closes its idle program. It can name the `version` it read, and is refused if the node has changed since. The file moves to `.local/trash/` first, and the program is closed after that. The answer says what the node was, and `still_open` if closing failed. `undo` brings it back.
- **Only failures are reported back.** A tool that answers without an error has worked, so agents don't check it. An agent that passes on work assumes it gets done, and the other one writes back only if it can't do it, or was asked for an answer. teia's instructions to every agent say so, and to change the map with these tools instead of its files.
- **teia's tools are loaded up front** (`alwaysLoad`), so an agent doesn't have to search for them first.
- **The limit is checked by a `PreToolUse` hook** on Claude Code's `SendMessage`, because those messages don't pass through teia. A receiver counts as working for the first 10 seconds, so that many messages sent at once can't all slip through.
- **Deleting keeps Claude Code's permission check**, which takes a few seconds in auto mode. It's rare, and archiving will be the usual way.
- `start_node` does what opening a node does, also for an agent with a summary, and answers like `create_node`. `stop_node` answers once the program is closed, and doesn't wait for the summary. `send_input` types and presses keys, so it needs care before being allowed. It can run a command, or answer another agent's permission prompt.
- **Messages** go to agents only. They wait in the receiver's inbox, labelled with the sender, and a hook adds them to its next prompt. So a sleeping or idle agent gets them when it's next used. They appear only in the receiver's transcript, not on the map, tree or menus.

## Interface

### Sidebar

- **Search** covers titles, notes and summaries. Every word has to be there, in any case and any order; accents count. Claude's `search_nodes` follows the same rules. Other rows and cards dim, collapsed rows holding a match open, Enter goes to the next match, Shift+Enter to the one before, and Escape clears it. It covers the tree that's open; if the archive also has matches, a row at the bottom leads there.
  - Typing brings the match that Enter goes to into view, and selects nothing. Enter selects it on the map, also from Focus, because opening each one would start its program. Ctrl+Shift+Space opens it.
  - Clearing puts everything back: what was collapsed, and the places of the tree and the map, unless the user has moved them. Once something was selected, that stays in view instead. A second Escape leaves the field.
  - All rows of a matching node stay bright, but Enter visits it once, at the row that lists what's inside it. The selected node never dims.
  - The New node menu and hiding the sidebar end the search. A note made in the edges table keeps it on, and isn't dim until the text changes.
- **The tree** follows the kind chosen in the menu. A node with several sources appears under each, but what's inside it is listed only where the map has its card, and an arrow on the other rows leads there. A loop stops where it meets itself, and nodes without that kind are listed under "No edges". When a node has several rows, the clicked one is selected and the others are lightly marked. Selected anywhere else, it's the row that lists what's inside it, and the tree scrolls there.
- **The archive toggle** swaps the tree for the archived nodes.
- **Pinned nodes** lead the tree for every kind, newest first. The pin is at the right of the row and shows on hover, so any node can be pinned. A top-level node moves up with everything inside it. One inside another also keeps its place, so nothing looks incomplete. Pins only affect the order of rows.

### New nodes

- **`New node`** adds an Agent, Note or Terminal without any edges. The `+` on a row adds one with an edge from that node, of the followed kind. So does dragging from a node's dot to empty map.
- The name is ready to edit straight away: in the row, or in the bar if the sidebar is hidden.
- A node added with `New node` starts pinned, and is unpinned by its first edit: its text, a message or a command. Renaming and new edges don't count. Pins set by the user stay until removed.
- Enter on the name of a node added with `New node` opens the edges table, ready to search for nodes.
- Adding a node or an edge never changes the kind the tree follows.

### Map and Focus

- **Map:** it's laid out by the followed kind. Each root is in the middle column with what's inside it on both sides, one tree below the other, and loose nodes are in rows at the bottom. A node has one card, at the first place that leads to it, and lines from all its sources. With nothing selected, it draws the followed kind. With a node selected, it highlights all of that node's edges, of every kind, and keeps the followed kind faint behind them.
- Clicking a card selects it, and clicking it again opens Focus. Clicking empty map deselects; panning doesn't. With nothing selected, the edges table and Focus are greyed out.
- **Focus holds only content.** No banners, buttons or separate input box. Above a sleeping agent's summary, or in place of a missing one, a few words say that it's asleep, why there's no summary, and where Resume is. The user types straight into the terminal, including answers to Claude's prompts.
- **One bar** for both views: the title, the `…` menu, a pill that fills up as agents work (`4/9`, and yellow past the limit, as in `11/9`), a counter that steps through nodes needing attention, and toggles for the sidebar, edges table and map. A toggle has a subtle background while its part is showing.
- **Problems** show in the bar as one line, worst first, such as Rex not running or a node that didn't start. Clicking it, or Enter on it, opens all of them in full. A problem with a node stays until that node opens or is deleted.
- **The `…` menu** is right after the title. Delete doesn't ask first, because it can be undone: it goes to the map and selects the node that led there. The menu is about the node it was opened for, and closes when another one gets selected.
- **A toast** at the bottom left tells about each destructive change, also one by Claude, with an Undo button: `"Checkout" removed the edge "Mail" to "Pay"`. If there are more within 8 seconds, it's about the latest and counts the others, as in `+4`. Undo takes back the one it names, and the toast goes on to the next. It goes after 8 seconds, but Ctrl+Z still takes back whatever was changed last, one by one. In a text field or a terminal, Ctrl+Z is theirs. Undo selects the node on the map, and doesn't open it. The keyboard goes there too from a row, a card or the toast, but not from where the user is typing. When a toast's text changes, its buttons do nothing for half a second, so that a click meant for the old one doesn't land on the new. The same goes for a menu whose items change.
- **In a narrow window**, up to 700 px, the tree is above the map or Focus instead of beside it, unless the window is lower than 600 px. The bar has two rows, with the title and problems in the second, and the counter shows only its number.

### Edges table

- It follows the selected node until closed. While it's open, the map keeps its zoom, however many rows there are. The selected card stays in view if it was, and another size of the window makes the map fit again, unless the user has moved it. A click beside its list of nodes or kinds closes the list, and also does what it does without the list. The toggle in the bar leaves the keyboard where it is, and Ctrl+Shift+E also puts the cursor in the search box for a node. Each row shows direction, kind and node, with a button to remove it. Hovering over a row highlights that edge on the map. Clicking the pattern changes it for that kind, and clicking the node selects it. When the rows change by themselves, clicks on them do nothing for half a second.
- **The last row adds an edge**, with search boxes for the kind and the node. Choosing a node adds the edge at once and leaves the cursor there for the next one. A new kind offers `Create "Blocks"`, with a pattern button beside it. A node name nobody has offers `Create note "Payments"`, which adds the note together with the edge.
- Text that was only typed is no kind yet: it has to be picked from the list, with Enter, Tab or a click. Otherwise a slip would make a new kind.
- A new edge goes out from the selected node, and the arrow flips it.
- The kind starts as the one the tree follows.
- **Node order** follows the tree: siblings first, then the same level, then the rest. For an incoming edge, nodes that already have outgoing edges of that kind come first. Nodes that already have this edge are left out.
- If the new edge is of the followed kind, its row in the tree is opened and briefly highlighted.
- For archived nodes, the table is read-only.

### Dragging

| Drag | Onto | Result |
|---|---|---|
| A row | A row | Moves that row's edge to the new source. Without one, or with Ctrl held, adds an edge |
| | Between rows | Sets its place among the edges of its source |
| A node's dot, on the map | A node | Opens a menu of kinds, and adds an edge |
| | Empty map | Opens the menu for a new node |

An edge can't lead to its own node, but edges can form a loop. Escape cancels. Clicking the dot opens the edges table. Alt and the arrow keys do the same as dragging: up and down reorder, right moves a node into the one above, left moves it out.

### Names and notes

- **Renaming:** double-click a name in the tree or the bar, or press F2. A single click in the tree only selects. A new node's name is ready to type. A kind of edge is renamed in the edges table. Enter or clicking elsewhere saves, and Escape cancels.
- **Notes and summaries** share one markdown view, with code blocks, checkboxes and links to nodes. Checkboxes in notes can be ticked without editing.
- **Editing a note:** double-click it, or press Enter or F2 when it has focus. The cursor lands on the line you clicked. Text is saved as you type, and Escape or clicking elsewhere leaves edit mode. If the note changes on disk while something is unsaved, the user chooses which text to keep. A save that fails is tried again every 10 seconds. Closing the window with unsaved text warns once.
- **Edit mode** shows the markdown source, lightly styled as in Emacs org mode, with the markers dimmed but visible. It uses one monospace size, and styling only changes colours, so it never moves the text.

### Rules everywhere

- **Actions that aren't possible** are greyed out, with the reason in the hover tip.
- **Hover tips instead of subtitles.** Cards, rows and the bar show the icon and name, and the icon's colour shows the status. The tip adds the status and the next step or latest output. Tips also open on keyboard focus. In a menu there's one only for an item that's greyed out. Only `Needs you` and the count on a collapsed node stay visible as text; in a row, they give way to its buttons on hover or when selected.
- **Labels** are short and the same everywhere: Resume, Sleep, Archive, Restore, Delete.
- Collapsing only changes the view.
- **Keyboard:** Ctrl+Shift+Space switches between Map and Focus. Ctrl+Shift+E opens the edges table, and closes it from inside. Ctrl+K goes to the search, also from a terminal, showing the sidebar if it's hidden. Escape stays with Claude Code while its terminal has focus. A click on a row or a card moves the keyboard there, or into what it opens in Focus if that can be typed in. If what has the keyboard disappears, the selected row or card gets it, so the shortcuts keep working.

## Storage

Everything teia keeps is in `.teia/`, inside the project's folder:

- `nodes/<id>.md`, one per node, and `teia.toml` for settings and the looks of edge kinds.
- `archive/<id>.md`: the files of archived nodes, moved out of `nodes/`.
- `.local/`, untracked: Claude and Rex session IDs, the last agreed session names, inboxes, pins, the change log, and compressed terminal output. Output can hold secrets, so it never goes in git. These only mean something on one machine.
- There is no daemon. The app and each `teia mcp` process lock the project, reload it, check the command, write atomically and unlock. Nobody holds the lock while waiting for Rex or Claude. The app watches the files, so Claude's changes show at once.
- `running.toml` is changed by the app and by each `teia mcp`, so a change starts from the file as it is, under the lock. The app reads it again when Rex reports on a terminal it doesn't know.
- **A change is never left half done.** It's first written whole to `.local/pending.json`, and that file goes once everything is in place. Whoever reads or changes the project next finishes an interrupted one. A file that somebody has edited since is left alone, and a deletion or a renamed kind is then taken back whole, so that no edge leads to a missing node, no program of a node that stays is closed, and no kind is left with two names. teia only accepts `teia.toml` and the files of nodes there, inside the project and not behind a link, because a cloned repo could bring a `pending.json` of its own.
- **The change log**, `.local/log.jsonl`, has one JSON object per change: when, who, what, and the exact text of each file before and after. At 8 MiB it becomes `log.old.jsonl`, and a new one starts. If a change can't be added, the user is told, and `.local/log.behind` is there until the next one is: meanwhile nothing can be undone, because the last one in the log isn't the latest.
- Whoever applied a command runs its effects. An effect is recorded before it runs, so the app can finish an interrupted one. For a program to close, that's `closing` in `running.toml`, which the app works through each time it connects or reads the project again, leaving out nodes that are back. Whoever closes one first takes it from its node, under the lock, and gives it back if closing fails. A program is never closed only because its node's file is missing: git may have switched to another branch.
- On startup, the app compares nodes with the sessions Rex really has, and corrects them.

## Stack

**Decided** on 2026-12-23, after the minimal version worked with real shells and with Claude Code: Rust, Slint 1.19 and Nix, following `../gymini-slint`: its devenv setup, generated-UI crate, network worker thread, headless tests and memory caps. Its patched `i-slint-core` isn't needed here.

**Rex and libghostty come first.** We only write what neither of them does.

Crates are split so that an edit rebuilds as little as possible. Only `ui` and `app` depend on Slint. In Cargo, `core` and `ui` are named `teia-core` and `teia-ui`, because a crate called `core` would shadow Rust's own.

| Crate | Role | Depends on |
|---|---|---|
| `core` | Nodes, rules, storage | |
| `rex` | Rex client | |
| `claude` | Starting Claude Code, hooks, summaries | `core` |
| `mcp-client` | Claude's tools: the MCP server behind `teia mcp` | `core`, `rex`, `claude` |
| `term` | Terminal state from `ghostty-vt`, drawn to images | |
| `ui` | Generated Slint code | |
| `app` | The window, and the `teia` binary with its subcommands | All of them |

| Need | Library |
|---|---|
| Window | Slint with winit and FemtoVG |
| Rex connection | `tokio` on one worker thread, `tokio-tungstenite` over Rex's Unix socket |
| MCP | `rmcp`, stdio server only |
| Node headers, `teia.toml` | `serde` and `toml`; `toml_edit` to keep comments when saving |
| Files | `notify` to watch, `tempfile` for atomic writes, the standard library's `File::lock`, `zstd` for scrollback |
| Search | In memory, no database |

**Terminals.** `ghostty-vt` (not the similar `libghostty-vt`) decodes Rex's snapshots. On Linux it builds from source with Zig 0.17, which Nix must supply along with the release files. Only the terminal in Focus is emulated. Its objects must stay on one thread, which passes finished pixels to the UI. It needs `GHOSTTY_RELEASE_DIR` pointing at two release files, which also makes the build work offline.

| Need | Who does it |
|---|---|
| Encoding keys, paste and mouse for the program's current modes | Rex, through `block.event` |
| Agent status and its message, running command, title, directory, exit code | Rex events |
| Terminal state, changed rows, selection, copy, scrolling, search, OSC 8 links | `ghostty-vt` |
| Drawing text: one image per row with `cosmic-text`, only for changed rows | `term` |
| Turning Slint's key events into Rex's, wheel steps, finding plain-text URLs | `app` |

- **Drawing is fast enough on the CPU.** In a release build, a full redraw of a dense 200x60 screen took 8.6 ms, and a three-row change under 0.5 ms. Slint showed the images pixel for pixel without a display.
- **Fonts:** `cosmic-text` doesn't read the system's choice for `monospace`, so `term` asks `fc-match`. Slint doesn't either, so note editing uses the same answer.
- **Block characters** need drawing as rectangles, and wide fallback glyphs need scaling, or gaps and overlaps show.
- **Keyboard:** Slint's key events have no physical key, numpad or input method (IME) support. Start with them. If that isn't enough, Slint's winit hook gives the raw events.

Markdown is parsed with `pulldown-cmark` into blocks. Slint's `StyledText` draws paragraphs, lists, links and inline code. As of 1.19 its changelog doesn't mention headings, code blocks or checkboxes, so those are drawn as separate elements. Slint's text input can't mix styles, so edit mode places a transparent input over a styled copy of the same text. The two line up exactly at scales 1, 1.25 and 1.5, as long as the copy changes nothing but colours. The field draws its cursor in its own see-through colour, so the editor draws one itself. A note over 8 kB is edited in one colour: a key took 57 ms at 20 kB with the copy, and 27 ms without.

## Version 1

1. **Terminal test: done.** A shell and Claude Code run in a real Slint window, with typing, resizing and reconnecting. A minimal version of every crate exists around it. It leaves out most of what follows: `Left out` below lists it.
2. **Core, and a map of notes.** Tree, edges, undo. Needs neither Rex nor Claude.
3. **Agents and terminals.** Open, sleep, resume, archive, status, summaries, the limit, Focus.
4. **Claude's tools and messages.**

**Later:** automatic sleep, git worktrees for parallel edits, a settings screen, free placement of nodes.

Automatic sleep could lose unsent text or background tasks. Both can be detected now: Rex reports the tasks, and teia reads the prompt from the screen, which another version of Claude Code could change. When it comes: after 30 idle minutes, unless the node is open.

### Left out of the minimal version

- Archive and Fork in the `…` menu, dragging, archive, searching the archive, and pins. With the archive, a kind's last edge has to be counted there too, and the edges table is read-only for archived nodes.
- Name syncing, messages, and every Claude tool but `search_nodes`, `read_node`, `create_node`, `edit_node`, `delete_node`, `add_edge`, `remove_edge`, `edit_edge_kind`, `start_node`, `stop_node` and `undo`.

### Still to test

- Slint: a real keyboard, with dead keys and an input method, also in the note editor.
- Claude Code: that `sessionTitle` replaces a name set with `/rename`, and that forks get their own name.
- Rex: the `error` text. `blocked` already arrives with a kind and a message, such as "trust this folder".

## Rex notes

Tested against rex 1.0.1.

- Control is a JSON WebSocket at `/api/control`. Terminal output is a binary WebSocket at `/api/data`. Status comes from OSC 7501.
- The control connection uses the subprotocol `rex.control.v1`: a hello, then `session.bootstrap` with `event_scope: "all"`, which block events need. The data connection uses `rex.data.terminal.v1` and a ticket from `data.connect`.
- A terminal stream is a binary snapshot (`GHOSTSNP`), then live output, with `rex1` markers for resizes, theme and exit. Decode it in steps: the visible screen is ready in under 1 ms, and an 8.9 MB history took 53 ms more. In 8 recordings the result matched Rex's own text exactly.
- Rex already answers the program's queries to the terminal, so drop the replies `ghostty-vt` produces.
- The server refuses more than 64 sessions by default, but allows 1024 blocks. So a map is one Rex session, with a window per running node, created with `session.new_window`. Blocks from `session.new_block` are in no window and can't be reopened after closing. A session holds 64 windows by default.
- A shell's startup files can attach it to tmux. Every terminal then shows the user's own session. Startup files usually skip this when `TMUX` is set, but Rex removes that variable, so teia starts shells through `/usr/bin/env TMUX=`. Agents start through a shell that isn't interactive, where this doesn't happen.
- `/clear` gives a conversation a new ID. teia starts Claude Code with a small plugin (`--plugin-dir`, written to `.local/claude-plugin/`) whose `SessionStart` hook runs `teia session` to save it. A plugin, because a user's `claude` may already pass `--settings`.
- Claude Code reports `working` for a whole turn, tools included, and `done` after it. While only a background shell is left, it's `working` with `1 shell still running`. It reports `idle` once it can take a prompt, and `blocked` while it asks whether to trust the folder.
- Block methods need `session_id` as well as `block_id`. `data.connect` needs that session attached first.
- A resize waits while another client owns the terminal. `session.own_block` with `mode: "take"` takes it over.
- In `block.event`, letters must be sent by name (`key_c`), or Ctrl+C does nothing. Each wheel event counts as one step, whatever its distance. In full-screen programs without mouse support the wheel sends nothing, so send arrow keys.
- If the folder to start a program in is missing, Rex uses the home folder without a word. teia checks it first.
- There's no event for output: only a client that streams a terminal knows that something was printed. `foreground` in its status tells when a command starts and ends.
- `terminal.format` returns everything in one answer unless `max_bytes` is sent. With it, the rest is read with `blob_read`. With `extra_modes`, the modes in front of the text tell whether a full-screen program is open. An 8 MiB history takes about 0.3 s.
- With `shell: "none"`, also set `login: false`, or some Nix programs fail to start.
