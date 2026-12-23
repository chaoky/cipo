use anyhow::{Context, Result, bail};
use std::{env, path::PathBuf};

const USAGE: &str = "usage: teia [project folder]
       teia mcp    Claude's tools, started by Claude Code";

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let first = args.next();
    if args.next().is_some() {
        bail!(USAGE);
    }
    match first {
        Some(arg) if arg == "mcp" => {
            let read = |name| env::var(name).with_context(|| format!("{name} isn't set"));
            mcp_client::serve(mcp_client::Tools {
                project: read(claude::PROJECT)?.into(),
                node: read(claude::NODE)?,
            })
        }
        Some(arg) if arg.to_string_lossy().starts_with('-') => bail!(USAGE),
        folder => app::run(folder.map_or_else(|| PathBuf::from("."), PathBuf::from)),
    }
}
