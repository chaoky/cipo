# teia agent notes

`idea.md` is the design; `ux-overview.html` is the mock-up. Read `idea.md` before changing behaviour.

## Commands

- `devenv shell`: the only way in. There is no `.envrc`, because direnv would skip the limits below.
- `devenv up`: runs the app on a copy of `examples/bike-shop`, in `.devenv/state/bike-shop`. Delete the
  copy to start over. Saved `.slint` files reload without a rebuild; Rust edits restart it.
- `devenv test`: clippy, tests, formatting. Run it before calling work done.
- `slint-viewer --check crates/ui/ui`: a fast check of the UI files.

## Code style

Write for the reader: the flow of data should be clear at a glance.

- **Pure core, thin edges.** Functions take data and return data. Files, Rex, Slint, threads and clocks
  stay in small outer functions that call them.
- **Top down.** A file starts with its main flow, as a few named steps. The details come below, in the
  order they're used.
- **Small functions**, with one job each. Past about 25 lines, look for the steps inside.
- **Types over loose values.** An enum or a named struct, not a pair, a flag or a piece of text.
- **Iterators** over loops that build something up, unless a plain loop reads better. `term` changes
  its pixel buffers in place, for speed.
- Make public only what another crate uses.

## Resource limits

Builds of the Slint stack, and rust-analyzer on generated UI code, have frozen this machine.
Entering the shell moves it, and everything started from it, into the systemd slice `teia.slice`
(50% of RAM, idle CPU priority). `scripts/capped.sh <tool>` does the same outside the shell, and
`TEIA_NO_CAP=1` skips it.

- Exit 137 means the memory limit was hit. Lower `-j` or `--test-threads`; don't raise the limit.
- Separate slices don't share a limit, so avoid heavy builds here and in gymini-slint at once.
- **Start the Rex server outside this shell.** One started from inside is under the limits too,
  with every agent and terminal it runs, and the kernel could kill them during a build.
- Don't build from a second checkout or worktree into the same target dir.

## Trying the app out

- It uses the normal Rex server, in a session named `teia`. To stay away from that, run
  `rex server run` with its own `--state-dir` and `--listen`, and set `TEIA_REX_SOCKET`. Its
  `XDG_RUNTIME_DIR` must have mode 0700, or Rex falls back to the default path.
- To drive the window and take screenshots, build with
  `SLINT_EMIT_DEBUG_INFO=1 cargo build -p app --features slint/mcp` and run with
  `SLINT_MCP_PORT=<port>`. Don't put the `mcp` feature in `Cargo.toml`.
- Opening an agent starts Claude Code, which is free. Sending it a prompt is not.

## Slint

- `slint`, `slint-build` and `i-slint-backend-testing` must be the same version; bump them together.
- UI files live in `crates/ui/ui`. `slint-project.json` there sets the main file and the edition.
- `teia-ui` holds only generated code and is hidden from rust-analyzer, so the editor doesn't know
  those types. `cargo check` does.
- Tests find elements by `accessible-label` and activate them with `accessible-action-default`. Give
  every interactive element both; screen readers need them too.
- Tests run without a display and with mocked time. `init_no_event_loop` may run once per thread.
- Prefer these checks to screenshots, which cost many tokens.
