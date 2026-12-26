# https://devenv.sh/reference/options/
{
  pkgs,
  lib,
  config,
  ...
}:

let
  # Opened at run time by winit and FemtoVG, so they have to be on the library path.
  runtimeLibs = with pkgs; [
    libGL
    libxkbcommon
    wayland
    fontconfig
  ];

  # The two files `ghostty-vt` builds libghostty from. Without them it would download them. The
  # version has to match the `ghostty-vt` crate's, the part after `+ghostty-vt.`.
  ghosttyVersion = "1.0.1";
  ghosttyFile =
    name: hash:
    pkgs.fetchurl {
      url = "https://release.files.ghostty.org/libghostty-vt/${ghosttyVersion}/${name}";
      sha256 = hash;
    };
  ghosttyRelease = pkgs.linkFarm "libghostty-vt-${ghosttyVersion}-release" [
    rec {
      name = "libghostty-vt-${ghosttyVersion}.tar.gz";
      path = ghosttyFile name "333dfce97641ef9b536bb9e08907ad86abaaada50e8f7417b70d9284adef37aa";
    }
    rec {
      name = "libghostty-vt-${ghosttyVersion}-deps.tar.gz";
      path = ghosttyFile name "91a4e10960a52bf5bf4b15aa2a2cddaff8a89d6cd903d3055bda4fd17de3356d";
    }
  ];
in
{
  languages.rust = {
    enable = true;
    channel = "stable";
    components = [
      "rustc"
      "cargo"
      "clippy"
      "rustfmt"
      "rust-analyzer"
    ];
    # For the browser mock in `mock/`, which builds the window for WebAssembly.
    targets = [ "wasm32-unknown-unknown" ];
    # Each file in a `tests/` folder links the whole Slint stack; mold is fast and light at that.
    # Set here rather than in RUSTFLAGS, where devenv's own linker wrapper silently wins.
    mold.enable = true;
  };

  treefmt = {
    enable = true;
    config = {
      programs.rustfmt.enable = true;
      programs.nixfmt.enable = true;
      settings.formatter.slint = {
        command = "${pkgs.slint-lsp}/bin/slint-lsp";
        options = [
          "format"
          "--inline"
        ];
        includes = [ "*.slint" ];
      };
      settings.global.excludes = [
        "target/**"
        ".devenv/**"
      ];
    };
  };

  process.managers.process-compose.tui.enable = false;

  # `devenv up`: the app with Slint live preview. Saved `.slint` files reload inside the running
  # app, so `lib/cipo-ui/slint` must stay out of the watch list: watching it would restart the app
  # through a Cargo build on every save.
  # Left out of `devenv test`, which would otherwise start it and open a window.
  processes.cipo = lib.mkIf (!config.devenv.isTesting) {
    # Opens a copy of the sample, so that trying things out doesn't change the original. Delete the
    # copy to start over.
    exec = ''
      shop="$DEVENV_STATE/bike-shop"
      [ -e "$shop" ] || cp -r "$DEVENV_ROOT/examples/bike-shop" "$shop"
      SLINT_LIVE_PREVIEW=1 cargo run -p cipo --features live-preview -- "$shop"
    '';
    watch = {
      paths = [
        ./Cargo.toml
        ./lib/cipo-core
        ./lib/rex-client
        ./lib/harness-client
        ./lib/mcp-tools-server
        ./lib/terminal-renderer
        ./lib/cipo-ui/build.rs
        ./lib/cipo-ui/Cargo.toml
        ./lib/cipo-ui/src
        ./bin/cipo/Cargo.toml
        ./bin/cipo/src
      ];
      ignore = [ "target" ];
    };
  };

  packages =
    with pkgs;
    [
      pkg-config
      slint-lsp
      slint-viewer
      # Builds libghostty-vt from source, for `lib/terminal-renderer`. It needs exactly this Zig version.
      zig_0_17
      # `mock/build.sh`. wasm-bindgen has to be the version that `mock/Cargo.toml` pins, and
      # binaryen's wasm-opt makes the .wasm about half as big.
      wasm-bindgen-cli_0_2_130
      binaryen
    ]
    ++ runtimeLibs;

  env.LD_LIBRARY_PATH = lib.makeLibraryPath runtimeLibs;
  env.GHOSTTY_RELEASE_DIR = ghosttyRelease;

  # Moves the shell itself into the capped `cipo.slice`, so everything started from it shares the
  # limits (see `scripts/capped.sh`). Under bash the hook runs in the shell itself; under fish it
  # runs in a bash that fish or devenv spawned, so the shell to move is its parent. There is no
  # `.envrc` on purpose: direnv would hand out the tools without the cap.
  enterShell = ''
    if [[ $- == *i* ]]; then _cipo_shell=$$; else _cipo_shell=$PPID; fi
    "$DEVENV_ROOT/scripts/capped.sh" --join "$_cipo_shell" || true
    unset _cipo_shell
  '';

  # What `devenv test` runs, here and in CI. Without `rex` on the PATH, as in CI, the tests in
  # `scripts/needs-rex.txt` are skipped: they start a Rex server.
  enterTest = ''
    cargo clippy --workspace --all-targets -- -D warnings
    skip=()
    if ! command -v rex >/dev/null; then
      echo "No rex on the PATH: skipping the tests in scripts/needs-rex.txt"
      while read -r name; do
        skip+=(--skip "$name")
      done < <(grep -v '^\s*\(#\|$\)' scripts/needs-rex.txt)
    fi
    cargo test --workspace -- --exact "''${skip[@]}"
    # The mock is a workspace of its own, so the lines above leave it out. Its browser build is what
    # breaks when the window needs something new from Rex or the terminal.
    cargo clippy --manifest-path mock/Cargo.toml --all-targets -- -D warnings
    cargo clippy --manifest-path mock/Cargo.toml --lib --target wasm32-unknown-unknown -- -D warnings
    treefmt --fail-on-change
  '';
}
