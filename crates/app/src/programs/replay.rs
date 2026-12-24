//! `teia replay`: prints what a node's last terminal had printed, and then becomes the new shell. So Rex has
//! all of it as one history.

use anyhow::{Result, bail};
use std::{
    ffi::OsString,
    io::{self, Write},
    os::unix::process::CommandExt,
    path::Path,
    process::Command,
    thread,
    time::Duration,
};
use teia_core::output;

/// Its name on the command line.
pub const COMMAND: &str = "replay";

const SEPARATOR: &str = "── earlier output ──";
const UNREADABLE: &str = "The earlier output can't be read";

/// How long Rex may take to read what's still on its way to it, which is 64 kB at most.
const ARRIVING: Duration = Duration::from_millis(50);

/// Returns only if the shell can't start. Whatever is wrong with the saved output, it starts.
pub fn replay(project: &Path, node: &str, shell: &[OsString]) -> Result<()> {
    let Some((program, args)) = shell.split_first() else {
        bail!("there's no shell to start");
    };
    print(&shown(output::load(project, node)));
    thread::sleep(ARRIVING);
    // Without this, the terminal would never be saved again.
    if let Err(error) = output::end_replay(project, node) {
        print(&note(&format!(
            "What this terminal prints can't be saved: {error:#}"
        )));
    }
    Err(Command::new(program).args(args).exec().into())
}

/// The shell is more important than what comes before it.
fn print(text: &str) {
    let mut out = io::stdout().lock();
    let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
}

fn shown(saved: Result<Option<String>>) -> String {
    match saved {
        Ok(Some(text)) if !text.is_empty() => {
            let end = if text.ends_with('\n') { "" } else { "\r\n" };
            format!("{text}{end}{}", note(SEPARATOR))
        }
        Ok(_) => String::new(),
        Err(_) => note(UNREADABLE),
    }
}

/// From teia itself, so it's dim.
fn note(text: &str) -> String {
    format!("\x1b[0;2m{text}\x1b[0m\r\n")
}

/// What to show of a node whose terminal can't run now.
pub fn read_only(saved: Result<Option<String>>) -> String {
    match saved {
        Ok(Some(text)) => text,
        Ok(None) => note("No saved output on this computer"),
        Err(_) => note(UNREADABLE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;

    #[test]
    fn a_line_divides_old_output_from_new() {
        let shown = |text: &str| shown(Ok(Some(text.into())));
        let line = "\x1b[0;2m── earlier output ──\x1b[0m\r\n";
        assert_eq!(shown("$ ls\r\n$ "), format!("$ ls\r\n$ \r\n{line}"));
        assert_eq!(shown("done\r\n"), format!("done\r\n{line}"));
        assert_eq!(shown(""), "");
        assert_eq!(super::shown(Ok(None)), "");
        assert!(super::shown(Err(anyhow!("x"))).contains("can't be read"));
    }
}
