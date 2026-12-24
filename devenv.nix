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
  # app, so `crates/ui/ui` must stay out of the watch list: watching it would restart the app
  # through a Cargo build on every save.
  # Left out of `devenv test`, which would otherwise start it and open a window.
  processes.cipo = lib.mkIf (!config.devenv.isTesting) {
    # Opens a copy of the sample, so that trying things out doesn't change the original. Delete the
    # copy to start over.
    exec = ''
      shop="$DEVENV_STATE/bike-shop"
      [ -e "$shop" ] || cp -r "$DEVENV_ROOT/examples/bike-shop" "$shop"
      SLINT_LIVE_PREVIEW=1 cargo run -p app --features live-preview -- "$shop"
    '';
    watch = {
      paths = [
        ./Cargo.toml
        ./crates/core
        ./crates/rex
        ./crates/claude
        ./crates/mcp-client
        ./crates/term
        ./crates/ui/build.rs
        ./crates/ui/Cargo.toml
        ./crates/ui/src
        ./crates/app/Cargo.toml
        ./crates/app/src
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
      # Builds libghostty-vt from source, for `crates/term`. It needs exactly this Zig version.
      zig_0_17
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

  # What `devenv test` runs.
  enterTest = ''
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace
    treefmt --fail-on-change
  '';
}
