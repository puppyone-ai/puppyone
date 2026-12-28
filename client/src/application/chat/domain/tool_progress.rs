//! Presentation time is local to one transcript. No provider clocks or
//! progress frames are needed to promote a quiet operation to its own title.
use super::agent_activity_views::agent_tool_glyph_active;
use super::agent_tool_steps::{agent_work_summary, is_active_tool_status};
use crate::agent::contract::dto::Part;
use crate::localization::t;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

pub const PROGRESS_INTERVAL: Duration = Duration::from_millis(300);

pub fn background_step(p: &Part) -> bool {
    (p.detail.text("kind") == Some("hook") || p.detail.text("tool") == Some("hook"))
        && (is_active_tool_status(&p.status) || successful(p))
}

fn successful(p: &Part) -> bool {
    matches!(p.status.as_str(), "completed" | "succeeded")
        && super::activity_presentation::command_metadata(p)
            .0
            .is_none_or(|code| code == 0.)
}

/// A failed or incomplete operation can never contribute to a success verb.
pub fn attention(p: &Part) -> Option<&'static str> {
    if successful(p) || is_active_tool_status(&p.status) {
        return None;
    }
    Some(match p.status.as_str() {
        "cancelled" | "interrupted" | "rejected" => "agent.status.stopped",
        "blocked" | "waiting-for-user" => "agent.status.waitingForUser",
        "failed" | "error" | "warning" | "completed" | "succeeded" => "agent.status.failed",
        _ => "agent.toolStep.unconfirmed",
    })
}

#[derive(Default)]
pub struct ToolProgress {
    turn: Option<String>,
    running: HashMap<String, Instant>,
    counted: HashSet<String>,
    next_count: Option<Instant>,
    pub focus: Option<String>,
    pub concurrent: usize,
}

/// Observe the current turn in transcript order, returning the only deadline
/// the view must schedule. Completion and user interaction are never delayed.
impl ToolProgress {
    pub fn observe<'a>(
        &mut self,
        turn: Option<&str>,
        steps: impl Iterator<Item = &'a Part>,
        now: Instant,
    ) -> Option<Instant> {
        if turn != self.turn.as_deref() {
            *self = Self {
                turn: turn.map(str::to_owned),
                ..Default::default()
            };
        }
        let turn = turn?;
        let mut running = HashMap::new();
        let mut completed = HashSet::new();
        let mut oldest = None;
        let mut others = 0;
        for p in steps.filter(|p| p.turn_id.as_deref() == Some(turn) && !background_step(p)) {
            if successful(p) {
                completed.insert(p.id.clone());
            } else if is_active_tool_status(&p.status) {
                others += 1;
                if agent_tool_glyph_active(&p.status) {
                    let since = self.running.get(&p.id).copied().unwrap_or(now);
                    running.insert(p.id.clone(), since);
                    if oldest.is_none_or(|(_, start)| since < start) {
                        oldest = Some((p.id.as_str(), since));
                    }
                }
            }
        }
        self.running = running;
        self.concurrent = others;
        let mut wake = None;
        self.focus = oldest.and_then(|(id, since)| {
            let due = since + PROGRESS_INTERVAL;
            if now < due {
                wake = Some(due);
                None
            } else {
                Some(id.to_owned())
            }
        });
        // Hydration starts with the exact snapshot. During bursts retain the
        // last visible count, and flush the final bucket even without a delta.
        if self.next_count.is_none_or(|due| now >= due) || !self.counted.is_subset(&completed) {
            self.counted = completed;
            self.next_count = Some(now + PROGRESS_INTERVAL);
        } else if self.counted != completed
            && let Some(due) = self.next_count
        {
            wake = Some(wake.map_or(due, |w| w.min(due)));
        }
        wake
    }

    pub fn tracks(&self, p: &Part) -> bool {
        self.turn.is_some() && p.turn_id == self.turn
    }

    pub fn show_summary(&self, p: &Part) -> bool {
        self.tracks(p)
            && self.focus.as_ref() != Some(&p.id)
            && (is_active_tool_status(&p.status) || !self.counted.contains(&p.id))
    }

    pub fn is_running(&self, p: &Part) -> bool {
        self.tracks(p) && self.running.contains_key(&p.id)
    }

    pub fn summary(&self, parts: &[Arc<Part>]) -> String {
        let settled: Vec<_> = parts
            .iter()
            .filter(|p| {
                successful(p)
                    && !background_step(p)
                    && (self.turn.is_none()
                        || self.turn != p.turn_id
                        || self.counted.contains(&p.id))
            })
            .cloned()
            .collect();
        let summary = agent_work_summary(&settled);
        if summary.is_empty() {
            t("agent.activity.working").to_owned()
        } else {
            summary
        }
    }
}
