//! What the made-up programs say. Change this to try the window with other programs.

use app::{AttentionRequestFromProgram, ProgramActivity};
use cipo_core::Kind;

/// A line of a terminal, with its colour.
#[derive(Clone)]
pub struct Line {
    pub text: String,
    pub color: [u8; 3],
}

pub const TEXT: [u8; 3] = [0xff, 0xe3, 0xe9];
const SOFT: [u8; 3] = [0xd9, 0x9f, 0xb1];
const PINK: [u8; 3] = [0xff, 0x8f, 0xb5];
pub const YELLOW: [u8; 3] = [0xff, 0xd8, 0x4a];
const CYAN: [u8; 3] = [0x83, 0xdc, 0xf0];

/// What's running when the mock opens.
pub fn running() -> Vec<(&'static str, ProgramActivity)> {
    vec![
        ("root", ProgramActivity::Idle),
        (
            "pay",
            ProgramActivity::Working("Wiring the card form".into()),
        ),
        (
            "card",
            ProgramActivity::NeedsYou("Stripe or Adyen for the card provider?".into()),
        ),
        (
            "cart",
            ProgramActivity::Working("Fixing the tax on the total".into()),
        ),
        (
            "stock",
            ProgramActivity::NeedsYou("3 products have no code. Skip them?".into()),
        ),
        ("content", ProgramActivity::Working(String::new())),
        ("photo", ProgramActivity::Idle),
        ("dev", ProgramActivity::Working(String::new())),
        ("feed", ProgramActivity::Working(String::new())),
        ("paytest", ProgramActivity::Ended),
    ]
}

/// A program that asks for the user while the window is in the background: what it prints, what it's doing then,
/// and how it asks.
pub struct AttentionScriptStep {
    pub node: &'static str,
    pub screen_lines: Vec<Line>,
    /// What it says it's doing from then on, if that changes.
    pub doing: Option<ProgramActivity>,
    pub request: AttentionRequestFromProgram,
}

/// Played one at a time, each after the window loses the keyboard: Checkout's agent asks for a permission, as
/// Claude Code does, and then the supplier feed's terminal rings its bell.
pub fn attention_requests() -> Vec<AttentionScriptStep> {
    let permission = "Claude needs your permission to use Bash";
    vec![
        AttentionScriptStep {
            node: "pay",
            screen_lines: vec![
                line("● Bash(npm test -- payments)", CYAN),
                line("  Do you want to proceed?", TEXT),
                line("  ❯ 1. Yes", YELLOW),
                line("    2. No, and tell Claude what to do differently", SOFT),
            ],
            doing: Some(ProgramActivity::NeedsYou(permission.into())),
            request: AttentionRequestFromProgram::AskedForDesktopNotification {
                title: "Claude Code".into(),
                body: permission.into(),
            },
        },
        AttentionScriptStep {
            node: "feed",
            screen_lines: vec![line(
                "14:05 feed stopped: the supplier's server is down",
                YELLOW,
            )],
            doing: None,
            request: AttentionRequestFromProgram::RangTheBell,
        },
    ]
}

fn line(text: &str, color: [u8; 3]) -> Line {
    Line {
        text: text.into(),
        color,
    }
}

/// What a terminal shows once its program has started.
pub fn screen(id: &str, kind: Kind, ended: bool) -> Vec<Line> {
    let mut lines = match kind {
        Kind::Agent => claude(id),
        _ => shell(id),
    };
    if ended {
        lines.push(line("", TEXT));
        lines.push(line("Ended. Press Enter to start again.", SOFT));
    }
    lines
}

/// What the user typed to an agent.
pub fn said(text: &str) -> Line {
    line(&format!("> {text}"), TEXT)
}

/// An agent's answer to anything.
pub fn answer(text: &str) -> Vec<Line> {
    let words = text.split_whitespace().count();
    vec![
        line("", TEXT),
        line(
            &format!("● Noted, all {words} words. This is a mock, so I'll only pretend."),
            CYAN,
        ),
        line("", TEXT),
    ]
}

pub fn recap(title: &str) -> String {
    format!(
        "## About\n{title}, as the mock imagines it.\n\n## Where it stopped\nThe first draft works. **Nothing is merged yet.**\n\n## What's next\n- [x] Read what the node links to\n- [ ] Ask for a review\n"
    )
}

pub fn recapped() -> Line {
    line("● Wrote the recap into the node.", CYAN)
}

fn shell(id: &str) -> Vec<Line> {
    let lines: &[(&str, [u8; 3])] = match id {
        "dev" => &[
            ("~/bike-shop $ npm run dev", PINK),
            ("", TEXT),
            ("  VITE v6.1.0  ready in 412 ms", CYAN),
            ("", TEXT),
            ("  ➜  Local:   http://localhost:5173/", TEXT),
            ("  ➜  Network: use --host to expose", SOFT),
            ("", TEXT),
            ("14:02:11 [vite] page reload src/pages/checkout.tsx", SOFT),
            ("14:03:40 [vite] hmr update /src/cart/totals.ts", SOFT),
        ],
        "feed" => &[
            ("~/bike-shop $ tail -f .cipo/logs/feed.log", PINK),
            ("14:00 feed received, 214 products", TEXT),
            ("14:01 3 products have no matching code", YELLOW),
        ],
        "paytest" => &[
            ("~/bike-shop $ npm test -- payments", PINK),
            ("", TEXT),
            (" ✓ totals add tax once (4 ms)", CYAN),
            (" ✓ refunds go back to the card (11 ms)", CYAN),
            (" ✗ a declined card keeps the cart", YELLOW),
            ("", TEXT),
            ("Tests: 1 failed, 2 passed, 3 total", TEXT),
        ],
        _ => &[("~/bike-shop $ ", PINK)],
    };
    lines
        .iter()
        .map(|(text, color)| line(text, *color))
        .collect()
}

fn claude(id: &str) -> Vec<Line> {
    let (reading, found, plan) = match id {
        "card" => (
            "  └  Read src/checkout/card-form.tsx (140 lines)",
            "● Both providers take the cards the shop needs, but the fees differ.",
            "  I'll wait for your pick before wiring the form.",
        ),
        _ => (
            "  └  Read src/cart/totals.ts (88 lines)",
            "● The tax is added once per line and again on the total.",
            "  I'll keep the per-line one and add a test for it.",
        ),
    };
    vec![
        line("╭─ Claude Code", PINK),
        line("│", PINK),
        line("╰─ cwd: ~/bike-shop", PINK),
        line("", TEXT),
        line(
            &format!("> Read .cipo/nodes/{id}.md and pick up where it stopped."),
            TEXT,
        ),
        line("", TEXT),
        line("● Reading the node and the files it names.", CYAN),
        line(reading, SOFT),
        line("  └  Read .cipo/nodes/paynote.md", SOFT),
        line("", TEXT),
        line(found, TEXT),
        line(plan, TEXT),
        line("", TEXT),
    ]
}
