#!/usr/bin/env bash
# Builds the mock into mock/dist: index.html, cipo_mock.js and cipo_mock_bg.wasm.
# `devenv shell` has what it needs. Elsewhere: rustup target add wasm32-unknown-unknown;
# cargo install wasm-bindgen-cli --version 0.2.130. Optional: wasm-opt (binaryen) makes the .wasm smaller.
# See it locally with: python3 -m http.server -d mock/dist
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release --target wasm32-unknown-unknown
rm -rf dist
wasm-bindgen --target web --no-typescript --out-dir dist \
    target/wasm32-unknown-unknown/release/cipo_mock.wasm
if command -v wasm-opt >/dev/null; then
    wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int \
        dist/cipo_mock_bg.wasm -o dist/cipo_mock_bg.wasm
fi
cp web/index.html dist/
ls -la dist
