//! Embeds the example project, `examples/bike-shop`, as the mock's files, and the notes in `demo-notes`,
//! which a demo page can ask for in its address.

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
    let demo_notes_folder = Path::new("demo-notes");
    println!("cargo:rerun-if-changed={}", demo_notes_folder.display());
    let mut demo_notes = vec![];
    walk(demo_notes_folder, &mut demo_notes);
    demo_notes.sort();
    let demo_note_lines: String = demo_notes
        .iter()
        .map(|file| {
            let id = file.file_stem().unwrap().to_string_lossy();
            let full = fs::canonicalize(file).unwrap();
            format!("    ({id:?}, include_bytes!({:?})),\n", full.display())
        })
        .collect();
    let code = format!(
        "pub const EXAMPLE: &[(&str, &[u8])] = &[\n{lines}];\n\
         /// Notes that only a demo page's address brings in, by their ID.\n\
         pub const DEMO_NOTES: &[(&str, &[u8])] = &[\n{demo_note_lines}];\n"
    );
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
