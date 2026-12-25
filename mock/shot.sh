#!/usr/bin/env bash
# Draws the mock into mock/shots/*.png, without a display. The clicks are in src/bin/shot.rs.
set -euo pipefail
cd "$(dirname "$0")"
cargo run --release --bin shot -- shots
