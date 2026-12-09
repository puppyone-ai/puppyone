//! `AgentToolWorkingSummary`: one readable line for a run with unfinished
//! work, even when a provider leaves older tools pending.
use super::*;
use std::sync::Arc;

/// A working run's line: `N steps · {verb} {target}` of its latest
/// unfinished step.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkingSummary {
    /// `N steps`.
    pub count: String,
    /// The latest unfinished step's verb and target; a generic tool has no
    /// verb worth repeating, so its run shows the count alone.
    pub live: Option<(String, Option<StepSubject>)>,
    /// The latest unfinished step's glyph.
    pub icon: StepIcon,
}

/// `AgentToolWorkingSummary`.
pub fn working_summary(parts: &[Arc<Part>]) -> WorkingSummary {
    let steps = parts.len() as i64;
    let count = tf(
        "agent.toolStep.count",
        &[
            ("count", Arg::Number(steps)),
            ("value", Arg::Text(format_number(steps))),
        ],
    );
    let latest = parts
        .iter()
        .rev()
        .find(|part| is_active_tool_status(&part.status));
    let Some(latest) = latest else {
        return WorkingSummary {
            count,
            live: None,
            icon: glyph("tool", "completed"),
        };
    };
    let kind = agent_tool_step_kind(latest);
    let live = (kind != AgentToolStepKind::Generic).then(|| {
        let subject = match tool_view(latest) {
            ActivityView::Shell(shell) => shell.subject,
            _ => None,
        };
        (step_verb(kind_key(kind), &latest.status), subject)
    });
    WorkingSummary {
        count,
        live,
        icon: glyph(&agent_activity_tool_id(&**latest), &latest.status),
    }
}
