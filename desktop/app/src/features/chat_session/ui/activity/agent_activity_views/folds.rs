//! What a folded run of steps reads as: `AgentToolWorkingSummary`'s one
//! readable line for a run with unfinished work (even when a provider leaves
//! older tools pending), and a settled run's `Explored …` or `N steps done`.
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

/// `explorationSummary(segment)`: what an `Explored` run looked at.
pub fn explored_summary(folders: usize, files: usize, searches: usize) -> String {
    let items: Vec<String> = [
        (folders > 0).then(|| {
            tf(
                "agent.toolStep.folders",
                &[
                    ("count", Arg::Number(folders as i64)),
                    ("value", Arg::Text(format_number(folders as i64))),
                ],
            )
        }),
        (files > 0).then(|| {
            tf(
                "agent.toolStep.files",
                &[
                    ("count", Arg::Number(files as i64)),
                    ("value", Arg::Text(format_number(files as i64))),
                ],
            )
        }),
        (searches > 0).then(|| {
            tf(
                "agent.toolStep.searches",
                &[
                    ("count", Arg::Number(searches as i64)),
                    ("value", Arg::Text(format_number(searches as i64))),
                ],
            )
        }),
    ]
    .into_iter()
    .flatten()
    .collect();
    items.join(t("agent.toolStep.listSep"))
}

/// A settled run's `N steps done`.
pub fn settled_label(steps: usize) -> String {
    tf(
        "agent.toolStep.settled",
        &[
            ("count", Arg::Number(steps as i64)),
            ("value", Arg::Text(format_number(steps as i64))),
        ],
    )
}
