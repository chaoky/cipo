use anyhow::{Context, Result, bail};
use cipo::Config;
use cipo_core::Actor;
use std::{
    env, io,
    path::{Path, PathBuf},
    sync::Arc,
};

const USAGE: &str = "usage: cipo [project folder]
       cipo mcp      Claude's tools, started by Claude Code
       cipo session  Notes which conversation is open, also started by Claude Code
       cipo turn     Notes that a conversation is in use, also started by Claude Code
       cipo message  Says whether a message may be sent now, also started by Claude Code";
const NOT_CLAUDE: &str = "this isn't from Claude Code";

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let first = args.next();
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
                    let by = Actor::Agent(read(claude::NODE)?);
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
        Some(arg) if arg == claude::SESSION_COMMAND => {
            // Nothing is printed, because Claude would read it.
            let input = io::read_to_string(io::stdin())?;
            let opened = claude::opened(&input).context(NOT_CLAUDE)?;
            let socket = env::var_os(claude::INBOX).map(PathBuf::from);
            let (project, node) = (project()?, read(claude::NODE)?);
            cipo::follow_session(&project, &node, opened, socket)?;
            // The name can wait for the next prompt.
            let _ = tell_name(&project, &node, &input, "SessionStart");
            Ok(())
        }
        Some(arg) if arg == claude::TURN_COMMAND => {
            // An error would stop the prompt.
            let _ = turn(project, read);
            Ok(())
        }
        Some(arg) if arg == claude::MESSAGE_COMMAND => {
            let input = io::read_to_string(io::stdin())?;
            let receiver = claude::receiver_of(&input).context(NOT_CLAUDE)?;
            let config = Config::new(project()?)?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            if let Err(reason) = runtime.block_on(cipo::check_message(&config, &receiver))? {
                println!("{}", claude::refusal(&reason));
            }
            Ok(())
        }
        Some(arg) if arg.to_string_lossy().starts_with('-') => bail!(USAGE),
        folder => {
            let folder = folder.map_or_else(|| PathBuf::from("."), PathBuf::from);
            let folder = folder.canonicalize().unwrap_or(folder);
            if let Some(above) = cipo_core::map_above(&folder) {
                bail!(
                    "{} has no map, but {} has one. To open that: cipo {}\n\
                     To start a map here anyway, make an empty .cipo folder in it.",
                    folder.display(),
                    above.display(),
                    above.display()
                );
            }
            cipo::run(folder)
        }
    }
}

fn turn(
    project: impl Fn() -> Result<PathBuf>,
    read: impl Fn(&'static str) -> Result<String>,
) -> Result<()> {
    let input = io::read_to_string(io::stdin())?;
    let session = claude::session_of(&input).context(NOT_CLAUDE)?;
    let (project, node) = (project()?, read(claude::NODE)?);
    cipo::note_turn(&project, &node, session)?;
    tell_name(&project, &node, &input, "UserPromptSubmit")
}

/// The only thing these hooks print, as JSON that Claude Code reads and the model doesn't.
fn tell_name(project: &Path, node: &str, input: &str, event: &str) -> Result<()> {
    let told = claude::title_of(input);
    if let Some(title) = cipo::agree_on_name(project, node, told.as_deref())? {
        println!("{}", claude::renamed(event, &title));
    }
    Ok(())
}
