# Cipó agent notes

`idea.md` is the design; `ux-overview.html` is the mock-up. Read `idea.md` before changing behaviour.
A project's data is in its `.cipo/` folder: `nodes/`, `archive/` for archived nodes, and `.local/` for this computer only.

## Commands

- `devenv shell`: the only way in. There is no `.envrc`, because direnv would skip the limits below.
- `devenv up`: runs the app on a copy of `examples/bike-shop`, in `.devenv/state/bike-shop`. Delete the
  copy to start over. Saved `.slint` files reload without a rebuild; Rust edits restart it.
- `devenv test`: clippy, tests, formatting. Run it before calling work done.
  Without `rex` on the PATH it skips the tests in `scripts/needs-rex.txt`. A new test that starts a
  Rex server goes on that list.
- `slint-viewer --check lib/cipo-ui/slint`: a fast check of the UI files.

## Pull requests

- Every pull request gets one page with a demo of the change in the browser mock. Read
  `docs/pull-request-pages.md` before making or updating one: start from `mock/pull-request-page/`, build the
  demo from the branch merged with current main, and run `mock/check-pull-request-page.sh` before publishing.
- Whatever a change adds to the window has to fit a 560 × 320 window, its smallest size: a panel or dialog
  with more in it scrolls inside itself.
- When it's ready for review, report the page's link and the pull request's link together.

## Where things are

- `bin/cipo` is the program: the window, and the subcommands that Claude Code starts. Everything else is a
  library in `lib/`: `cipo-core`, `rex-client`, `harness-client`, `mcp-tools-server`, `terminal-renderer`, and
  `cipo-ui`, whose Slint files are in `lib/cipo-ui/slint`.
- Inside a crate, code is grouped by feature, not by layer: one folder or file has a feature's state, its
  rules and how it's shown. Only what every feature shares stays at the top.
  - `cipo-core`: `project/` (nodes and their headers), `map/` (the tree and the map), `edges/` (edge commands and
    kinds), `undo/` (the change log and undo), `programs/` (terminals, sessions and locks on this computer),
    `projects_on_this_computer.rs` (the list of projects and the scan for maps), `search.rs` and `toml_errors.rs`. Shared by all: `command.rs` (the rules), `store.rs`, `files.rs`,
    `settings.rs`.
  - `cipo`: `editing/` (names and notes: typing, saving, markdown), `edges/` (the edges table), `undo_toast.rs`
    (the toast), `search.rs`, `programs/` (starting and ending agents and terminals), `terminal/` (the
    terminal in Focus) and `projects_in_sidebar.rs` (a section for each project, and opening another one). Shared by all: `model.rs`, `update.rs` and `view.rs`, which run each message through
    the features, and `app.rs`, `window.rs` and `watch.rs` at the edges.
- `cipo-keybinds` has the commands a key can call (`commands.rs`), the scopes they run in (`scopes.rs`), the
  default keys (`keybinds.rs`) and `config.lua` (`lua_config.rs`). It knows nothing of Slint.
- `cipo-core`'s `sync_with_another_copy/` keeps nodes the same as another copy of them: the three-way merge, the
  plan, and `.local/last-synced-copies.json`, the base of every merge. What comes in is one
  `Command::TakeChangesFromAnotherCopy`, so the toast can undo it. It knows nothing of where the other copy is.
- `atproto-note-sync` is that other copy on the user's AT Protocol PDS: a record per node in a personal space
  (`node_record.rs`), one sync start to end (`sync_run.rs`), and with its `network` feature OAuth with DPoP
  (`oauth/`) and the space endpoints (`pds/`). Its tests sign in and sync against a made-up PDS on 127.0.0.1; never
  against the user's real one. In `cipo`, `note_sync.rs` is the window's side and `note_sync_on_pds.rs` runs it on
  a thread; the mock plays the PDS and a laptop in `mock/src/note_sync_with_made_up_pds.rs`.
- `mcp-tools-server` has the tools in `tools.rs`, what they take in `params.rs` and how they answer in `answers.rs`.
- `harness-client` starts and talks with the program an agent runs in. Callers go through `Harness` and never
  name Claude Code: its command line, plugin, hook input and screen are in `claude_code/`. Another harness is
  another variant and module there.

## Code style

Write for the reader: the flow of data should be clear at a glance.

- **Pure core, thin edges.** Functions take data and return data. Files, Rex, Slint, threads and clocks
  stay in small outer functions that call them.
- **Top down.** A file starts with its main flow, as a few named steps. The details come below, in the
  order they're used.
- **Small functions**, with one job each. Past about 25 lines, look for the steps inside.
- **Types over loose values.** An enum or a named struct, not a pair, a flag or a piece of text.
- **Iterators** over loops that build something up, unless a plain loop reads better. `terminal-renderer` changes
  its pixel buffers in place, for speed.
- Make public only what another crate uses. The `unreachable_pub` lint, on in every crate but `cipo-ui`, warns about the rest.

## How data flows in `cipo`

- A click, a changed file or news from Rex becomes a `Message`. `update.rs` changes the model with it
  and may return `Effect`s; `view.rs` works out what to show. Neither touches Slint, files or Rex,
  so test new behaviour there first.
- `app.rs` runs that loop, and `window.rs` puts the result into Slint.
- `editing/` holds names and texts that aren't saved yet. A message that ends typing (`ends_typing`) is
  preceded by `StopTyping`, which saves. Never drop a draft before its file has it.
- **Keys go through the keybind layer.** A Slint handler asks `Cipo.command-for-key(scope, event)` and runs the
  `WindowCommand` it gets, calling what a button for it would; the terminal asks `KeybindsForWindow` in Rust.
  Never compare `event.text` with a key. A new key is a command in `commands.rs`, a line in `scopes.rs` and
  `DEFAULT_KEYBINDS`, the same variant in `types.slint` and `keybinds.rs` in `cipo`, and a branch where it runs.
  Tips that name a key take it from `Cipo.keys-for`, so they follow the config.
- `Cipo.keyboard` in `types.slint` says who has the keyboard. An element that's made anew takes it only if
  that names it, or letters would end up in the wrong place. Something that can disappear while it has the
  keyboard needs a `part` (see `Press`) and a line in `is-gone`, or the shortcuts stop.
- `search.rs` is the search in the sidebar. `Query` in `cipo-core` says what matches, for Claude's `search_nodes` too.
- `edges/` is the table of edges. Its rows go by the edge they show, never by their place, because Claude
  and git move them.
- `terminal/` turns keys and the mouse into a `TerminalAction` (`input.rs`, pure) and carries it out. Its
  pixels and keys go to and from Rex directly, not through the model.
- `programs/` runs on its own thread: `connection.rs` keeps the connection up, `start.rs` decides
  what to run for a node, `doing.rs` works out its status.
- `cipo mcp`, `cipo session`, `cipo turn` and `cipo message` are started by Claude Code, not by the window:
  its tools, and the hooks in the files that `Harness::setup_files` writes. They use the same files in
  `programs/`: `agent.rs`, `start.rs`, `sleep.rs`, `close.rs` and `limit.rs`. They run beside the window, so
  change `running.toml` only with `LocalRunningState::update`.
- **Nodes change only through `store::change`** in `cipo-core`, for the window and Claude alike. The rules are
  in `command.rs`, which is pure. It holds the project's lock, so `LocalRunningState::update` inside it would hang.
  `store::undo` takes back any change in the log, but only the parts it touched (`undo.rs`). A new command
  says in `Verb::is_destructive` whether it takes something away. Then it gets a toast with Undo. Before
  closing a deleted node's terminal, ask `store::start_closing`, because the node may be back.
- **Start and end programs with `programs::start` and `programs::sleep`**, for the window and Claude alike.
  They hold the node's lock (`lib/cipo-core/src/programs/locks.rs`), which is what stops two programs for one conversation.
- **Only a click on Recap may message an agent**, because it costs the user a turn. `programs/recap.rs` checks
  that the node's own agent listens, and sends it. The line it writes for Claude Code (`message_line` in
  `lib/harness-client/src/claude_code`) isn't documented, so after an update of Claude Code, run
  `cargo test -p cipo --test real_claude -- --ignored`. It's free: the API is made up, in a sandbox.
  If the `claude` on the PATH is a wrapper that needs the user's home, name the real one in `CIPO_TEST_CLAUDE`.
  Other tests use `tests/fake_claude`, which counts starts and messages.
- After starting a program, save its terminal with `programs::close::note_started`: the node may have been
  deleted meanwhile, and nobody else would close it.

## Resource limits

Builds of the Slint stack, and rust-analyzer on generated UI code, have frozen this machine.
Entering the shell moves it, and everything started from it, into the systemd slice `cipo.slice`
(50% of RAM, idle CPU priority). `scripts/capped.sh <tool>` does the same outside the shell, and
`CIPO_NO_CAP=1` skips it.

- Exit 137 means the memory limit was hit. Lower `-j` or `--test-threads`; don't raise the limit.
- Separate slices don't share a limit, so avoid heavy builds here and in gymini-slint at once.
- **Start the Rex server outside this shell.** One started from inside is under the limits too,
  with every agent and terminal it runs, and the kernel could kill them during a build.
- Don't build from a second checkout or worktree into the same target dir.

## Trying the app out

- It uses the normal Rex server, in a session named `cipo`. To stay away from that, run
  `rex server run` with its own `--state-dir` and `--listen`, and set `CIPO_REX_SOCKET`. Its
  `XDG_RUNTIME_DIR` must have mode 0700, or Rex falls back to the default path. Use a new state
  folder each time: a restarted server reopens its old terminals as plain shells, and those can join
  the user's tmux.
- To drive the window and take screenshots, build with
  `SLINT_EMIT_DEBUG_INFO=1 cargo build -p cipo --features slint/mcp` and run with
  `SLINT_MCP_PORT=<port>`. Don't put the `mcp` feature in `Cargo.toml`.
- `devenv up` rebuilds on every saved Rust file, and doesn't always recover from one that doesn't
  compile. While the user has it open, make larger changes in a copy with a target folder of its own.
- To see what Claude Code does without using the model, point `ANTHROPIC_BASE_URL` at a small local
  server, with a made-up `ANTHROPIC_API_KEY` and an empty `CLAUDE_CONFIG_DIR`.
- Opening an agent starts Claude Code, which is free. Sending it a prompt is not.

## Slint

- `slint`, `slint-build`, `i-slint-backend-testing` and `i-slint-core` must be the same version; bump them together.
- UI files live in `lib/cipo-ui/slint`. `slint-project.json` there sets the main file and the edition.
- `cipo-ui` holds only generated code and is hidden from rust-analyzer, so the editor doesn't know
  those types. `cargo check` does.
- Tests find elements by `accessible-label` and activate them with `accessible-action-default`. Give
  every interactive element both; screen readers need them too.
- Tests run without a display and with mocked time. `init_no_event_loop` may run once per thread.
- Prefer these checks to screenshots, which cost many tokens.
