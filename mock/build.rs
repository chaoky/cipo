//! Embeds the example project, `examples/bike-shop`, as the mock's files.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn main() {
    let root = Path::new("../examples/bike-shop");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut files = vec![];
    walk(root, &mut files);
    files.sort();
    let lines: String = files
        .iter()
        .map(|file| {
            let name = file.strip_prefix(root).unwrap().display().to_string();
            let full = fs::canonicalize(file).unwrap();
            format!("    ({name:?}, include_bytes!({:?})),\n", full.display())
        })
        .collect();
    let code = format!("pub const EXAMPLE: &[(&str, &[u8])] = &[\n{lines}];\n");
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("example.rs");
    fs::write(out, code).unwrap();
}

/// Every file, without what only means something on one computer.
fn walk(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.ends_with(".local") {
            continue;
        }
        if path.is_dir() {
            walk(&path, files);
        } else {
            files.push(path);
        }
    }
}
