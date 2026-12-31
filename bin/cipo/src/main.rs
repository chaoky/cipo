use anyhow::{Context, Result, bail};
use cipo::{Config, MapAboveNotice};
use cipo_core::Actor;
use harness_client::{Harness, Hook};
use std::{
    env, io,
    path::{Path, PathBuf},
    sync::Arc,
};

const USAGE: &str = "usage: cipo [project folder]
       cipo mcp      Claude's tools, started by Claude Code
       cipo session  Notes which conversation is open, also started by Claude Code
       cipo turn     Notes that a conversation is in use, also started by Claude Code
       cipo message  Says whether a message may be sent now, also started by Claude Code
       cipo default-config  Prints a config.lua that sets every key, to start your own from";
const NOT_FROM_HARNESS: &str = "this isn't from the harness";

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let first = args.next();
    if args.next().is_some() {
        bail!(USAGE);
    }
    let read = |name| env::var(name).with_context(|| format!("{name} isn't set"));
    let project = || read(harness_client::PROJECT_ENV_VAR).map(PathBuf::from);
    // The hooks are told only of the one harness there is.
    let harness = Harness::default();
    match first {
        Some(arg) if arg == "mcp" => {
            let config = Arc::new(Config::new(project()?)?);
            mcp_tools_server::serve(mcp_tools_server::McpToolServer {
                project: config.project.clone(),
                node: read(harness_client::NODE_ENV_VAR)?,
                start_agent: {
                    let config = config.clone();
                    Box::new(move |id| {
                        let config = config.clone();
                        Box::pin(async move { cipo::start_agent(&config, &id).await })
                    })
                },
                start_terminal: {
                    let config = config.clone();
                    Box::new(move |id| {
                        let config = config.clone();
                        Box::pin(async move { cipo::start_terminal(&config, &id).await })
                    })
                },
                stop: {
                    let config = config.clone();
                    let by = Actor::Agent(read(harness_client::NODE_ENV_VAR)?);
                    Box::new(move |id| {
                        let (config, by) = (config.clone(), by.clone());
                        Box::pin(async move { cipo::stop(&config, &id, &by).await })
                    })
                },
                ask: {
                    let config = config.clone();
                    Box::new(move |ids| {
                        let config = config.clone();
                        Box::pin(async move { cipo::ask_programs(&config, &ids).await })
                    })
                },
                close: Box::new(move |terminal| {
                    let config = config.clone();
                    Box::pin(async move { cipo::close_terminal(&config, &terminal).await })
                }),
            })
        }
        Some(arg) if arg == harness_client::SESSION_COMMAND => {
            // Nothing is printed, because Claude would read it.
            let input = io::read_to_string(io::stdin())?;
            let opened = harness.opened(&input).context(NOT_FROM_HARNESS)?;
            let socket = env::var_os(harness.inbox_variable()).map(PathBuf::from);
            let (project, node) = (project()?, read(harness_client::NODE_ENV_VAR)?);
            cipo::follow_session(&project, &node, opened, socket)?;
            // The name can wait for the next prompt.
            let _ = tell_name(harness, &project, &node, &input, Hook::Session);
            Ok(())
        }
        Some(arg) if arg == harness_client::TURN_COMMAND => {
            // An error would stop the prompt.
            let _ = turn(harness, project, read);
            Ok(())
        }
        Some(arg) if arg == harness_client::MESSAGE_COMMAND => {
            let input = io::read_to_string(io::stdin())?;
            let receiver = harness.receiver_of(&input).context(NOT_FROM_HARNESS)?;
            let config = Config::new(project()?)?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            if let Err(reason) = runtime.block_on(cipo::check_message(&config, &receiver))? {
                println!("{}", harness.refusal(&reason));
            }
            Ok(())
        }
        Some(arg) if arg == "default-config" => {
            print!("{}", cipo_keybinds::default_config_lua());
            Ok(())
        }
        Some(arg) if arg.to_string_lossy().starts_with('-') => bail!(USAGE),
        folder => {
            let folder = folder.map_or_else(|| PathBuf::from("."), PathBuf::from);
            let folder = folder.canonicalize().unwrap_or(folder);
            if let Some(notice) = MapAboveNotice::for_folder(&folder) {
                eprintln!("{}", notice.text_for_terminal());
            }
            cipo::run(folder)
        }
    }
}

fn turn(
    harness: Harness,
    project: impl Fn() -> Result<PathBuf>,
    read: impl Fn(&'static str) -> Result<String>,
) -> Result<()> {
    let input = io::read_to_string(io::stdin())?;
    let session = harness.session_of(&input).context(NOT_FROM_HARNESS)?;
    let (project, node) = (project()?, read(harness_client::NODE_ENV_VAR)?);
    cipo::note_turn(&project, &node, session)?;
    tell_name(harness, &project, &node, &input, Hook::Turn)
}

/// The only thing these hooks print, as JSON that the harness reads and the model doesn't.
fn tell_name(harness: Harness, project: &Path, node: &str, input: &str, hook: Hook) -> Result<()> {
    let told = harness.title_of(input);
    if let Some(title) = cipo::agree_on_name(project, node, told.as_deref())? {
        println!("{}", harness.renamed(hook, &title));
    }
    Ok(())
}
