#!/usr/bin/env bash
# Draws the mock into mock/shots/*.png, or the folder given, without a display. The clicks are in
# src/bin/shot.rs. CIPO_MOCK_SHOT_WINDOW_SIZE=560x320 draws a smaller window.
set -euo pipefail
cd "$(dirname "$0")"
cargo run --release --bin shot -- "${1:-shots}"
