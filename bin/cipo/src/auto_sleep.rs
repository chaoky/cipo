//! Automatic sleep: an agent that has been idle for `sleep_after_minutes` goes to sleep, unless it's open in
//! Focus. Sleep itself looks again for unsent text and work in the background, and refuses then, so nothing
//! is lost. It's off unless the settings say how long.

use crate::{model::Model, programs::ProgramActivity, update::Effect};
use cipo_core::Kind;

/// Once a minute, with the time in seconds since 1970.
pub(crate) fn tick(model: &mut Model, now: u64) -> Vec<Effect> {
    note_idle(model, now);
    let Some(minutes) = model.project.settings.sleep_after_minutes else {
        return vec![];
    };
    let due = now.saturating_sub(u64::from(minutes) * 60);
    let open = model.selected.clone().filter(|_| model.focus);
    let sleepy: Vec<String> = model
        .auto_sleep
        .idle_since
        .iter()
        .filter(|(node, since)| **since <= due && Some(*node) != open.as_ref())
        .filter(|(node, _)| !model.auto_sleep.tried.contains(*node))
        .map(|(node, _)| node.clone())
        .collect();
    model.auto_sleep.tried.extend(sleepy.iter().cloned());
    sleepy.into_iter().map(Effect::Doze).collect()
}

/// What's known of how long agents have been idle.
#[derive(Debug, Default)]
pub(crate) struct IdleAgents {
    /// When each idle agent was first seen idle.
    pub idle_since: std::collections::BTreeMap<String, u64>,
    /// Those that were put to sleep, or refused it, until they do something else.
    pub tried: std::collections::BTreeSet<String>,
}

fn note_idle(model: &mut Model, now: u64) {
    let is_agent = |id: &str| {
        model
            .project
            .get(id)
            .is_some_and(|node| node.kind == Kind::Agent)
    };
    let idle: Vec<String> = model
        .programs
        .iter()
        .filter(|(id, seen)| seen.doing == ProgramActivity::Idle && is_agent(id))
        .map(|(id, _)| id.clone())
        .collect();
    let auto_sleep = &mut model.auto_sleep;
    auto_sleep.idle_since.retain(|id, _| idle.contains(id));
    auto_sleep.tried.retain(|id| idle.contains(id));
    for id in idle {
        auto_sleep.idle_since.entry(id).or_insert(now);
    }
}
