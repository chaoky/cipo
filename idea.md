# Cipó

A native desktop mind map of agents, notes and terminals. Agents are Claude Code sessions, and Rex keeps them and the terminals running.

**Building from this:** the mock-up, `ux-overview.html`, is right about what you see: rough behaviour, labels, sizes and line patterns. This document is right about everything behind it: states, storage and Claude's tools. The mock-up runs nothing, and its content is made up.

## Principles

1. **Everything is a node, and a node is a markdown file.** The project is plain text and works with git.
2. **Resting is free.** Only running nodes use a process. Opening a project or reading a recap starts no program.
3. **One set of rules.** The UI and Claude use the same commands, on the same state machine.

## Words

| Word | Meaning |
|---|---|
| Project | One folder of nodes and settings, open in one window. The window can open another one in its place |
| Followed kind | The kind of edge that the tree and the map show now |
| Root | A node that no edge of the followed kind leads to. Each kind has its own, and any number of them. Where edges only go round in a loop, its first node by title |
| Source, inside | For one kind: the node an edge comes from, and everything that can be reached from a node |
| Loose | A node without an edge of the followed kind |
| Sidebar | Search, the menu of edge kinds, the archive toggle, `New node`, and a section for each project with the tree of the open one |
| Tree | The rows in the sidebar. It follows one edge kind at a time |
| Map, Focus | The two views: all nodes, or the selected node at full size |
| Edges table | The table docked under either view |

## Nodes

| Kind | What it is | File body |
|---|---|---|
| `agent` | A Claude Code conversation | Its recap, once it has one |
| `note` | Markdown text | The text |
| `terminal` | A Rex shell, such as a dev server. Never sleeps | None |

Any kind can have edges to any other. The file's name is the node's ID.

`.cipo/nodes/7f3a.md`:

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
- `version` goes up with each change. An edit names the version it was based on, so Claude and the user can't silently overwrite each other. The number alone would miss an edit by hand or a git checkout, so a version is written as `12-3fa9c1d2`: the number, for people, and a hash of the title, `dir` and text, which is what's compared. Edges don't count, so Claude adding a node doesn't get in the way of the user's typing. An edit replaces the whole text. The user can edit a note's, and Claude an agent's too. Terminals have none.
- Edges are stored in the node they go out from, one per line, so git diffs stay small. Their order there is the order in the tree and on the map.
- **The header is TOML**, between `+++` lines as in Hugo and Zola. Comments in it are kept when Cipó saves. Text is always quoted, so an ID such as `1234` can't turn into a number. It's read into Rust types: an unknown field or kind is a mistake in that file, never a guess. Edge kinds stay open, because users can add their own.
- **A mistake in one file never stops the others.** Cipó never writes to a node's file that it can't read, whether that's a typo, a git conflict, no permission or a file that isn't UTF-8. It doesn't move or delete it either, gives its ID to no new node, and doesn't close its program. Every command that needs the node is refused with the mistake as the reason. In an open window the node stays as it last was, also in Focus, and text typed there is saved once the file is fixed. When Cipó opens with the mistake, the node isn't shown until then.
- **An edge that leads nowhere** stays in its file and isn't drawn: to a missing node, as after a git merge, to its own node, or there twice. The bar tells, as in `pay.md: there is no node "7f3a"`, and the edges table has it as `Missing: 7f3a`, to remove it. If the node comes back, so does the edge. Cipó never makes one itself. If a node was deleted while a broken file led to it, that shows once the file is fixed.
- **A mistake is told once the files have been the same for a second**, because an editor may still be saving. It goes as soon as it's fixed.
- **A mistake in `cipo.toml`** stops nothing either. Cipó uses the default settings, or in an open window the last good ones, and the bar says what's wrong. For every file, that's its name, the line and the reason, such as `cipo.toml, line 18: "wavy" isn't a line pattern` or `cipo.toml, line 1: max_working_agents must be a whole number, without quotes`.
- **Why not a graph format:** JSON Canvas needs a position and size for every node, and keeps a note's text in one JSON string, which diffs badly. PG Format fits nodes and edges, but not long markdown text. Both put the whole graph in one file, so parallel edits would collide.

**Why terminals don't sleep.** Measured on rex 1.0.1, an idle shell costs about 3 MB with the current fish setup, including Rex's share, and almost no CPU. A Claude Code session costs about 180 MB. Rex keeps the shell running when nobody is viewing it, so Cipó only has to disconnect its view.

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
- **New kinds:** typing a new name in the edges table creates one. It's deleted with its last edge, counting archived ones. You choose the line pattern and Cipó picks the colour: for a new kind, whichever of each is used least.
- **Looks** are stored in `cipo.toml`, one section for each kind in use, as soon as the kinds change. Names and not colour codes, so every colour can be read, and a theme can change them. Comments in the file are kept.

  ```toml
  [edges."depends on"]
  line = "dashes"
  color = "lavender"
  ```

  - `line`: `solid`, `dashes`, `dash-dot`, `short-dashes`, `long-dashes`, `dense-dots`, `dash-two-dots`, `dots`.
  - `color`: `rose`, `lavender`, `orange`, `green`, `yellow`, `pink`, `blue`. Picked from the colour beside the pattern in the edges table, or in the settings, which open from the gear at the foot of the sidebar or with Ctrl+comma.
- **Colours of the window:** chosen in settings, where a pick takes effect at once. Like Obsidian, Cipó follows the light or dark setting of the system, unless the user picks light or dark. A system that says neither, as many Linux desktops do, keeps it dark. Appearance is personal, so the choice is `color_theme` in `.local/running.toml` (`light` or `dark`; following the system is left out), not in `cipo.toml`. Each colour name, those of edges included, has a light and a dark value. Terminals stay dark in both, because the programs in them pick their colours for a dark background.
- No two kinds can share a name, ignoring upper and lower case. Typing a name in use picks that kind. Renaming to one is refused, with the reason. A renamed kind stays the one that the tree follows.
- For background reading, a note or recap can link to a node in its text (`[Checkout](node:21bc)`). That is a link, not an edge.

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
- **An agent with a recap** shows the recap instead, and Resume is in the `…` menu. Resuming brings back the whole conversation, for as long as Claude Code keeps the transcript.
- **A sleeping agent without a recap** has Resume in the `…` menu too, for when it's asleep in an open Focus.
- **An agent that can't start** shows its recap, with Resume greyed out and the reason. It never gets a new conversation in place of one that's gone.
- **Sleep** is in the `…` menu of an agent that's on. It only closes the agent. Text that was typed but not sent would be lost, so then it's refused with the reason. A background shell counts as working.
- **An agent starts only when somebody asks**: by opening it, with Resume, or with `start_node`. One that goes to sleep while it's open in Focus, or is lost when Rex restarts, stays asleep.
- **A terminal** is `off` until first opened, and again after its shell exits or Rex restarts. Opening it gives a new shell in the same directory.
- **Working and Running block Sleep, Archive and Delete.** Interrupt the agent or command first. This also means an agent can't stop, archive or delete itself, because it's working when it asks. Archive looks at everything inside the node too. Text that was typed in an agent but not sent blocks Sleep, Archive and Delete as well, because undo can't bring it back.
- **Limit:** `max_working_agents` in `cipo.toml`, 9 by default. Only agents that are working count, not idle ones or those waiting for the user. It's a soft limit: Cipó helps to stay within it, but there can be more.
  - An agent can't send a message to one that isn't working yet, and is told why.
  - The pill in the bar shows how much of it is used.
  - The user can always type, and nothing that runs is ever stopped.
- **Closing Cipó** stops nothing. Rex keeps agents and terminals running, and Cipó reconnects when it opens again.

### Ways to start an agent

- **New** (default): an empty conversation. It can look up its source with `read_node`.
- **Fork**: a copy of the source agent's conversation (`claude --resume <id> --fork-session`).

### Recap

- **Recap** is in the `…` menu of an agent that's on, as soon as its Claude Code can take messages. Cipó sends the agent a message that asks it to write one into its node, so it costs one turn, and shows in the conversation. Sleep never asks for one.
- **Nothing else is ever sent to an agent**, and nothing that Cipó does by itself costs a request: not opening a project, Sleep, Resume, or closing the window.
- The message goes to the socket where Claude Code takes messages from other sessions, not into the terminal. An agent that's working reads it at its next step. The `SessionStart` hook tells Cipó where the socket is, and `/clear` tells it again.
- **Cipó checks the socket each time.** It has to be the user's own, and the program that listens there has to be the one that Cipó started for this node. The name of a socket is only a process number, so another session could have it by now.
- If the message can't be handed over, the bar says so. Claude Code never answers on that socket, so Cipó can't tell whether the agent does it. The terminal shows that.
- A recap is markdown with fixed headings: About, Where it stopped, What's next, Decisions, Files. Decisions records what was chosen and why, which is the hardest part to recover later from the code. The first open item in What's next is shown in the hover tip.
- The agent saves it with `edit_node`, like any other edit: there's a toast with Undo.
- **Transcript expired.** Claude Code deletes old transcripts, after 30 days by default (`cleanupPeriodDays`). The agent then keeps only its recap. Resume and Fork are greyed out with `transcript expired`, and it can't receive messages. A new agent can still be started from its recap.
- Cipó checks for the transcript file each time it lists an agent's commands, so there is no expired state to store. A missing one only counts as a new conversation if Cipó has noted that nothing was said in it yet. On another computer, the reason shown is `transcript not on this computer`.

### Commands

The rules live in one core crate, with no Rex, Claude or UI code in it:

- `available(node)` lists the commands that are valid now. Menus and MCP replies are built from it.
- `apply(command, actor)` checks again, then returns the new state and the effects to run, or a refusal with a reason. It records who did it.
- What Rex reports comes in as events. They always win, because they have already happened.
- **Destructive** is whatever takes something away or replaces it: deleting, removing an edge, changing a kind of edge, moving and archiving, and Claude's edits of a node. Each of them shows a toast with Undo, whoever did it. Adding something isn't destructive, nor is what the user types or ticks. Neither is restoring, which archiving again takes back. Moving doesn't exist yet.
- **Undo** covers all of those, and new edges too. A note that was made together with an edge goes with it. A new node isn't undone but deleted. The latest 100 can be undone one by one, also after a restart, and nothing else ends that. The user can undo anyone's change. Claude can only undo its own, and not after a later one of these to the same node, because that may have been the user's choice. There's no redo.
  - **Only what the change touched is put back**: a title, a folder, a text, or single edges. So what was changed later stays, by whomever and also in the same file. If somebody has changed that very part since, it's refused, and no longer offered. The same goes if a node would lead to one that's gone, or a kind of edge would fall in two. An edge that led nowhere before the change does so again. While a file is broken, what would change it isn't offered.
  - They're found in the change log, where each has the time it was made as its ID, and undoing one names it. A missing or damaged log offers nothing.
  - Text that the user gave up with `Use theirs` or `Drop` can be undone too. It was never in a file, so only while its toast is there.
  - If a node comes back before its terminal is closed, it keeps the terminal. Once closing has begun, it comes back without. If a node is deleted while its program starts, the program is closed as soon as it has started.
- **Deleting** removes the node and its edges, and closes its process. Nodes that were only inside it become roots or loose. Undo brings an agent back asleep.

### Scrollback

Cipó saves none. It shows what Rex keeps: about 64 MiB per terminal, in memory, also while Cipó is closed.

- Terminals are created with `exit.on_completion: false`, so when a shell exits, its output stays until a new shell is started there.
- **After a Rex restart**, Rex reopens each terminal as a blank default shell in the same directory. Cipó notices the new server `instance_id`, closes those blanks and marks the nodes `off`. The output is gone.
- Claude Code redraws an agent's conversation when it resumes. After a Rex restart they go to `asleep`, unless Rex has already resumed Claude itself.

### Archive

An archived node is kept forever, uses no RAM and is read-only. Agents keep their recap and notes their text. Terminals simply close.

- **Archiving** takes a node and everything inside it, by the kind that the tree follows, then closes their programs. Claude's tools name the kind, or it's `branches`. If anything inside is working, or has text that wasn't sent, nothing is archived.
- **The archive isn't a separate structure.** Archived nodes keep their edges, so the tree shows them the same way as live ones, for any kind. Live nodes appear there, faded, only where an edge ties them to an archived one. The map and the edges table of a live node leave out archived ones.
- **Restoring** a node brings back everything inside it, by the kind that the tree follows, and starts nothing. An edge comes back once both its nodes are live. It never replaces a file: with one in the way, nothing is restored.
- **Deleting** follows the same rule as for live nodes: only that node goes.
- A restored agent can resume if its transcript hasn't expired. A restored terminal is `off`, and gets a new shell when it's opened.
- Undoing an archiving works like Restore, also right after it. It's refused if one of the nodes has changed place since.
- Git can move files in and out of the archive too. A node with a file in both places counts as live, and the archived file is told as a mistake.

## Names

An agent's title and its Claude session name are the same thing, whichever side changes it.

- **Cipó to Claude:** Cipó's `SessionStart` and `UserPromptSubmit` hooks return the title as `sessionTitle`, which Claude Code documents as having the same effect as `/rename`. So a running agent gets the new name with its next prompt, and a sleeping one when it resumes. Cipó never types `/rename` into the terminal, because that could mix with unsent text.
- **Claude to Cipó:** hooks receive `session_title`. If you use `/rename`, the node's title follows at the next hook.
- Cipó stores the last name both sides agreed on, so it can tell which side changed. If both did, Cipó's title wins.

## Claude's tools

`cipo mcp` is a subcommand of the same binary. Cipó passes the node's ID when it starts an agent, so the server knows who is calling.

| Group | Tools |
|---|---|
| Read | `search_nodes` (also tells the mistakes in the files), `read_node` |
| Change | `create_node` (also starts an agent), `edit_node` (title, text, directory), `delete_node`, `archive_node`, `restore_node`, `add_edge`, `remove_edge`, `edit_edge_kind`, `pin_node`, `unpin_node`, `undo` |
| Run | `start_node`, `stop_node` (sleeps an agent, or closes a shell) |
| Talk | Claude Code's own `SendMessage` |

- Claude can do anything the UI can. Approval is left to Claude Code's permissions, which is why these are separate tools.
- **`edit_node`** needs the `version` that was read, and is refused if the node has changed since. Text is replaced as a whole, in notes and agents. An agent without a conversation can't get one yet: a text alone means that its conversation is on another computer. That's how an agent saves its recap.
- **`undo`** takes back the agent's own latest change, also if others have changed something since, and answers with what it was. If that can't be undone, such as a new node, it doesn't go further back. A program isn't started again.
- **`create_node` with an agent starts it**, without the window. It answers with the session ID, the session's name, and whether it's ready or waits for the user. The agent that asked then gives it work with Claude Code's own `SendMessage`, which takes the name as the address and needs the session to be running.
- **`archive_node` and `restore_node`** take everything inside the node along, and `undo` takes an archiving back. `search_nodes` tells how many matches the archive has, and looks there when asked. The other tools that change or start something refuse an archived node.
- **`delete_node`** also removes the edges that lead to the node, and closes its idle program. It can name the `version` it read, and is refused if the node has changed since. The file moves to `.local/trash/` first, and the program is closed after that. The answer says what the node was, and `still_open` if closing failed. `undo` brings it back.
- **Only failures are reported back.** A tool that answers without an error has worked, so agents don't check it. An agent that passes on work assumes it gets done, and the other one writes back only if it can't do it, or was asked for an answer. Cipó's instructions to every agent say so, and to change the map with these tools instead of its files.
- **Cipó's tools are loaded up front** (`alwaysLoad`), so an agent doesn't have to search for them first.
- **The limit is checked by a `PreToolUse` hook** on Claude Code's `SendMessage`, because those messages don't pass through Cipó. A receiver counts as working for the first 10 seconds, so that many messages sent at once can't all slip through.
- **Deleting keeps Claude Code's permission check**, which takes a few seconds in auto mode. It's rare, and archiving is the usual way.
- `start_node` does what opening a node does, also for an agent with a recap, and answers like `create_node`. `stop_node` answers once the program is closed.
- **Cipó never types into an agent**, and the only message of its own is the one that the user sends with Recap. Agents use Claude Code's `SendMessage`.

## Interface

### Sidebar

- **Search** covers titles, notes and recaps. Every word has to be there, in any case and any order; accents count. Claude's `search_nodes` follows the same rules. Other rows and cards dim, collapsed rows holding a match open, Enter goes to the next match, Shift+Enter to the one before, and Escape clears it. It covers the tree that's open; if the archive also has matches, a row at the bottom leads there.
  - Typing brings the match that Enter goes to into view, and selects nothing. Enter selects it on the map, also from Focus, because opening each one would start its program. Ctrl+Shift+Space opens it.
  - Clearing puts everything back: what was collapsed, and the places of the tree and the map, unless the user has moved them. Once something was selected, that stays in view instead. A second Escape leaves the field.
  - All rows of a matching node stay bright, but Enter visits it once, at the row that lists what's inside it. The selected node never dims.
  - The New node menu and hiding the sidebar end the search. A note made in the edges table keeps it on, and isn't dim until the text changes.
- **The tree** follows the kind chosen in the menu. A node with several sources appears under each, but what's inside it is listed only where the map has its card, and an arrow on the other rows leads there. A loop stops where it meets itself, and nodes without that kind are listed under "No edges". When a node has several rows, the clicked one is selected and the others are lightly marked. Selected anywhere else, it's the row that lists what's inside it, and the tree scrolls there.
- **The archive toggle** swaps the tree for the archived nodes. Opening one there shows its text or recap in Focus, to read. Its menu has Restore and Delete.
- **A section for each project on this computer**, in the order of their names, so each one stays where it was whichever is open: every project with a map that was opened here, and every map that the folder chosen in the settings holds, a few folders deep. The open project's section holds the tree, and its header hides it, to get to the sections below a long one; a search shows it again. Another project's section opens to show its tree, as its own window would, and a click on a row opens that project in this window with that node selected. Its header's buttons, on hover, open the project with nothing selected or take it out of the sidebar, which leaves its files alone; opening it again brings it back.
  - Opening another project only changes what the window shows. Programs keep running, as when a window closes. It's refused while something typed isn't saved.
  - A project whose folder is gone, as on a drive that isn't there, is left out but kept in the list. A folder opened by mistake is listed only once its map has a node.
  - Another project's tree is read when its section opens, and again when the window opens another project or the scanned folder changes. It isn't followed as the open one is.
- **Pinned nodes** lead the tree for every kind, newest first, flat: one row each, showing nothing inside them. A line almost the tree's whole width sets them apart from the rest. The pin is at the right of the row and shows on hover, so any node can be pinned. A pinned node shows nowhere else in the tree: the rest is worked out without it, so a node that only a pinned one leads to is a root, or under `No edges`.

### New nodes

- **`New node`** adds an Agent, Note or Terminal without any edges. The `+` on a row adds one with an edge from that node, of the followed kind. So does dragging from a node's dot to empty map.
- The name is ready to edit straight away: in the row, or in the bar if the sidebar is hidden.
- A node added with `New node` starts pinned, and is unpinned by its first edit: its text, a message or a command. Renaming and new edges don't count. Pins set by the user stay until removed.
- Enter on the name of a node added with `New node` opens the edges table, ready to search for nodes.
- Adding a node or an edge never changes the kind the tree follows.

### Map and Focus

- **Map:** it's laid out by the followed kind. Each root is in the middle column with what's inside it on both sides, one tree below the other, and loose nodes are in rows at the bottom. A node has one card, at the first place that leads to it, and lines from all its sources. With nothing selected, it draws the followed kind. With a node selected, it highlights all of that node's edges, of every kind, and keeps the followed kind faint behind them.
- Clicking a card selects it, and clicking it again opens Focus. Clicking empty map deselects; panning doesn't. With nothing selected, the edges table and Focus are greyed out.
- **Focus holds only content.** No banners, buttons or separate input box. A sleeping agent shows its recap alone. Only without one, `Asleep.` stands there, or if it can't resume, why. The user types straight into the terminal, including answers to Claude's prompts.
- **One bar** for both views: the title, the `…` menu, a pill that fills up as agents work (`4/9`, and yellow past the limit, as in `11/9`), a counter that steps through nodes needing attention, and toggles for the sidebar, edges table and map. A toggle has a subtle background while its part is showing.
- **Problems** show in the bar as one line, worst first, such as Rex not running or a node that didn't start. Clicking it, or Enter on it, opens all of them in full. A problem with a node stays until that node opens or is deleted.
- **The `…` menu** is right after the title. Delete doesn't ask first, because it can be undone: it goes to the map and selects the node that led there. The menu is about the node it was opened for, and closes when another one gets selected.
- **A toast** at the bottom left tells about each destructive change, also one by Claude, with an Undo button: `"Checkout" removed "Mail" → "Pay"`. If there are more within 8 seconds, it's about the latest and counts the others, as in `+4`. Undo takes back the one it names, and the toast goes on to the next. Nothing says that it worked. It goes after 8 seconds. Ctrl+Z does what the visible toast names. Without one, it first shows the toast for the latest change, because that can be old and out of sight, and the next press undoes it. In a text field or a terminal, Ctrl+Z is theirs. Undo selects the node on the map, and doesn't open it. The keyboard goes there too from a row, a card or the toast, but not from where the user is typing. When a toast's text changes, its buttons do nothing for half a second, so that a click meant for the old one doesn't land on the new. The same goes for a menu whose items change.
- **In a narrow window**, up to 700 px, the tree is above the map or Focus instead of beside it, unless the window is lower than 600 px. The bar has two rows, with the title and problems in the second, and the counter shows only its number.

### Edges table

- It follows the selected node until closed. While it's open, the map keeps its zoom, however many rows there are. The selected card stays in view if it was, and another size of the window makes the map fit again, unless the user has moved it. A click beside its list of nodes or kinds closes the list, and also does what it does without the list. The toggle in the bar leaves the keyboard where it is, and Ctrl+Shift+E also puts the cursor in the search box for a node. Each row shows direction, kind and node, with a button to remove it. Hovering over a row highlights that edge on the map. Clicking the pattern changes it for that kind, and clicking the node selects it, unless it's missing. When the rows change by themselves, clicks on them do nothing for half a second.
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
| A row | Between rows | Moves its edge to that place. Up and down pick the line; moving sideways picks the level, from the row below the line's to one deeper than the row above it. Without an edge, or with Ctrl held, adds an edge there |
| | The top level | Moved all the way left: its edge goes, and it's pinned, as `New node` pins a new node |
| A pinned row | Between rows in the tree | Unpinned, with an edge there. With Ctrl, it stays pinned too |
| A node's dot, on the map | A node | Opens a menu of kinds, and adds an edge |
| | Empty map | Opens the menu for a new node |
| A card, on the map | Anywhere | It stays there, on this computer only. Near another card, it lines up with it, or sits one row or column from it, as on Obsidian's Canvas. With Shift held, it doesn't line up; Ctrl is for adding, as on rows. It never comes to rest over another card: it moves to the nearest free place, and so does a placed card that the layout grows under. While it's dragged, the card itself follows the pointer, lining up as it goes; held over another card, a yellow outline shows the free place where it will come to rest. **Back to layout** in its menu puts it back, with a toast to undo it |

While a row is dragged, the tree shows where it would land as a line between rows, indented to the level it would take. A drop that would change nothing shows no line. Rows under `No edges` drag like the others. Held near the tree's top or bottom edge, a dragged row scrolls the tree, and Escape cancels the drag.

While a node's dot or a card is dragged, holding it near an edge of the map scrolls the map, faster the closer it is, as far as the map goes. So a card out of view can still get an edge, and a card can be placed out of view. An edge can't lead to its own node, but edges can form a loop. Escape cancels. Clicking the dot opens the edges table. Alt and the arrow keys do the same as dragging: up and down reorder, right moves a node into the one above, left moves it out.

### Names and notes

- **Renaming:** double-click a name in the tree or the bar, or press F2. A single click in the tree only selects. A new node's name is ready to type. A kind of edge is renamed in the edges table. Enter or clicking elsewhere saves, and Escape cancels.
- **Notes and recaps** share one markdown view, with code blocks, checkboxes and links to nodes. Checkboxes in notes can be ticked without editing.
- **Editing a note:** double-click it, or press Enter or F2 when it has focus. The cursor lands on the line you clicked. Text is saved as you type, and Escape or clicking elsewhere leaves edit mode. If the note changes on disk while something is unsaved, the user chooses which text to keep. A save that fails is tried again every 10 seconds. Closing the window with unsaved text warns once.
- **Marks fade as you type:** in edit mode, the markers of the source show fully only on the line with the cursor and are faint on the others, and the text of a link is underlined in the link colour. Obsidian's Live Preview hides markers; Cipó only fades them, because the coloured copy may change nothing but colours and an underline, so no letter moves.
- **Typing markdown** works as in Obsidian's source mode. Enter in a list item starts the next one with the same mark, the next number, or an open box. Enter in an empty item moves it out a level, or ends the list. Tab and Shift+Tab move the selected list items in and out; elsewhere Tab moves to the next part of the window. These three are commands (`note_editor.continue_list`, `note_editor.indent_list_items`, `note_editor.outdent_list_items`), so the config can put them on other keys; Backspace and the pairs below are typing, and stay on their keys. Backspace right after an item's mark takes the mark away. `[`, `(`, a backtick and a second `*` come with their closing mark. A closing mark that closes an opening one on its line is typed over, and Backspace between an empty pair takes both away. With a selection, `*`, `_`, `` ` ``, `~`, `=`, `[` and `(` go around it. None of this happens inside a code block. The field takes each change as typed text, so Ctrl+Z takes it back as it does typing: a list that went on is undone with what was typed after it, then its new line.
- **Moving blocks:** in a note as it looks, each block has a handle of six dots at its left while the pointer is on it. Dragging it shows a line where the block would go, and letting go moves it there and saves at once, as a tick does. A heading takes its section along, up to the next heading as big or bigger, and a list item takes the items indented under it. Dragged further right than where the text starts, the line moves in and the block goes a level under the section above: a heading becomes one size smaller than the heading above it, as far as `###`, and a list item becomes an item of the one above it, with what goes along moving in as far. That works in place too. So that a nested block looks it, a heading is smaller for each `#` and a list item sits further in for each level it's nested. A block can't go into itself, and Escape leaves it where it was. Near the top or the bottom, the note scrolls. Blocks that only now meet get a blank line between them, so that two paragraphs never run into one, except two list items, which stay one list. A single click ticks a task; a double click anywhere opens the source, marks and all, at the line clicked.
- **Edit mode** shows the markdown source, lightly styled as in Emacs org mode, with the markers dimmed but visible. It uses one monospace size, and styling only changes colours, so it never moves the text.
- **Searching a terminal:** Ctrl+Shift+F opens a box over the terminal, as Find does in a note in Obsidian. Every match on the screen is marked, and the selected one stands out. Enter, or the up arrow beside the box, goes to the next older match, and Shift+Enter, or the down arrow, to the newer one, and Escape stops. The search stays when another node's terminal is shown, which is searched for the same text; nothing there is selected until Enter.

### Rules everywhere

- **Actions that aren't possible** are greyed out, with the reason in the hover tip.
- **As little text as possible.** Nothing says that something worked. A failure says what and why, in a few words. A tip doesn't repeat what can be seen, but screen readers always get the whole name.
- **Hover tips instead of subtitles.** Cards, rows and the bar show the icon and name, and the icon's colour shows the status. The tip adds the status and the next step or latest output. Tips also open on keyboard focus. In a menu there's one only for an item that's greyed out. Only `Needs you` and the count on a collapsed node stay visible as text; in a row, they give way to its buttons on hover or when selected.
- **Labels** are short and the same everywhere: Resume, Sleep, Archive, Restore, Delete.
- Collapsing only changes the view.
- **Keyboard:** Ctrl+Shift+Space switches between Map and Focus. Ctrl+Shift+E opens the edges table, and closes it from inside. Ctrl+K goes to the search, also from a terminal, showing the sidebar if it's hidden. Escape stays with Claude Code while its terminal has focus. A click on a row or a card moves the keyboard there, or into what it opens in Focus if that can be typed in. If what has the keyboard disappears, the selected row or card gets it, so the shortcuts keep working.
- **Keys are the user's:** every key calls a named command, such as `search.focus_field`, in a scope, such as `everywhere` or `tree_row`, and `config.lua` in the XDG config folder changes which, in Lua. The keybind layer only finds the command; whatever has the keyboard runs it, the same way its button does. Tips show the keys as the config has them. A mistake in the config leaves every key as it is by default, and the bar shows it with its line. Typing and moving the cursor in a field, and Tab between controls, stay as the system has them.

## Storage

Everything Cipó keeps is in `.cipo/`, inside the project's folder:

- `nodes/<id>.md`, one per node, and `cipo.toml` for settings and the looks of edge kinds.
- `archive/<id>.md`: the files of archived nodes, moved out of `nodes/`.
- `.local/`, untracked: Claude and Rex session IDs, the last agreed session names, pins and the change log. These only mean something on one machine.
- Outside any project, `$XDG_CONFIG_HOME/cipo/projects-on-this-computer.toml` (`~/.config` without it): the projects opened on this computer, the folder that the settings scan for maps, and the projects taken out of the sidebar. It's this computer's own, like the colours of the window, and two windows that change it at the same moment keep the later change.
- There is no daemon. The app and each `cipo mcp` process lock the project, reload it, check the command, write atomically and unlock. Nobody holds the lock while waiting for Rex or Claude. The app watches the files, so Claude's changes show at once.
- `running.toml` is changed by the app and by each `cipo mcp`, so a change starts from the file as it is, under the lock. The app reads it again when Rex reports on a terminal it doesn't know, and when the file changes: Rex can report on a terminal before that's noted there.
- **A change is never left half done.** It's first written whole to `.local/pending.json`, and that file goes once everything is in place. Whoever reads or changes the project next finishes an interrupted one. A file that somebody has edited since is left alone, and a deletion or a renamed kind is then taken back whole, so that no edge leads to a missing node, no program of a node that stays is closed, and no kind is left with two names. That goes for a file that has broken since too. Cipó only accepts `cipo.toml` and the files of nodes there, inside the project and not behind a link, because a cloned repo could bring a `pending.json` of its own.
- **The change log**, `.local/log.jsonl`, has one JSON object per change: when, who, what, and the exact text of each file before and after. At 8 MiB it becomes `log.old.jsonl`, and a new one starts. If a change can't be added, the user is told, and `.local/log.behind` is there until the next one is: meanwhile nothing can be undone, because the last one in the log isn't the latest.
- Whoever applied a command runs its effects. An effect is recorded before it runs, so the app can finish an interrupted one. For a program to close, that's `closing` in `running.toml`, which the app works through each time it connects or reads the project again, leaving out nodes that are back. Whoever closes one first takes it from its node, under the lock, and gives it back if closing fails. A program is never closed only because its node's file is missing: git may have switched to another branch.
- On startup, the app compares nodes with the sessions Rex really has, and corrects them.

**A new map writes nothing until its first node.** Opening a folder without `.cipo/` shows an empty map, and the first change, such as a new node or a setting, makes `.cipo/` with its `nodes` folder. Until then nothing about this computer is saved either, so opening a folder by mistake leaves nothing behind. A folder with `.cipo/` but no `nodes` folder is still refused, because git may be halfway through a checkout, and an empty map would close every terminal.

**Opening a folder inside a project.** The folder the user named wins: it opens as a new map, like any folder without one. Like git looking for a repository's root, Cipó looks upward for the nearest folder with `.cipo/`, and if there is one it prints where, with the command that opens it.

## Sync with an AT Protocol PDS

**A project can live on the user's own PDS too**, as AT Protocol's permissioned data: a personal space of type
`io.github.chaoky.cipo.notes`, whose key `config.lua` gives. Each node is a record of `io.github.chaoky.cipo.node`,
keyed by the node's ID, with its kind, title, folder, text, edges and whether it's archived. TOML comments, versions,
programs, pins and places stay on each computer. The lexicons are in `lexicons/`.

- **Three ways.** Each node is compared as it is here, as the space has it, and as both had it at the last sync, kept
  in `.local/last-synced-copies.json`. What changed on one side goes to the other. What changed on both is joined as
  git joins branches: text by lines, edges as a set (added on either side stays, removed on either side goes), the
  title and folder from whichever side changed them. Where both changed the same lines, this copy's text stays, and
  the other's becomes a note beside it, "Plan (from your PDS)", by an edge of kind `conflicting copy`. Nothing is lost.
- **Deleted on one side and changed on the other** comes back. Deleted on one side only is deleted on both. A node
  whose program runs here isn't deleted by a sync: the bar says to put it to sleep first.
- **What comes in is one change** in the log, `Verb::Sync`, with a toast and Undo, like a change Claude makes. Undoing
  it and syncing again sends the old version back. It's decided on the versions it saw, so a node typed in meanwhile
  stops it, and the next sync tries again.
- **A file or a record that can't be read** is left alone on both sides, with its last agreed state, until it can.
- **Signing in** is AT Protocol's OAuth, in the browser, with a DPoP key of Cipó's own, because a PDS doesn't let app
  passwords write to spaces. The tokens and the key are in `$XDG_STATE_HOME/cipo/atproto-oauth-session.json`, only the
  user's. Cipó never sees the password.
- **When:** when the project opens, every `minutes_between_syncs` (5 unless `config.lua` says), and on
  `sync.sync_notes_with_pds_now` (Ctrl+Shift+S) or the Sync row above Settings. One at a time. Nothing says that it
  worked; the row's tip says when it last did, and the bar what went wrong.

## Stack

**Decided** on 2026-12-23, after the minimal version worked with real shells and with Claude Code: Rust, Slint 1.19 and Nix, following `../gymini-slint`: its devenv setup, generated-UI crate, network worker thread, headless tests and memory caps. Its patched `i-slint-core` isn't needed here.

**Rex and libghostty come first.** We only write what neither of them does.

Crates are split so that an edit rebuilds as little as possible. The libraries are in `lib/` and the program is in `bin/cipo`. Only `cipo-ui` and `cipo` depend on Slint. `cipo-core` and `cipo-ui` carry a prefix, because a crate called `core` would shadow Rust's own.

| Crate | Role | Depends on |
|---|---|---|
| `cipo-core` | Nodes, rules, storage | |
| `rex-client` | Rex client | |
| `harness-client` | Starts and talks with the program an agent runs in (Claude Code for now): its command line, its hooks, the message for a recap | |
| `mcp-tools-server` | Claude's tools: the MCP server behind `cipo mcp` | `cipo-core` |
| `terminal-renderer` | Terminal state from `ghostty-vt`, drawn to images | |
| `cipo-ui` | Generated Slint code, from the files in `lib/cipo-ui/slint` | |
| `cipo` | The window, and the `cipo` binary with its subcommands | All of them |

| Need | Library |
|---|---|
| Window | Slint with winit and FemtoVG |
| Rex connection | `tokio` on one worker thread, `tokio-tungstenite` over Rex's Unix socket |
| MCP | `rmcp`, stdio server only |
| Node headers, `cipo.toml` | `serde` and `toml`; `toml_edit` to keep comments when saving |
| Files | `notify` to watch, `tempfile` for atomic writes, the standard library's `File::lock` |
| Search | In memory, no database |

**Terminals.** `ghostty-vt` (not the similar `libghostty-vt`) decodes Rex's snapshots. On Linux it builds from source with Zig 0.17, which Nix must supply along with the release files. Only the terminal in Focus is emulated. Its objects must stay on one thread, which passes finished pixels to the UI. It needs `GHOSTTY_RELEASE_DIR` pointing at two release files, which also makes the build work offline.

| Need | Who does it |
|---|---|
| Encoding keys, paste and mouse for the program's current modes | Rex, through `block.event` |
| Agent status and its message, running command, title, directory, exit code | Rex events |
| Terminal state, changed rows, selection, copy, scrolling, search, OSC 8 links | `ghostty-vt` |
| Drawing text: one image per row with `cosmic-text`, only for changed rows | `terminal-renderer` |
| Turning Slint's key events into Rex's, wheel steps, finding plain-text URLs | `cipo` |

- **Drawing is fast enough on the CPU.** In a release build, a full redraw of a dense 200x60 screen took 8.6 ms, and a three-row change under 0.5 ms. Slint showed the images pixel for pixel without a display.
- **Fonts:** `cosmic-text` doesn't read the system's choice for `monospace`, so `terminal-renderer` asks `fc-match`. Slint doesn't either, so note editing uses the same answer.
- **Block characters** need drawing as rectangles, and wide fallback glyphs need scaling, or gaps and overlaps show.
- **Keyboard:** Slint's key events have no physical key or numpad. A dead key sends nothing by itself, and its accent comes with the next key as one letter. An input method (IME) is on only while a text field has the keyboard, and only a field gets what it composes, so the terminal takes the keyboard with a field that stays empty and passes on what the input method types. If that isn't enough, Slint's winit hook gives the raw events.

Markdown is parsed with `pulldown-cmark` into blocks. Slint's `StyledText` draws paragraphs, lists, links and inline code. As of 1.19 its changelog doesn't mention headings, code blocks or checkboxes, so those are drawn as separate elements. Slint's text input can't mix styles, so edit mode places a transparent input over a styled copy of the same text. The two line up exactly at scales 1, 1.25 and 1.5, as long as the copy changes nothing but colours. The field draws its cursor in its own see-through colour, so the editor draws one itself. A note over 8 kB is edited in one colour: a key took 57 ms at 20 kB with the copy, and 27 ms without.

## Version 1

1. **Terminal test: done.** A shell and Claude Code run in a real Slint window, with typing, resizing and reconnecting. A minimal version of every crate exists around it. It leaves out most of what follows: `Left out` below lists it.
2. **Core, and a map of notes.** Tree, edges, undo. Needs neither Rex nor Claude.
3. **Agents and terminals.** Open, sleep, resume, archive, status, recaps, the limit, Focus.
4. **Claude's tools and messages.**

**Later:** automatic sleep, git worktrees for parallel edits, a settings screen, free placement of nodes.

Automatic sleep could lose unsent text or background tasks. Both can be detected now: Rex reports the tasks, and Cipó reads the prompt from the screen, which another version of Claude Code could change. When it comes: after 30 idle minutes, unless the node is open.

### Left out of the minimal version

- Fork in the `…` menu, dragging, and pins.
- Name syncing, and every Claude tool but `search_nodes`, `read_node`, `create_node`, `edit_node`, `delete_node`, `archive_node`, `restore_node`, `add_edge`, `remove_edge`, `edit_edge_kind`, `start_node`, `stop_node` and `undo`.

### Still to test

- Slint: a real keyboard, with dead keys and an input method (ibus or fcitx), in a terminal and in both note editors. `tests/composed_text.rs` plays both on the testing backend.
- Claude Code: that `sessionTitle` replaces a name set with `/rename`, and that forks get their own name.
- Rex: the `error` text. `blocked` already arrives with a kind and a message, such as "trust this folder".

## Rex notes

Tested against rex 1.0.1.

- Control is a JSON WebSocket at `/api/control`. Terminal output is a binary WebSocket at `/api/data`. Status comes from OSC 7501.
- The control connection uses the subprotocol `rex.control.v1`: a hello, then `session.bootstrap` with `event_scope: "all"`, which block events need. The data connection uses `rex.data.terminal.v1` and a ticket from `data.connect`.
- A terminal stream is a binary snapshot (`GHOSTSNP`), then live output, with `rex1` markers for resizes, theme and exit. Decode it in steps: the visible screen is ready in under 1 ms, and an 8.9 MB history took 53 ms more. In 8 recordings the result matched Rex's own text exactly.
- Rex already answers the program's queries to the terminal, so drop the replies `ghostty-vt` produces.
- The server refuses more than 64 sessions by default, but allows 1024 blocks. So a map is one Rex session, with a window per running node, created with `session.new_window`. Blocks from `session.new_block` are in no window and can't be reopened after closing. A session holds 64 windows by default.
- A shell's startup files can attach it to tmux. Every terminal then shows the user's own session. Startup files usually skip this when `TMUX` is set, but Rex removes that variable, so Cipó starts shells through `/usr/bin/env TMUX=`. Agents start through a shell that isn't interactive, where this doesn't happen.
- `/clear` gives a conversation a new ID. Cipó starts Claude Code with a small plugin (`--plugin-dir`, written to `.local/claude-plugin/`) whose `SessionStart` hook runs `cipo session` to save it. A plugin, because a user's `claude` may already pass `--settings`.
- Claude Code reports `working` for a whole turn, tools included, and `done` after it. While only a background shell is left, it's `working` with `1 shell still running`. It reports `idle` once it can take a prompt, and `blocked` while it asks whether to trust the folder.
- Block methods need `session_id` as well as `block_id`. `data.connect` needs that session attached first.
- A resize waits while another client owns the terminal. `session.own_block` with `mode: "take"` takes it over.
- In `block.event`, letters must be sent by name (`key_c`), or Ctrl+C does nothing. Each wheel event counts as one step, whatever its distance. In full-screen programs without mouse support the wheel sends nothing, so send arrow keys.
- If the folder to start a program in is missing, Rex uses the home folder without a word. Cipó checks it first.
- With `shell: "none"`, also set `login: false`, or some Nix programs fail to start.
