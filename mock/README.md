# Cipó mock

The real window in a browser. It's the `cipo` crate (`bin/cipo`) built without its `native` feature: the same
model, view, rules, undo and files, with a stand-in for Rex and the programs it runs.

- **Real:** everything in `bin/cipo` and `lib/cipo-core`, and `lib/cipo-ui` as it is. Files live in memory where there
  is no disk (`cipo_core::memory`), so creating, editing, deleting, archiving and undo all go through
  `store` as they do on a computer.
- **Made up:** Rex and its programs (`src/rex.rs`, `src/screen.rs`, `src/script.rs`). It starts
  programs, says what they're doing, keeps `running.toml` and changes files through `store`, as the
  real Rex and Claude Code do. An agent answers anything typed to it with a line of its own, writes a
  made-up recap, and sleeps. The nodes are `examples/bike-shop`, read at build time. Beside it, `src/projects_on_this_computer.rs`
  writes two small projects and the list of projects that the sidebar's sections come from.

## Demo notes

A note in `mock/demo-notes` is only in the mock when the page's address asks for it by its ID, as
`?open-demo-note=try-the-editor` does. It's added to the example and opened as it looks, so a pull request's
page can start its demo on the note it shows off, while every other demo starts as usual.

## Loop

1. Change a `.slint` file, the app, or `src/script.rs` for other programs.
2. `mock/shot.sh` draws the window after the clicks in `src/bin/shot.rs` into `mock/shots/*.png`,
   with no display or browser. On a computer it uses a temporary folder in place of memory.
3. `mock/build.sh` builds `mock/dist` (index.html, JS, .wasm). Open it with
   `python3 -m http.server -d mock/dist`, or publish the three files as a page.

`devenv shell` has the WebAssembly target, `wasm-bindgen` and `wasm-opt`, and `devenv test` checks that
the mock still builds, for a computer and for a browser. Outside it, `mock/build.sh` needs `rustup target
add wasm32-unknown-unknown` and `cargo install wasm-bindgen-cli --version 0.2.130` (the same version as
the `wasm-bindgen` crate). `wasm-opt`, if found, makes the .wasm smaller.

## Pull request pages

A pull request's page embeds this build. `docs/pull-request-pages.md` says how: `pull-request-page/` is the
page to start from, and `check-pull-request-page.sh` checks a page's folder before it's published.
