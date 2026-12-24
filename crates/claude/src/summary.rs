//! Having Claude Code write the summary of a conversation, in a copy of it that isn't kept. Each one costs the
//! user something: it reads the whole conversation.

use serde_json::Value;

/// Built for tests, where nothing may ask the real `claude`.
pub const IS_FOR_TESTS: bool = cfg!(feature = "testing");
/// Names a program that runs instead of `claude`. Only read when built for tests.
pub const STAND_IN: &str = "TEIA_SUMMARY_STAND_IN";

/// What an agent tells the programs it starts about itself. This `claude` isn't part of it.
pub const OF_THE_AGENT: [&str; 11] = [
    "CLAUDECODE",
    "CLAUDE_PID",
    "CLAUDE_EFFORT",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_CHILD_NOTES_DIR",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_SSE_PORT",
];
/// By default, it's ten.
pub const RETRIES: (&str, &str) = ("CLAUDE_CODE_MAX_RETRIES", "2");

/// The heading that no summary goes without.
const NEEDED: &str = "## Where it stopped";
/// A reason is shown in a hover tip.
const LONGEST_REASON: usize = 200;

/// Reads the prompt from its input.
///
/// Without the user's own hooks and MCP servers, which could start work, and without teia's, which would take
/// the copy for the agent's conversation.
pub fn command(session: &str) -> Vec<String> {
    [
        "claude",
        "-p",
        "--resume",
        session,
        "--fork-session",
        "--no-session-persistence",
        "--output-format",
        "json",
        "--safe-mode",
        "--strict-mcp-config",
        // It takes every word after it for a tool, so it's the last.
        "--tools",
        "",
    ]
    .map(str::to_owned)
    .into()
}

/// The same for a shell, which finds `claude` as in a terminal.
pub fn shell_command(session: &str) -> String {
    let words = command(session);
    let words = words.iter().map(|word| crate::quoted(word));
    words.collect::<Vec<_>>().join(" ")
}

pub fn prompt(previous: &str) -> String {
    let previous = match previous.trim() {
        "" => "There is none.",
        previous => previous,
    };
    format!(
        "Write a summary of this conversation, for someone who comes back to it in a few weeks. \
Answer with the markdown only.

Use these headings, in this order, and leave out one that would be empty:
## About — one or two sentences
{NEEDED} — what works, what doesn't, and what was being done last
## What's next — open steps as `- [ ] `, the most useful one first
## Decisions — what was chosen and why, one per line. Keep the ones from the previous summary that still hold
## Files — the paths that matter, with a few words each

The words after each dash only explain it. Only say what the conversation shows. Don't say that work is \
finished unless it was checked. Use the conversation's language, but keep these headings.

The previous summary:
{previous}
"
    )
}

/// Why there's no summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Claude couldn't answer, so another time it may.
    Failed(String),
    /// It took its time, and was paid for. The same conversation would most likely end the same way.
    Rejected(String),
}

/// `errors` is what it said besides its answer, and `ended_well` whether it says that it worked.
pub fn read(output: &str, errors: &str, ended_well: bool) -> Result<String, Failure> {
    let Some(answer) = answer(output) else {
        let said = [errors, output].into_iter().find_map(reason);
        let said = said.unwrap_or_else(|| "Claude Code gave no answer".into());
        return Err(match ended_well {
            true => Failure::Rejected(said),
            false => Failure::Failed(said),
        });
    };
    let text = answer["result"].as_str().unwrap_or_default();
    if answer["is_error"] != false {
        let reason = reason(text).unwrap_or_else(|| "Claude Code gave no reason".into());
        return Err(Failure::Failed(reason));
    }
    let summary = without_fence(text.trim()).trim();
    if summary.lines().any(is_needed) {
        Ok(summary.into())
    } else {
        Err(Failure::Rejected("Claude's answer wasn't a summary".into()))
    }
}

/// Its last line of JSON. The user's shell can say something first, or as it ends.
fn answer(output: &str) -> Option<Value> {
    let mut lines = output.lines().rev();
    lines.find_map(|line| {
        let answer: Value = serde_json::from_str(line.trim()).ok()?;
        let is_answer = answer.get("result").is_some() || answer.get("is_error").is_some();
        is_answer.then_some(answer)
    })
}

fn is_needed(line: &str) -> bool {
    line.to_lowercase().starts_with(&NEEDED.to_lowercase())
}

/// Its first line, if that isn't too long.
fn reason(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    let short: String = line.chars().take(LONGEST_REASON).collect();
    let more = if short.len() < line.len() { "…" } else { "" };
    Some(format!("{short}{more}"))
}

/// Some answers are one big block of code.
fn without_fence(text: &str) -> &str {
    let inside = text.strip_prefix("```").and_then(|text| {
        let (_, text) = text.split_once('\n')?;
        text.strip_suffix("```")
    });
    inside.unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SUMMARY: &str =
        "## About\nReceipts\n\n## Where it stopped\nNothing sends yet.\n\n```\nlog\n```";

    fn answer(is_error: bool, text: &str) -> String {
        // `subtype` says so even when it failed.
        json!({ "subtype": "success", "is_error": is_error, "result": text }).to_string()
    }

    fn read_answer(is_error: bool, text: &str) -> Result<String, Failure> {
        read(&answer(is_error, text), "a warning", !is_error)
    }

    #[test]
    fn an_answer_is_a_summary_or_a_reason() {
        assert_eq!(read_answer(false, SUMMARY).as_deref(), Ok(SUMMARY));
        let fenced = format!("```markdown\n{SUMMARY}\n```");
        assert_eq!(read_answer(false, &fenced).as_deref(), Ok(SUMMARY));
        let capitals = SUMMARY.replace("it stopped", "It Stopped");
        assert_eq!(read_answer(false, &capitals), Ok(capitals));

        let failed = |reason: &str| Err(Failure::Failed(reason.into()));
        let rejected = |reason: &str| Err(Failure::Rejected(reason.into()));
        let login = "Not logged in · Please run /login";
        assert_eq!(read_answer(true, login), failed(login));
        assert_eq!(read_answer(true, SUMMARY), failed("## About"));
        let long = format!("{}…", "x".repeat(LONGEST_REASON));
        assert_eq!(read_answer(true, &"x".repeat(5000)), failed(&long));
        for other in ["Which files do you mean?", ""] {
            let wrong = "Claude's answer wasn't a summary";
            assert_eq!(read_answer(false, other), rejected(wrong));
        }
        let gone = "No conversation found";
        assert_eq!(
            read("", "\nNo conversation found\nx\n", false),
            failed(gone)
        );
        assert_eq!(read("Killed", "", false), failed("Killed"));
        assert_eq!(read("", "", true), rejected("Claude Code gave no answer"));
        let unknown = failed("Claude Code gave no reason");
        assert_eq!(read("{\"is_error\":true}", "", false), unknown);
    }

    #[test]
    fn what_the_shell_says_around_the_answer_is_passed_over() {
        let answer = answer(false, SUMMARY);
        let output = format!("Welcome back\n{{}}\n42\n{answer}\nlogout\n");
        assert_eq!(read(&output, "", true).as_deref(), Ok(SUMMARY));
    }

    #[test]
    fn the_command_holds_no_prompt_and_gives_no_tools() {
        let words = command("0-1-2");
        assert_eq!(words[..4], ["claude", "-p", "--resume", "0-1-2"]);
        assert_eq!(words[words.len() - 2..], ["--tools", ""]);
        let shell = shell_command("it's");
        assert!(shell.starts_with(r"'claude' '-p' '--resume' 'it'\''s' "));
        assert!(shell.ends_with(" '--tools' ''"));
    }

    #[test]
    fn the_previous_summary_is_carried_on() {
        assert!(prompt("Old").ends_with("The previous summary:\nOld\n"));
        assert!(prompt(" ").ends_with("\nThere is none.\n"));
        assert!(prompt("").contains("\n## Where it stopped — what works"));
    }
}
