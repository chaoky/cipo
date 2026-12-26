//! The Rust that `build.rs` generates from `slint/`.
//!
//! Hidden from rust-analyzer, which can need many gigabytes to load a large generated UI. The price
//! is that the editor does not know the generated types; `cargo check` still checks everything.
#[cfg(not(rust_analyzer))]
slint::include_modules!();
