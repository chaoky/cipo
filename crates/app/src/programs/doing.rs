use rex::{Activity, Status};
use teia_core::{Program, Terminal};

/// What a node's program is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Doing {
    Idle,
    Working,
    /// With its question.
    NeedsYou(String),
    /// Its program is gone. Opening the node starts a new one.
    Ended,
}

/// What the program in a terminal is doing. The node may have got another terminal since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub doing: Doing,
    pub terminal: Terminal,
}

impl Doing {
    /// From what the program says and what Rex sees. An agent that says nothing isn't working: the
    /// programs around it are its own tools.
    pub fn from(status: Option<Status>, activity: Activity, is_agent: bool) -> Self {
        match (activity, status) {
            (Activity::Ended, _) => Self::Ended,
            (_, Some(Status::Blocked(question) | Status::Error(question))) => {
                Self::NeedsYou(question)
            }
            (_, Some(Status::Working)) => Self::Working,
            (Activity::Busy, None) if !is_agent => Self::Working,
            (_, Some(Status::Idle | Status::Other) | None) => Self::Idle,
        }
    }
}

impl From<&Doing> for Program {
    fn from(doing: &Doing) -> Self {
        match doing {
            Doing::Working => Self::Working,
            Doing::Idle | Doing::NeedsYou(_) | Doing::Ended => Self::Resting,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_program_says_comes_before_what_rex_sees() {
        let ask = Some(Status::Blocked("Which?".into()));
        let needs = Doing::NeedsYou("Which?".into());
        assert_eq!(Doing::from(ask.clone(), Activity::Busy, true), needs);
        assert_eq!(Doing::from(ask, Activity::Ended, true), Doing::Ended);
        let idle = Some(Status::Idle);
        assert_eq!(Doing::from(idle, Activity::Busy, false), Doing::Idle);
    }

    #[test]
    fn a_command_keeps_a_shell_busy_but_not_an_agent() {
        assert_eq!(Doing::from(None, Activity::Busy, false), Doing::Working);
        assert_eq!(Doing::from(None, Activity::Busy, true), Doing::Idle);
        assert_eq!(Doing::from(None, Activity::Quiet, false), Doing::Idle);
    }
}
