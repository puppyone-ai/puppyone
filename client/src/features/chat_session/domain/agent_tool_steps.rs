//! `ui/activity/agent-tool-steps.ts`: classifies tool calls into user-level
//! step kinds and folds consecutive settled runs according to [`FoldingPolicy`].
use super::folding_policy::{FoldBucket, FoldingPolicy, StepGroupKind};
use crate::agent::contract::activity_semantics::is_tool_activity;
use crate::agent::contract::dto::Part;
use crate::features::chat_session::domain::activity_presentation::{
    agent_activity_tool_id, file_changes_for_activity, path_for_activity,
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
/// [`StepGroupKind`] summary row (`Explored` or `Ran N commands`).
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

const ACTIVE_STATUSES: &[&str] = &["running", "pending", "queued", "in-progress"];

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
#[allow(dead_code)] // Not wired up yet (or only used by tests).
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

/// Folds consecutive settled runs of each [`FoldBucket`] under `policy`.
/// Running work and non-foldable steps (edits, writes, fetches, generic tools)
/// always stay on their own visible line.
pub fn agent_tool_step_segments_with(
    parts: &[Arc<Part>],
    policy: FoldingPolicy,
) -> Vec<AgentToolStepSegment> {
    let mut segments = Vec::new();
    let mut pending_bucket: Option<FoldBucket> = None;
    let mut run: Vec<Arc<Part>> = Vec::new();

    let flush = |bucket: &mut Option<FoldBucket>,
                 run: &mut Vec<Arc<Part>>,
                 segments: &mut Vec<AgentToolStepSegment>| {
        let Some(current) = bucket.take() else {
            return;
        };
        if run.len() >= policy.min_for(current) {
            let first_id = run[0].id.clone();
            let (prefix, kind) = match current {
                FoldBucket::Explore => {
                    let (folders, files, searches) = exploration_counts(run);
                    (
                        "explored",
                        StepGroupKind::Explored {
                            folders,
                            files,
                            searches,
                        },
                    )
                }
                FoldBucket::Command => ("commands", StepGroupKind::Commands { count: run.len() }),
            };
            segments.push(AgentToolStepSegment::Group {
                id: format!("{prefix}:{first_id}"),
                kind,
                parts: std::mem::take(run),
            });
        } else {
            for part in run.drain(..) {
                segments.push(AgentToolStepSegment::Step {
                    id: part.id.clone(),
                    part,
                });
            }
        }
    };

    for part in parts {
        let next_bucket = fold_bucket(part, policy);
        if next_bucket.is_some() && next_bucket == pending_bucket {
            run.push(part.clone());
            continue;
        }
        flush(&mut pending_bucket, &mut run, &mut segments);
        if let Some(bucket) = next_bucket {
            pending_bucket = Some(bucket);
            run.push(part.clone());
        } else {
            segments.push(AgentToolStepSegment::Step {
                id: part.id.clone(),
                part: part.clone(),
            });
        }
    }
    flush(&mut pending_bucket, &mut run, &mut segments);
    segments
}

fn fold_bucket(part: &Part, policy: FoldingPolicy) -> Option<FoldBucket> {
    if super::tool_progress::attention(part).is_some() {
        return None;
    }
    if !is_tool_activity(part) {
        return None;
    }
    if policy.never_fold_active && is_active_tool_status(&part.status) {
        return None;
    }
    match agent_tool_step_kind(part) {
        AgentToolStepKind::List | AgentToolStepKind::Read | AgentToolStepKind::Search => {
            Some(FoldBucket::Explore)
        }
        AgentToolStepKind::Command => Some(FoldBucket::Command),
        AgentToolStepKind::Edit
        | AgentToolStepKind::Write
        | AgentToolStepKind::Fetch
        | AgentToolStepKind::Generic => None,
    }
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

/// Whether a run of steps can fold in place into one [`agent_work_summary`]
/// line: it is settled (nothing still running) and would otherwise draw as
/// two lines or more. One line already says it all, and running work stays
/// in sight.
pub fn folds_into_work_summary(parts: &[Arc<Part>], segments: &[AgentToolStepSegment]) -> bool {
    segments.len() >= 2 && !parts.iter().any(|part| is_active_tool_status(&part.status))
}

/// One sentence for a settled run of steps folded in place between what the
/// agent says: `Ran 2 commands, edited 1 file`. Each kind of work is one
/// clause, in the order it first happened.
pub fn agent_work_summary(parts: &[Arc<Part>]) -> String {
    use crate::localization::{Arg, format_number, t, tf};

    #[derive(Clone, Copy, PartialEq)]
    enum Clause {
        Explore,
        Command,
        Edit,
        Fetch,
        Other,
    }
    let mut order: Vec<Clause> = Vec::new();
    let mut explored: Vec<Arc<Part>> = Vec::new();
    let mut commands = 0usize;
    let mut edited = HashSet::new();
    let mut unnamed_edits = 0usize;
    let mut fetches = 0usize;
    let mut other = 0usize;
    for part in parts {
        if !is_tool_activity(&**part) {
            continue;
        }
        let clause = match agent_tool_step_kind(part) {
            AgentToolStepKind::Command => {
                commands += 1;
                Clause::Command
            }
            AgentToolStepKind::Edit | AgentToolStepKind::Write => {
                let changes = file_changes_for_activity(&**part);
                if !changes.is_empty() {
                    edited.extend(changes.into_iter().map(|change| change.path));
                } else {
                    let path = path_for_activity(&**part);
                    if path.is_empty() {
                        unnamed_edits += 1;
                    } else {
                        edited.insert(path);
                    }
                }
                Clause::Edit
            }
            AgentToolStepKind::List | AgentToolStepKind::Read | AgentToolStepKind::Search => {
                explored.push(part.clone());
                Clause::Explore
            }
            AgentToolStepKind::Fetch => {
                fetches += 1;
                Clause::Fetch
            }
            AgentToolStepKind::Generic => {
                other += 1;
                Clause::Other
            }
        };
        if !order.contains(&clause) {
            order.push(clause);
        }
    }
    let counted = |key: &str, count: usize| {
        tf(
            key,
            &[
                ("count", Arg::Number(count as i64)),
                ("value", Arg::Text(format_number(count as i64))),
            ],
        )
    };
    let clauses: Vec<String> = order
        .into_iter()
        .map(|clause| match clause {
            Clause::Command => counted("agent.toolStep.summary.ran", commands),
            Clause::Edit => counted(
                "agent.toolStep.summary.edited",
                edited.len() + unnamed_edits,
            ),
            Clause::Explore => {
                let (folders, files, searches) = exploration_counts(&explored);
                let (_, items) = StepGroupKind::Explored {
                    folders,
                    files,
                    searches,
                }
                .title_and_summary();
                tf(
                    "agent.toolStep.summary.explored",
                    &[("items", Arg::Text(items))],
                )
            }
            Clause::Fetch => counted("agent.toolStep.summary.fetched", fetches),
            Clause::Other => counted("agent.toolStep.summary.other", other),
        })
        .collect();
    let sentence = clauses.join(t("agent.toolStep.summary.sep"));
    let mut chars = sentence.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => sentence,
    }
}
