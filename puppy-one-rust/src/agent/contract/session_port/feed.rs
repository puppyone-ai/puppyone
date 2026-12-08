//! [`SnapshotRunFeed`]: run events for a port whose machine reports runs as
//! whole snapshots (a Cloud run read back, a personal Agent's transcript),
//! so it is followed by cursor like every other port.
use super::types::{DurableRun, RunEvent, RunEventKind};
use std::collections::HashMap;
use std::sync::Mutex;

/// Each time a run is read and has changed, one `Reset` (`Terminal` once
/// the run is over) follows the last. Runs are keyed by their request id,
/// so a run keeps its events when the machine names it (its id changes from
/// the request id to the machine's own).
#[derive(Default)]
pub struct SnapshotRunFeed {
    runs: Mutex<HashMap<String, FeedRun>>,
}

struct FeedRun {
    last: Option<DurableRun>,
    events: Vec<RunEvent>,
}

impl SnapshotRunFeed {
    /// The events of `current` (polled as `run_id`) after `after_seq`.
    pub fn read(&self, run_id: &str, current: &DurableRun, after_seq: u64) -> Vec<RunEvent> {
        let key = if current.request_id.is_empty() {
            current.id.clone()
        } else {
            current.request_id.clone()
        };
        let mut runs = self.runs.lock().unwrap();
        let feed = runs.entry(key).or_insert(FeedRun {
            last: None,
            events: Vec::new(),
        });
        let over = feed
            .last
            .as_ref()
            .is_some_and(|last| last.state.is_terminal());
        if !over && feed.last.as_ref() != Some(current) {
            let seq = feed.events.len() as u64 + 1;
            let mut run = current.clone();
            run.sequence = seq;
            let kind = if run.state.is_terminal() {
                RunEventKind::Terminal { run: Box::new(run) }
            } else {
                RunEventKind::Reset { run: Box::new(run) }
            };
            feed.events.push(RunEvent {
                run_id: run_id.to_owned(),
                seq,
                kind,
            });
            feed.last = Some(current.clone());
        }
        feed.events
            .iter()
            .filter(|e| e.seq > after_seq)
            .map(|e| RunEvent {
                run_id: run_id.to_owned(),
                ..e.clone()
            })
            .collect()
    }
}
