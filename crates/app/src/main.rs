use anyhow::{Context, Result, bail};
use app::Config;
use std::{env, io, path::PathBuf, sync::Arc};

const USAGE: &str = "usage: teia [project folder]
       teia mcp      Claude's tools, started by Claude Code
       teia session  Notes which conversation is open, also started by Claude Code
       teia message  Says whether a message may be sent now, also started by Claude Code";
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
                        Box::pin(async move { app::start_agent(&config, &id).await })
                    })
                },
                ask: {
                    let config = config.clone();
                    Box::new(move |id| {
                        let config = config.clone();
                        Box::pin(async move { app::ask_program(&config, &id).await })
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
            let session = claude::session_of(&input).context(NOT_CLAUDE)?;
            app::follow_session(&project()?, &read(claude::NODE)?, session)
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
