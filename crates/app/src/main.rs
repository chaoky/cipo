use anyhow::{Context, Result, bail};
use app::{Config, Try};
use std::{env, ffi::OsString, io, path::PathBuf, sync::Arc};
use teia_core::Actor;

const USAGE: &str = "usage: teia [project folder]
       teia mcp      Claude's tools, started by Claude Code
       teia session  Notes which conversation is open, also started by Claude Code
       teia turn     Notes that a conversation has gone on, also started by Claude Code
       teia message  Says whether a message may be sent now, also started by Claude Code
       teia summarise <node>  Writes the summary of a sleeping agent, if it's out of date
       teia replay <project> <node> -- <shell>  Prints what a terminal had printed, and starts its shell";
const NOT_CLAUDE: &str = "this isn't from Claude Code";

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let first = args.next();
    if first.as_deref() == Some(app::SUMMARISE.as_ref()) {
        return summarise(args);
    }
    if first.as_deref() == Some(app::REPLAY.as_ref()) {
        return replay(args);
    }
    if args.next().is_some() {
        bail!(USAGE);
    }
    let read = |name| env::var(name).with_context(|| format!("{name} isn't set"));
    let project = || read(claude::PROJECT).map(PathBuf::from);
    match first {
        Some(arg) if arg == "mcp" => {
            let config = Arc::new(Config::new(project()?)?);
            mcp_client::serve(mcp_client::Tools {
                project: config.project.clone(),
                node: read(claude::NODE)?,
                start_agent: {
                    let config = config.clone();
                    Box::new(move |id| {
                        let config = config.clone();
                        Box::pin(async move { app::start_agent(&config, &id).await })
                    })
                },
                start_terminal: {
                    let config = config.clone();
                    Box::new(move |id| {
                        let config = config.clone();
                        Box::pin(async move { app::start_terminal(&config, &id).await })
                    })
                },
                stop: {
                    let config = config.clone();
                    let by = Actor::Agent(read(claude::NODE)?);
                    Box::new(move |id| {
                        let (config, by) = (config.clone(), by.clone());
                        Box::pin(async move { app::stop(&config, &id, &by).await })
                    })
                },
                ask: {
                    let config = config.clone();
                    Box::new(move |id| {
                        let config = config.clone();
                        Box::pin(async move { app::ask_program(&config, &id).await })
                    })
                },
                save: {
                    let config = config.clone();
                    Box::new(move |id| {
                        let config = config.clone();
                        Box::pin(async move { app::save_output(&config, &id).await })
                    })
                },
                output: {
                    let config = config.clone();
                    Box::new(move |id| {
                        let config = config.clone();
                        Box::pin(async move { app::read_output(&config, &id).await })
                    })
                },
                close: Box::new(move |terminal| {
                    let config = config.clone();
                    Box::pin(async move { app::close_terminal(&config, &terminal).await })
                }),
            })
        }
        Some(arg) if arg == claude::SESSION_COMMAND => {
            // Nothing is printed, because Claude would read it.
            let input = io::read_to_string(io::stdin())?;
            let opened = claude::opened(&input).context(NOT_CLAUDE)?;
            app::follow_session(&project()?, &read(claude::NODE)?, opened)
        }
        Some(arg) if arg == claude::TURN_COMMAND => {
            // An error would stop the prompt, or keep the agent going. The summary only comes later without it.
            if let Ok(Some(answer)) = turn(project, read) {
                println!("{answer}");
            }
            Ok(())
        }
        Some(arg) if arg == claude::MESSAGE_COMMAND => {
            let input = io::read_to_string(io::stdin())?;
            let receiver = claude::receiver_of(&input).context(NOT_CLAUDE)?;
            let config = Config::new(project()?)?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            if let Err(reason) = runtime.block_on(app::check_message(&config, &receiver))? {
                println!("{}", claude::refusal(&reason));
            }
            Ok(())
        }
        Some(arg) if arg.to_string_lossy().starts_with('-') => bail!(USAGE),
        folder => app::run(folder.map_or_else(|| PathBuf::from("."), PathBuf::from)),
    }
}

/// What Claude is to read with its prompt, if anything.
fn turn(
    project: impl Fn() -> Result<PathBuf>,
    read: impl Fn(&'static str) -> Result<String>,
) -> Result<Option<String>> {
    let input = io::read_to_string(io::stdin())?;
    let turn = claude::turn_of(&input).context(NOT_CLAUDE)?;
    app::note_turn(&project()?, &read(claude::NODE)?, turn)
}

/// Returns only if there's no shell.
fn replay(mut args: impl Iterator<Item = OsString>) -> Result<()> {
    let (project, node, divider) = (args.next(), args.next(), args.next());
    let node = node.and_then(|node| node.into_string().ok());
    let (Some(project), Some(node), Some(_)) = (project, node, divider.filter(|d| d == "--"))
    else {
        bail!(USAGE);
    };
    app::replay(project.as_ref(), &node, &args.collect::<Vec<_>>())
}

/// By hand, it's for the project in this folder. teia also says which try came before.
fn summarise(mut args: impl Iterator<Item = OsString>) -> Result<()> {
    let node = args.next().and_then(|node| node.into_string().ok());
    let last = match args.next() {
        None => Try::Any,
        Some(last) => Try::After(match last.to_str().and_then(|last| last.parse().ok()) {
            Some(0) => None,
            Some(last) => Some(last),
            None => bail!(USAGE),
        }),
    };
    let (Some(node), None) = (node, args.next()) else {
        bail!(USAGE);
    };
    let project = env::var_os(claude::PROJECT).map_or_else(|| ".".into(), PathBuf::from);
    app::summarise(&Config::new(project)?, &node, last)
}
