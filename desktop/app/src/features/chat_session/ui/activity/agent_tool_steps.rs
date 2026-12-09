//! `ui/activity/agent-tool-steps.ts`: classifies tool calls into user-level
//! step kinds and folds adjacent runs according to [`FoldingPolicy`].
use super::folding_policy::{FoldingPolicy, StepGroupKind};
use crate::agent::contract::activity_semantics::is_tool_activity;
use crate::agent::contract::dto::Part;
use crate::features::chat_session::domain::activity_presentation::{
    agent_activity_tool_id, path_for_activity,
};
use std::collections::HashSet;
use std::sync::Arc;

/// `AgentToolStepKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AgentToolStepKind {
    Command,
    Edit,
    Fetch,
    Generic,
    List,
    Read,
    Search,
    Write,
}

/// One visible entry in a tool group: either a single step line or a folded
/// [`StepGroupKind`] summary row (`N steps · …`, `Explored` or `N steps done`).
#[derive(Clone, Debug, PartialEq)]
pub enum AgentToolStepSegment {
    Step {
        id: String,
        part: Arc<Part>,
    },
    Group {
        id: String,
        kind: StepGroupKind,
        parts: Vec<Arc<Part>>,
    },
}

/// Unfinished work: progressive verbs, and its run folds into one
/// `N steps · …` summary.
const ACTIVE_STATUSES: &[&str] = &[
    "queued",
    "running",
    "pending",
    "in-progress",
    "waiting-for-user",
];
/// Steps that need the user's attention never hide inside a fold.
const VISIBLE_STATUSES: &[&str] = &["failed", "warning", "blocked", "waiting-for-user"];

/// `isActiveToolStatus(status)`.
pub fn is_active_tool_status(status: &str) -> bool {
    ACTIVE_STATUSES.contains(&status)
}

/// `agentToolStepKind(activity)`: maps canonical tool IDs to user-facing step
/// kinds. Shell commands (`command` / `bash`) are always [`AgentToolStepKind::Command`].
pub fn agent_tool_step_kind(activity: &Part) -> AgentToolStepKind {
    let tool = agent_activity_tool_id(activity);
    if activity.kind == "command" || tool == "bash" {
        return AgentToolStepKind::Command;
    }
    if activity.kind == "file-change" {
        return if tool == "write" {
            AgentToolStepKind::Write
        } else {
            AgentToolStepKind::Edit
        };
    }
    match tool.as_str() {
        "grep" | "glob" | "search" => AgentToolStepKind::Search,
        "read" => AgentToolStepKind::Read,
        "list" => AgentToolStepKind::List,
        "edit" => AgentToolStepKind::Edit,
        "write" => AgentToolStepKind::Write,
        "fetch" => AgentToolStepKind::Fetch,
        _ => AgentToolStepKind::Generic,
    }
}

/// `isExplorationStep(kind)`.
pub fn is_exploration_step(kind: AgentToolStepKind) -> bool {
    matches!(
        kind,
        AgentToolStepKind::Search | AgentToolStepKind::Read | AgentToolStepKind::List
    )
}

/// `agentToolStepSegments(parts)` using [`FoldingPolicy::DEFAULT`].
pub fn agent_tool_step_segments(parts: &[Arc<Part>]) -> Vec<AgentToolStepSegment> {
    agent_tool_step_segments_with(parts, FoldingPolicy::DEFAULT)
}

/// One disclosure per adjacent run, whatever its mix of unfinished and
/// settled steps: the latest unfinished step belongs in the run's summary,
/// not on a separate line between two folds. A settled run reads as one
/// `Explored` or `N steps done` line. Failures and user waits always keep
/// their own line so nothing that needs attention hides in a fold. Folding
/// is presentation only and never infers successful completion.
pub fn agent_tool_step_segments_with(
    parts: &[Arc<Part>],
    policy: FoldingPolicy,
) -> Vec<AgentToolStepSegment> {
    let mut segments = Vec::new();
    let mut run: Vec<Arc<Part>> = Vec::new();

    let flush = |run: &mut Vec<Arc<Part>>, segments: &mut Vec<AgentToolStepSegment>| {
        let Some(first) = run.first() else {
            return;
        };
        let id = format!("tools:{}", first.id);
        let kind = if run.iter().any(|part| is_active_tool_status(&part.status)) {
            Some(StepGroupKind::Working { steps: run.len() })
        } else if run.len() >= policy.explore_fold_min
            && run
                .iter()
                .all(|part| is_exploration_step(agent_tool_step_kind(part)))
        {
            let (folders, files, searches) = exploration_counts(run);
            Some(StepGroupKind::Explored {
                folders,
                files,
                searches,
            })
        } else if run.len() >= policy.settled_fold_min || agent_activity_tool_id(&**first) == "tool"
        {
            // A lone tool the provider never named says nothing on its own line.
            Some(StepGroupKind::Settled { steps: run.len() })
        } else {
            None
        };
        match kind {
            Some(kind) => segments.push(AgentToolStepSegment::Group {
                id,
                kind,
                parts: std::mem::take(run),
            }),
            None => segments.extend(run.drain(..).map(|part| AgentToolStepSegment::Step {
                id: part.id.clone(),
                part,
            })),
        }
    };

    for part in parts {
        if is_tool_activity(&**part) && !keeps_own_line(&part.status) {
            run.push(part.clone());
            continue;
        }
        flush(&mut run, &mut segments);
        segments.push(AgentToolStepSegment::Step {
            id: part.id.clone(),
            part: part.clone(),
        });
    }
    flush(&mut run, &mut segments);
    segments
}

/// Failures and user waits always keep their own visible line.
fn keeps_own_line(status: &str) -> bool {
    VISIBLE_STATUSES.contains(&status)
}

fn exploration_counts(parts: &[Arc<Part>]) -> (usize, usize, usize) {
    let mut folder_paths = HashSet::new();
    let mut unnamed_folders = 0;
    let mut file_paths = HashSet::new();
    let mut unnamed_files = 0;
    let mut searches = 0;
    for part in parts {
        match agent_tool_step_kind(part) {
            AgentToolStepKind::List => {
                let path = path_for_activity(&**part);
                if path.is_empty() {
                    unnamed_folders += 1;
                } else {
                    folder_paths.insert(path);
                }
            }
            AgentToolStepKind::Read => {
                let path = path_for_activity(&**part);
                if path.is_empty() {
                    unnamed_files += 1;
                } else {
                    file_paths.insert(path);
                }
            }
            _ => {
                searches += 1;
            }
        }
    }
    (
        folder_paths.len() + unnamed_folders,
        file_paths.len() + unnamed_files,
        searches,
    )
}
