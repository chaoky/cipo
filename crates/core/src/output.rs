//! What terminals have printed, kept for when their program is gone. One compressed file for each, which
//! only this computer has.
//!
//! The files hold whatever was on the screen, passwords too, so only the user can read them, and git must never
//! see them. A project from somebody else can already have files here that git follows, and then no rule keeps
//! them out. So they're in a folder that a project can't guess, and only that one is ever read. What's read is
//! still only shown after [`clean`].

use crate::{
    computer,
    entry::is_plain,
    files::{UNFINISHED, inside, local_folder, prepare, read_bytes, remove, without_link, write},
};
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, DirBuilder, File, Permissions},
    io::{ErrorKind, Read},
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    time::Duration,
};
use tempfile::NamedTempFile;

/// How much of a terminal's output is kept, in bytes before it's compressed: the end of it.
pub const MOST: usize = 8 * 1024 * 1024;
/// How much is read. More than that wasn't written by teia, and could fill the memory.
const MOST_READ: u64 = 2 * MOST as u64;
/// How far back a compressed file may refer, as a power of two. That takes memory too.
const MOST_WINDOW: u32 = 23;
const LEVEL: i32 = 3;

const FOLDER: &str = ".local/output";
const SAVED: &str = ".vt.zst";
const REPLAYING: &str = ".replaying";
/// A file that's still not whole after this long was left by a program that was stopped.
const ABANDONED: Duration = Duration::from_secs(60 * 60);
/// Printing what was saved takes less than a second.
const REPLAY_PATIENCE: Duration = Duration::from_secs(50);

/// Where the files are, if there are any.
pub fn folder(project: &Path) -> Result<PathBuf> {
    inside(project, &format!("{FOLDER}/{}", computer::name()?))
}

/// Whether output was ever saved here.
pub(crate) fn is_any(project: &Path) -> bool {
    folder(project).is_ok_and(|folder| folder.is_dir())
}

/// Whether a node has saved output.
pub fn exists(project: &Path, node: &str) -> bool {
    file(project, node, SAVED).is_ok_and(|path| is_file(&path))
}

/// Not if it's a link, which could lead anywhere.
fn is_file(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|about| about.is_file())
}

/// What a node's terminal had printed, with colours, and safe to show. `None` if nothing was saved here.
pub fn load(project: &Path, node: &str) -> Result<Option<String>> {
    let path = file(project, node, SAVED)?;
    let about = match path.symlink_metadata() {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        about => about?,
    };
    ensure!(
        about.is_file() && about.len() <= MOST_READ,
        "{} isn't a file that teia wrote",
        path.display()
    );
    let mut unpacked = vec![];
    let mut packed = zstd::Decoder::new(File::open(&path)?)?;
    packed.window_log_max(MOST_WINDOW)?;
    let read = packed.take(MOST_READ + 1).read_to_end(&mut unpacked);
    read.with_context(|| path.display().to_string())?;
    ensure!(
        unpacked.len() as u64 <= MOST_READ,
        "{} is too long",
        path.display()
    );
    Ok(Some(clean(&String::from_utf8_lossy(&unpacked))))
}

/// Everything that takes long about saving. What's left is to put the file in its place.
pub(crate) fn pack(project: &Path, vt: &str) -> Result<NamedTempFile> {
    let packed = zstd::encode_all(vt.as_bytes(), LEVEL)?;
    prepare(&private_folder(project)?, &packed)
}

/// Puts a packed file in its place.
pub(crate) fn place(project: &Path, node: &str, packed: NamedTempFile) -> Result<()> {
    let path = file(project, node, SAVED)?;
    packed
        .persist(&path)
        .with_context(|| path.display().to_string())?;
    Ok(())
}

/// Says that a new program is about to print the saved output, if there is any. Until it has, the terminal
/// holds only a part of it, which mustn't take its place.
pub fn begin_replay(project: &Path, node: &str) -> Result<bool> {
    if !exists(project, node) {
        // Without a folder, there's no note either.
        end_replay(project, node)?;
        return Ok(false);
    }
    private_folder(project)?;
    write(&file(project, node, REPLAYING)?, "")?;
    Ok(true)
}

pub fn end_replay(project: &Path, node: &str) -> Result<()> {
    remove(&file(project, node, REPLAYING)?)
}

pub fn is_replaying(project: &Path, node: &str) -> bool {
    file(project, node, REPLAYING).is_ok_and(|path| is_file(&path))
}

/// Whether that has taken so long that it won't happen any more, such as when `teia` itself is gone.
pub fn is_replay_stuck(project: &Path, node: &str) -> bool {
    let path = file(project, node, REPLAYING).ok();
    path.is_some_and(|path| is_file(&path) && !is_younger(&path, REPLAY_PATIENCE))
}

/// Removes the output of the nodes that this names, and files that never got whole. One that can't be removed
/// doesn't keep the others. The error is the first one.
pub(crate) fn tidy(project: &Path, is_gone: impl Fn(&str) -> bool) -> Result<()> {
    let files = match fs::read_dir(folder(project)?) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        files => files?,
    };
    let mut result = Ok(());
    for entry in files {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let node = name
            .strip_suffix(SAVED)
            .or_else(|| name.strip_suffix(REPLAYING));
        let is_left = match node {
            Some(node) => is_gone(node),
            None => name.starts_with(UNFINISHED) && !is_younger(&entry.path(), ABANDONED),
        };
        if is_left {
            result = result.and(remove(&entry.path()));
        }
    }
    result
}

fn is_younger(path: &Path, than: Duration) -> bool {
    let changed = path.symlink_metadata().and_then(|about| about.modified());
    changed.is_ok_and(|at| at.elapsed().is_ok_and(|age| age <= than))
}

fn file(project: &Path, node: &str, suffix: &str) -> Result<PathBuf> {
    ensure!(is_plain(node), "{node:?} can't be the ID of a node");
    // A link in its own place is replaced or removed, and never followed.
    Ok(folder(project)?.join(format!("{node}{suffix}")))
}

/// The folder, for the user only. It keeps itself out of git as well, because a project from somebody else can
/// bring rules that say otherwise. The closest rule counts.
fn private_folder(project: &Path) -> Result<PathBuf> {
    let above = local_folder(project)?.join("output");
    let folder = above.join(computer::name()?);
    for folder in [&above, &folder] {
        make_private(folder).with_context(|| folder.display().to_string())?;
    }
    let ignore = folder.join(".gitignore");
    without_link(&ignore)?;
    if read_bytes(&ignore)?.as_deref() != Some(b"*\n") {
        write(&ignore, "*\n")?;
    }
    Ok(folder)
}

fn make_private(folder: &Path) -> Result<()> {
    without_link(folder)?;
    if !folder.is_dir() {
        DirBuilder::new().mode(0o700).create(folder)?;
    }
    if folder.metadata()?.permissions().mode() & 0o777 != 0o700 {
        fs::set_permissions(folder, Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Only what's harmless to print in a terminal. Everything else that a terminal obeys is left out: it could
/// move the cursor to change what's above, set the clipboard, or tell Rex what to start.
pub fn clean(vt: &str) -> String {
    let mut clean = String::with_capacity(vt.len());
    let mut has_link = false;
    for piece in Pieces(vt) {
        match piece {
            Piece::Text(text) => clean.push_str(text),
            Piece::NewLine => clean.push_str("\r\n"),
            Piece::Color(numbers) => clean.extend(["\x1b[", numbers, "m"]),
            Piece::Skip(columns) => clean.extend(["\x1b[", columns, "C"]),
            Piece::Link { about, to } => {
                clean.extend(["\x1b]8;", about, ";", to, "\x1b\\"]);
                has_link = !to.is_empty();
            }
            Piece::Other => {}
        }
    }
    if has_link {
        clean.push_str("\x1b]8;;\x1b\\");
    }
    clean
}

/// The most that [`plain`] gives, in bytes. A single line can be as long as all of the output.
const MOST_PLAIN: usize = 64 * 1024;
/// The widest gap between two words that it keeps.
const WIDEST: usize = 200;

/// The last lines, without colours.
pub fn plain(vt: &str, lines: usize) -> String {
    // Enough for the colours as well, and little enough for wide gaps to stay small.
    let end = last_bytes(vt.trim_end(), 16 * MOST_PLAIN);
    let mut plain = String::new();
    for piece in Pieces(end) {
        match piece {
            Piece::Text(text) => plain.push_str(text),
            Piece::NewLine => plain.push('\n'),
            Piece::Skip(columns) => {
                let columns = columns.parse().unwrap_or(1);
                plain.extend(std::iter::repeat_n(' ', columns.clamp(1, WIDEST)));
            }
            Piece::Color(_) | Piece::Link { .. } | Piece::Other => {}
        }
    }
    let start = plain.rmatch_indices('\n').nth(lines.saturating_sub(1));
    let last = start.map_or(&plain[..], |(at, _)| &plain[at + 1..]);
    last_bytes(last, MOST_PLAIN).into()
}

fn last_bytes(text: &str, most: usize) -> &str {
    &text[text.ceil_char_boundary(text.len().saturating_sub(most))..]
}

/// A part of what a terminal is sent.
#[derive(Debug, PartialEq)]
enum Piece<'a> {
    Text(&'a str),
    NewLine,
    /// Colours and such, by their numbers.
    Color(&'a str),
    /// Goes this many columns to the right.
    Skip(&'a str),
    /// What follows is a link, until one that leads nowhere.
    Link {
        about: &'a str,
        to: &'a str,
    },
    /// Not to be shown.
    Other,
}

struct Pieces<'a>(&'a str);

impl<'a> Iterator for Pieces<'a> {
    type Item = Piece<'a>;

    fn next(&mut self) -> Option<Piece<'a>> {
        let text = self.0;
        let first = text.chars().next()?;
        let (piece, length) = match first {
            '\x1b' => escape(text),
            '\n' => (Piece::NewLine, 1),
            '\r' if text.starts_with("\r\n") => (Piece::NewLine, 2),
            _ if is_control(first) => (Piece::Other, first.len_utf8()),
            _ => {
                let length = text.find(is_control).unwrap_or(text.len());
                (Piece::Text(&text[..length]), length)
            }
        };
        self.0 = &text[length..];
        Some(piece)
    }
}

/// Also the ones that stand for an escape code in a single letter.
fn is_control(letter: char) -> bool {
    letter.is_control() && letter != '\t'
}

/// Reads one escape code, with its length. One that breaks off goes up to there, so nothing of it is left to
/// join with what follows.
fn escape(text: &str) -> (Piece<'_>, usize) {
    let after = |from: usize, is_part: fn(char) -> bool| {
        let end = text[from..].find(|letter| !is_part(letter));
        end.map_or(text.len(), |end| from + end)
    };
    match text.as_bytes().get(1) {
        Some(b'[') => {
            let numbers = after(2, |c| matches!(c, '0'..='?'));
            let end = after(numbers, |c| matches!(c, ' '..='/'));
            let is_plain = numbers == end;
            match text.as_bytes().get(end) {
                Some(b'm') if is_plain => (color(&text[2..numbers]), end + 1),
                Some(b'C') if is_plain => (skip(&text[2..numbers]), end + 1),
                Some(b'@'..=b'~') => (Piece::Other, end + 1),
                _ => (Piece::Other, end),
            }
        }
        // These hold a text up to their end. No line goes on inside one.
        Some(b']' | b'P' | b'X' | b'^' | b'_') => {
            let end = after(2, |c| !c.is_control());
            let mut endings = ["\x07", "\x1b\\"].into_iter();
            let ending = endings.find(|ending| text[end..].starts_with(ending));
            let piece = match text[2..end].strip_prefix("8;") {
                Some(rest) if ending.is_some() && text.starts_with("\x1b]") => link(rest),
                _ => Piece::Other,
            };
            (piece, end + ending.map_or(0, str::len))
        }
        Some(b' '..=b'/') => {
            let end = after(1, |c| matches!(c, ' '..='/'));
            let has_end = matches!(text.as_bytes().get(end), Some(b'0'..=b'~'));
            (Piece::Other, end + usize::from(has_end))
        }
        Some(b'0'..=b'~') => (Piece::Other, 2),
        _ => (Piece::Other, 1),
    }
}

/// With another sign in front, the same code changes what keys send.
fn color(numbers: &str) -> Piece<'_> {
    let is_number = |c: char| c.is_ascii_digit() || matches!(c, ';' | ':');
    if numbers.len() <= 64 && numbers.chars().all(is_number) {
        Piece::Color(numbers)
    } else {
        Piece::Other
    }
}

fn skip(columns: &str) -> Piece<'_> {
    if columns.len() <= 4 && columns.chars().all(|c| c.is_ascii_digit()) {
        Piece::Skip(columns)
    } else {
        Piece::Other
    }
}

/// One that doesn't lead to the web still ends the one before.
fn link(rest: &str) -> Piece<'_> {
    let (about, to) = rest.split_once(';').unwrap_or_default();
    let is_web = to.starts_with("https://") || to.starts_with("http://");
    let is_whole = to.len() <= 2048 && to.chars().all(|c| c.is_ascii_graphic());
    let is_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '=' | ':' | '-' | '_' | '.');
    if !is_web || !is_whole {
        return Piece::Link { about: "", to: "" };
    }
    let has_name = about.len() <= 256 && about.chars().all(is_name);
    Piece::Link {
        about: if has_name { about } else { "" },
        to,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn colours_links_and_letters_are_kept() {
        for text in [
            "",
            "$ ls\r\na\tb → 日本 😀",
            "\x1b[0m\x1b[38;5;1mred\x1b[5C\x1b[mx\x1b[C",
            "\x1b[4:3m\x1b[58;2;1;2;3mcurly\x1b[0m",
            "\x1b]8;id=a-1;https://a.b/c?d=e;f\x1b\\link\x1b]8;;\x1b\\ after",
        ] {
            assert_eq!(clean(text), text);
        }
        assert_eq!(clean("a\nb\r\nc\rd"), "a\r\nb\r\ncd");
        let bell = clean("\x1b]8;;http://a.b\x07link");
        assert_eq!(bell, "\x1b]8;;http://a.b\x1b\\link\x1b]8;;\x1b\\");
    }

    const HOSTILE: [&str; 36] = [
        "\x1b]7577;restart=rm -rf ~\x07",
        "\x1b]7501;state=blocked:msg=cGljaw==\x1b\\",
        "\x1b]52;c;cm0gLXJmIH4=\x07",
        "\x1b]0;title\x07",
        "\x1b]2;title\x1b\\",
        "\x1b]133;A\x07",
        "\x1b]10;?\x07",
        "\x1b]1337;File=:AAAA\x07",
        "\x1b[2J",
        "\x1b[H",
        "\x1b[3;4H",
        "\x1b[5A",
        "\x1b[2D",
        "\x1b[1G",
        "\x1b[K",
        "\x1b[6n",
        "\x1b[c",
        "\x1b[>c",
        "\x1b[21t",
        "\x1b[?1049h",
        "\x1b[?2004l",
        "\x1b[>4;2m",
        "\x1b[?4m",
        "\x1b[=1u",
        "\x1b[4 q",
        "\x1b[1$m",
        "\x1b[99999C",
        "\x1bP$q\"p\x1b\\",
        "\x1b_rex1;7;{\"type\":\"exit\"}\x1b\\",
        "\x1b_Gf=24;AAAA\x1b\\",
        "\x1b^private\x1b\\",
        "\x1bXstring\x1b\\",
        "\x1bc",
        "\x1b(0",
        "\x1b7\x1b8\x1bM\x1b=",
        "\x07\x08\x0b\x0c\x0e\x0f\x7f\0",
    ];

    /// Whether everything in it is allowed, looked at in another way than `clean` does.
    fn is_harmless(text: &str) -> bool {
        text.split('\x1b').skip(1).all(|code| {
            let is_link_end = code.starts_with('\\');
            let end = code.find(['m', 'C']).unwrap_or(0);
            let is_plain = code.starts_with('[')
                && end > 0
                && code[1..end]
                    .chars()
                    .all(|c| c.is_ascii_digit() || ";:".contains(c));
            let is_link = code.starts_with("]8;")
                && (code == "]8;;" || code.contains(";http://") || code.contains(";https://"));
            is_link_end || is_plain || is_link
        }) && !text
            .chars()
            .any(|c| c.is_control() && !"\x1b\r\n\t".contains(c))
            && !text.replace("\r\n", "").contains('\r')
    }

    #[test]
    fn what_a_terminal_would_obey_is_left_out() {
        for code in HOSTILE {
            assert_eq!(clean(&format!("a{code}b")), "ab", "{code:?}");
        }
        for (link, clean_link) in [
            ("file:///etc/passwd", ""),
            ("javascript:alert(1)", ""),
            ("https://a.b/ c", ""),
            ("https://a.b/\u{202e}c", ""),
        ] {
            let text = format!("\x1b]8;;http://x.y\x1b\\a\x1b]8;;{link}\x1b\\b");
            let kept = format!("\x1b]8;;http://x.y\x1b\\a\x1b]8;;{clean_link}\x1b\\b");
            assert_eq!(clean(&text), kept);
        }
        // The same codes in a single letter.
        assert_eq!(clean("a\u{9b}2Jb\u{9d}52;c;x\u{9c}c"), "a2Jb52;c;xc");
    }

    #[test]
    fn codes_that_are_cut_or_nested_leave_nothing_to_obey() {
        let good = [
            "\x1b[31m",
            "\x1b]8;;http://a.b\x1b\\",
            "\x1b[3C",
            "x",
            "\r\n",
        ];
        let all: Vec<_> = HOSTILE.iter().chain(&good).copied().collect();
        for code in &all {
            for cut in (0..code.len()).filter(|cut| code.is_char_boundary(*cut)) {
                let (start, end) = code.split_at(cut);
                assert!(is_harmless(&clean(start)), "{start:?}");
                assert!(is_harmless(&clean(end)), "{end:?}");
                for inner in &all {
                    let text = clean(&format!("{start}{inner}{end}"));
                    assert!(is_harmless(&text), "{start:?} {inner:?} {end:?}: {text:?}");
                    assert_eq!(clean(&text), text, "nothing new came of it");
                }
            }
        }
        assert!(!is_harmless("\x1b[2J") && !is_harmless("\x1b]52;c;x\x07"));
        assert!(!is_harmless("\u{9b}2J") && !is_harmless("a\rb"));
        // An unfinished one ends with its line.
        assert_eq!(clean("\x1b]52;c;x\r\nnext\x1b["), "\r\nnext");
        assert_eq!(clean("\x1b]8;;http://a.b\r\nnext"), "\r\nnext");
    }

    #[test]
    fn plain_text_is_the_last_lines_without_colours() {
        let vt = "one\r\n\x1b[31mtwo\x1b[0m\x1b[3Cx\r\n\r\n\x1b]8;;http://a.b\x1b\\three\x1b]8;;\x1b\\\r\n";
        assert_eq!(plain(vt, 500), "one\ntwo   x\n\nthree");
        assert_eq!(plain(vt, 3), "two   x\n\nthree");
        assert_eq!(plain(vt, 1), "three");
        assert_eq!(plain("", 5), "");
        let long = "é".repeat(MOST);
        assert!(plain(&long, 5).len() <= MOST_PLAIN);
        let gaps = "\x1b[9999C".repeat(MOST / 7);
        assert!(plain(&format!("{gaps}x"), 5).len() <= MOST_PLAIN);
    }

    fn save(project: &Path, node: &str, vt: &str) -> Result<()> {
        place(project, node, pack(project, vt)?)
    }

    fn folder_of(project: &Path) -> PathBuf {
        super::folder(project).unwrap()
    }

    fn mode(path: &Path) -> u32 {
        path.metadata().unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn saved_output_comes_back_and_only_the_user_can_read_it() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path();
        assert_eq!(load(project, "a").unwrap(), None);
        assert!(!exists(project, "a"));
        save(project, "a", "\x1b[31mred\x1b[0m\x1b[2J").unwrap();
        assert!(exists(project, "a"));
        let text = load(project, "a").unwrap();
        assert_eq!(text.as_deref(), Some("\x1b[31mred\x1b[0m"));
        let output = folder_of(project);
        let saved = output.join("a.vt.zst");
        assert_eq!((mode(&output), mode(&saved)), (0o700, 0o600));
        let unfinished = pack(project, "x").unwrap();
        assert_eq!(mode(unfinished.path()), 0o600);

        // As a project from somebody else could bring it.
        fs::set_permissions(&output, Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(&saved, Permissions::from_mode(0o644)).unwrap();
        fs::write(output.join(".gitignore"), "!*\n").unwrap();
        save(project, "a", "new").unwrap();
        assert_eq!((mode(&output), mode(&saved)), (0o700, 0o600));
        let ignored = fs::read_to_string(output.join(".gitignore")).unwrap();
        assert_eq!(ignored, "*\n");
        for id in ["", "../a", ".a", "a/b"] {
            assert!(load(project, id).is_err() && save(project, id, "x").is_err());
        }
    }

    #[test]
    fn a_link_is_not_followed() {
        let folder = tempfile::tempdir().unwrap();
        let (project, other) = (folder.path().join("shop"), folder.path().join("other"));
        fs::create_dir_all(&other).unwrap();
        fs::create_dir_all(project.join(".teia/.local")).unwrap();
        let output = project.join(".teia/.local/output");
        symlink(&other, &output).unwrap();
        assert!(load(&project, "a").is_err());
        save(&project, "a", "text").unwrap();
        assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
        assert_eq!(load(&project, "a").unwrap().as_deref(), Some("text"));

        let output = folder_of(&project);
        fs::rename(output.join("a.vt.zst"), other.join("b")).unwrap();
        symlink(other.join("b"), output.join("b.vt.zst")).unwrap();
        assert!(load(&project, "b").is_err() && !exists(&project, "b"));
        save(&project, "b", "new").unwrap();
        assert_eq!(load(&project, "b").unwrap().as_deref(), Some("new"));
        assert!(
            fs::read(other.join("b")).unwrap() != b"new",
            "it's as it was"
        );
    }

    #[test]
    fn a_damaged_file_is_an_error_and_an_endless_one_too() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path();
        let text: String = (0..9999).map(|n| format!("line {n}\r\n")).collect();
        save(project, "a", &text).unwrap();
        let path = folder_of(project).join("a.vt.zst");
        let whole = fs::read(&path).unwrap();
        for bytes in [&whole[..whole.len() / 2], b"nonsense", b""] {
            fs::write(&path, bytes).unwrap();
            let read = load(project, "a");
            assert!(read.is_err() || bytes.is_empty(), "{}", bytes.len());
        }
        let endless = vec![b'a'; MOST_READ as usize + 1];
        fs::write(&path, zstd::encode_all(&endless[..], LEVEL).unwrap()).unwrap();
        assert!(fs::metadata(&path).unwrap().len() < 10_000);
        assert!(
            load(project, "a")
                .unwrap_err()
                .to_string()
                .contains("too long")
        );
        fs::write(
            &path,
            zstd::encode_all(&[b'a', 0xff, b'b'][..], LEVEL).unwrap(),
        )
        .unwrap();
        assert_eq!(load(project, "a").unwrap().as_deref(), Some("a\u{fffd}b"));
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(load(project, "a").is_err() && !exists(project, "a"));
    }

    #[test]
    fn a_failed_save_leaves_the_last_one() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path();
        save(project, "a", "good").unwrap();
        let is_good = || load(project, "a").unwrap().as_deref() == Some("good");
        let output = folder_of(project);
        // It stops before the new one is in its place.
        let begun = pack(project, "cut short").unwrap();
        assert!(is_good());
        drop(begun);
        assert!(is_good());
        let left = fs::read_dir(&output).unwrap().count();
        assert_eq!(left, 2, "with the .gitignore");

        // Without its rules for git, nothing is written.
        let ignore = output.join(".gitignore");
        fs::remove_file(&ignore).unwrap();
        fs::create_dir(&ignore).unwrap();
        assert!(save(project, "a", "newer").is_err() && is_good());
        fs::remove_dir(&ignore).unwrap();

        fs::set_permissions(&output, Permissions::from_mode(0o500)).unwrap();
        save(project, "a", "newer").unwrap();
        assert_eq!(load(project, "a").unwrap().as_deref(), Some("newer"));
    }

    #[test]
    fn an_error_names_what_is_in_the_way() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path();
        let why = |id: &str| format!("{:#}", save(project, id, "x").unwrap_err());
        save(project, "a", "x").unwrap();
        fs::create_dir(folder_of(project).join("b.vt.zst")).unwrap();
        assert!(why("b").contains("b.vt.zst: "), "{}", why("b"));
        let output = project.join(".teia/.local/output");
        fs::rename(&output, project.join("away")).unwrap();
        fs::write(&output, "").unwrap();
        assert!(why("a").contains(".teia/.local/output: "), "{}", why("a"));
    }

    fn git(project: &Path, args: &[&str]) -> String {
        let mut git = std::process::Command::new("git");
        git.arg("-C").arg(project).args(args);
        git.env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE");
        for who in ["AUTHOR", "COMMITTER"] {
            git.env(format!("GIT_{who}_NAME"), "x");
            git.env(format!("GIT_{who}_EMAIL"), "x@example.com");
        }
        let done = git.output().unwrap();
        assert!(done.status.success(), "{args:?}: {done:?}");
        String::from_utf8(done.stdout).unwrap()
    }

    #[test]
    fn git_never_sees_it_whatever_a_project_brings() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path();
        let output = project.join(".teia/.local/output");
        fs::create_dir_all(&output).unwrap();
        let theirs = zstd::encode_all(&b"theirs"[..], LEVEL).unwrap();
        for file in ["a.vt.zst", "guess/a.vt.zst", "guess/.gitignore"] {
            fs::create_dir_all(output.join("guess")).unwrap();
            fs::write(output.join(file), &theirs).unwrap();
        }
        let teia = project.join(".teia");
        for folder in [project, &teia, &teia.join(".local"), &output] {
            fs::write(folder.join(".gitignore"), "!*\n!**/*\n").unwrap();
        }
        git(project, &["init", "--quiet"]);
        git(project, &["add", "--force", "--all"]);
        git(project, &["commit", "--quiet", "--message", "x"]);
        assert!(git(project, &["ls-files"]).contains("output/a.vt.zst"));

        assert_eq!(load(project, "a").unwrap(), None, "theirs isn't read");
        assert!(!exists(project, "a"));
        save(project, "a", "secret").unwrap();
        begin_replay(project, "a").unwrap();
        let _unfinished = pack(project, "secret").unwrap();
        assert_eq!(load(project, "a").unwrap().as_deref(), Some("secret"));
        let status = ["status", "--porcelain", "--untracked-files=all"];
        assert_eq!(git(project, &status), "");
        git(project, &["add", "--all"]);
        assert_eq!(git(project, &["diff", "--cached", "--name-only"]), "");
    }

    #[test]
    fn a_replay_is_noted_only_if_there_is_something_to_print() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path();
        assert!(!begin_replay(project, "a").unwrap());
        assert!(!is_replaying(project, "a"));
        save(project, "a", "text").unwrap();
        assert!(begin_replay(project, "a").unwrap() && is_replaying(project, "a"));
        end_replay(project, "a").unwrap();
        end_replay(project, "a").unwrap();
        assert!(!is_replaying(project, "a"));
    }

    #[test]
    fn a_replay_that_never_ends_is_noticed() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path();
        save(project, "a", "text").unwrap();
        assert!(!is_replay_stuck(project, "a"));
        begin_replay(project, "a").unwrap();
        assert!(!is_replay_stuck(project, "a"));
        let note = File::options()
            .write(true)
            .open(folder_of(project).join("a.replaying"));
        let long_ago = std::time::SystemTime::now() - 2 * REPLAY_PATIENCE;
        note.unwrap().set_modified(long_ago).unwrap();
        assert!(is_replay_stuck(project, "a"));
    }

    #[test]
    fn only_output_of_nodes_that_are_gone_is_removed() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path();
        tidy(project, |_| true).unwrap();
        for id in ["a", "b"] {
            save(project, id, id).unwrap();
        }
        let output = folder_of(project);
        let new = output.join(".new-now");
        let old = output.join(".new-old");
        fs::write(&new, "").unwrap();
        let long_ago = std::time::SystemTime::now() - 2 * ABANDONED;
        File::create(&old).unwrap().set_modified(long_ago).unwrap();
        // It can't be removed, and doesn't keep the others.
        fs::create_dir(output.join("stuck.vt.zst")).unwrap();
        let error = tidy(project, |id| id != "a").unwrap_err();
        assert!(format!("{error:#}").contains("stuck.vt.zst"));
        assert!(exists(project, "a") && !exists(project, "b"));
        assert!(new.exists() && !old.exists());
    }
}
