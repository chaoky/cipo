# Cipó

A desktop frontend for Rex. Rex runs the shells and Claude Code agents and keeps them going while
Cipó is closed. Cipó shows them as nodes on a mind map, beside markdown notes, and lets you connect,
search, open, sleep and resume them.

Cipó writes only what Rex doesn't do:

| Rex | Cipó |
|---|---|
| Runs agents and terminals, also while Cipó is closed | The map and tree of nodes, notes and edges |
| Reports each agent's status and each terminal's command, title and exit | Shows that status on the node, and the questions that need you |
| Encodes keys, paste and mouse for the running program | Turns the window's key events into Rex's |
| Keeps scrollback, about 64 MiB per terminal | Draws the terminal in Focus with `ghostty-vt` |
| | One set of rules for changes, from the window and from Claude's tools |

- **Everything is a node, and a node is a markdown file**, in the project's `.cipo/nodes/`. The
  project is plain text and works with git.
- **Resting is free.** Only running nodes use a process. Opening a project or reading a recap starts
  no program.

`idea.md` is the design, and `ux-overview.html` is the mock-up of what you see.

## State

- [x] Nodes in markdown files, a map and tree of them, and edges of any kind
- [x] Writing notes, and renaming nodes
- [x] Delete and archive, with Undo
- [x] Search
- [x] Agents and terminals in Focus: open, sleep, resume, recap and status
- [x] A limit on working agents
- [x] Claude's tools, through `cipo mcp`
- [ ] Fork, in the `…` menu
- [ ] Pins
- [ ] Dragging, and Alt with the arrow keys
- [ ] Name syncing between a title and Claude's session name
- [ ] Unique session names for agents with the same title
- [ ] Links in terminals, with Ctrl+Shift+O to list them
- [ ] Search in a terminal, with Ctrl+Shift+F
- [x] A folder inside a project opens as a new map, saved at its first node
- [ ] Automatic sleep
- [ ] Git worktrees for parallel edits
- [ ] A settings screen
- [ ] Free placement of nodes
- [x] Syncing a project's nodes with your own AT Protocol PDS, as a personal space

## Build, run and test

Everything goes through [devenv](https://devenv.sh), which brings Rust, Zig 0.17 for `ghostty-vt`,
the Slint tools and the libraries the window opens at run time.

```sh
devenv shell   # the only way in: it also puts builds under memory and CPU limits
devenv up      # runs Cipó on a copy of examples/bike-shop
devenv test    # clippy, tests and formatting
```

Without `rex` on the PATH, `devenv test` skips the tests in `scripts/needs-rex.txt`, which start a
Rex server. CI runs it that way on every pull request.

`devenv up` keeps its copy in `.devenv/state/bike-shop`; delete it to start over. Saved `.slint`
files reload without a rebuild.

To open a project of your own, run `cipo [project folder]` (the current folder by default). A folder
without a map opens as a new, empty one, and its `.cipo` folder is made only with the first node. Inside a
project that has a map, Cipó also prints where that map is and the command to open it. The other subcommands, `cipo mcp`, `session`, `turn` and
`message`, are started by Claude Code.

### Keys

Every key calls a named command, and `$XDG_CONFIG_HOME/cipo/config.lua` (usually `~/.config/cipo/config.lua`)
can change which. It's Lua, read when Cipó opens:

```lua
cipo.keymap.set("everywhere", "ctrl+p", "search.focus_field")   -- scope, keys, command
cipo.keymap.set("tree_row", { "alt+k", "alt+up" }, "tree.move_row_up")
cipo.keymap.del("terminal", "shift+insert")                     -- the key goes to the program instead
```

`cipo default-config` prints a config that sets every key to its default, with each scope and command
explained, to start from. A mistake in the file is shown in the window with its line, and every key stays as
it is by default until it's fixed.

### Sync with your AT Protocol PDS

A project can keep its nodes in a space on your own PDS, as AT Protocol's permissioned data: a personal space,
which only you and the apps you allow can read. Every computer that syncs the project with the same space gets the
same nodes. Name the projects that sync in `config.lua`:

```lua
cipo.sync.atproto({
  pds = "https://pds.example.com",
  handle = "you.example.com",
  projects = { ["~/notes"] = "notes" }, -- a project's folder, and the key of its space
  minutes_between_syncs = 5,            -- 0 syncs only with Ctrl+Shift+S or the Sync row
})
```

The first sync opens your PDS's page in the browser, where you sign in and allow Cipó into the space. No password
goes in a file: Cipó keeps OAuth tokens bound to a key of its own in
`$XDG_STATE_HOME/cipo/atproto-oauth-session.json`, readable only by you. Delete that file to sign out. App passwords
can't be used, because a PDS doesn't let them write to spaces. Your PDS needs spaces, which `@atproto/pds` has had
since 0.6.0.

What a sync brings in is one change, which the toast can undo. Edits to different lines on two computers are both
kept; where both changed the same lines, your text stays and the PDS's version becomes a note beside it. The records
are described in `lexicons/`.

### Rex

Cipó needs a running Rex server, tested against rex 1.0.1. It connects to the user's own one at
`$XDG_RUNTIME_DIR/rex/server.sock`, or to the socket in `CIPO_REX_SOCKET`, and keeps a map's
programs in one Rex session. Start the server outside `devenv shell`, so that its agents and
terminals aren't under the build limits.

The tests that start a Rex server of their own need `rex` on the `PATH`.

## Where things are

| Path | What it holds |
|---|---|
| `bin/cipo` | The program: the window, and the subcommands that Claude Code starts |
| `lib/cipo-core` | Nodes, the rules for changing them, storage and undo |
| `lib/rex-client` | The Rex client |
| `lib/harness-client` | Starts and talks with the program an agent runs in (Claude Code for now): its command line, its hooks, and the message for a recap |
| `lib/mcp-tools-server` | Claude's tools: the MCP server behind `cipo mcp` |
| `lib/terminal-renderer` | Terminal state from `ghostty-vt`, drawn to images |
| `lib/cipo-ui` | Generated Slint code, from the files in `lib/cipo-ui/slint` |
| `lib/cipo-keybinds` | The window's named commands, the keys that call them, and `config.lua` |
| `lib/atproto-note-sync` | The sync with a space on your AT Protocol PDS: its records, OAuth with DPoP, and the PDS's space endpoints |
| `lexicons` | The lexicons of the space and the records that Cipó writes there |
| `examples/bike-shop` | A sample project |
| `scripts/capped.sh` | The memory and CPU limits, for use outside `devenv shell` |

Inside a crate, code is grouped by feature rather than by layer. `CLAUDE.md` describes each
folder, how data flows through the program, and the code style.
