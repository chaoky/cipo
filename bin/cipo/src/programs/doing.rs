use cipo_core::{ProgramStatus, RexTerminalAddress};
use rex_client::{Activity, ListeningPort, Status};

/// What a node's program is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProgramActivity {
    /// It runs, but hasn't said anything yet.
    Starting,
    Idle,
    /// On this, or empty if it doesn't say.
    Working(String),
    /// With its question.
    NeedsYou(String),
    /// Its program is gone. Opening the node starts a new one.
    Ended,
}

/// What the program in a terminal is doing. The node may have got another terminal since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObservedActivity {
    pub doing: ProgramActivity,
    pub terminal: RexTerminalAddress,
    /// The TCP ports that its programs listen on, such as a dev server's, sorted by number.
    pub listening_ports: Vec<ListeningPort>,
}

impl ProgramActivity {
    /// From what the program says and what Rex sees. An agent that says nothing isn't working yet: the
    /// programs around it are its own.
    pub fn from(status: Option<Status>, activity: Activity, is_agent: bool) -> Self {
        match (activity, status) {
            (Activity::Ended, _) => Self::Ended,
            (_, Some(Status::Blocked(question) | Status::Error(question))) => {
                Self::NeedsYou(question)
            }
            (_, Some(Status::Working(on))) => Self::Working(on),
            (_, None) if is_agent => Self::Starting,
            (Activity::Busy, None) => Self::Working(String::new()),
            (_, Some(Status::Idle | Status::Other) | None) => Self::Idle,
        }
    }
}

impl From<&ProgramActivity> for ProgramStatus {
    fn from(doing: &ProgramActivity) -> Self {
        match doing {
            ProgramActivity::Working(on) => Self::Working(on.clone()),
            // One that never says anything could otherwise not be closed.
            ProgramActivity::Starting | ProgramActivity::Idle | ProgramActivity::NeedsYou(_) => {
                Self::Resting
            }
            ProgramActivity::Ended => Self::Ended,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_program_says_comes_before_what_rex_sees() {
        let ask = Some(Status::Blocked("Which?".into()));
        let needs = ProgramActivity::NeedsYou("Which?".into());
        assert_eq!(
            ProgramActivity::from(ask.clone(), Activity::Busy, true),
            needs
        );
        assert_eq!(
            ProgramActivity::from(ask, Activity::Ended, true),
            ProgramActivity::Ended
        );
        let idle = Some(Status::Idle);
        assert_eq!(
            ProgramActivity::from(idle, Activity::Busy, false),
            ProgramActivity::Idle
        );
    }

    #[test]
    fn a_command_keeps_a_shell_busy_but_not_an_agent() {
        let working = ProgramActivity::Working(String::new());
        assert_eq!(ProgramActivity::from(None, Activity::Busy, false), working);
        assert_eq!(
            ProgramActivity::from(None, Activity::Busy, true),
            ProgramActivity::Starting
        );
        assert_eq!(
            ProgramActivity::from(None, Activity::Quiet, true),
            ProgramActivity::Starting
        );
        assert_eq!(
            ProgramActivity::from(None, Activity::Quiet, false),
            ProgramActivity::Idle
        );
    }
}
