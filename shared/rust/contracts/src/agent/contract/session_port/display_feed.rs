//! The session's display as one feed: the only way a conversation reaches
//! the chat, whichever machine runs it.
//!
//! A machine keeps its session's display ([`AgentProjection`]) and hands it
//! out by revision: the changes since the reader's revision as display
//! patches, or the whole display when the reader is further behind than the
//! machine remembers. The reader ([`FollowedDisplay`]) folds what it reads
//! into its copy. Display patches carry everything the chat shows (messages,
//! tools, reasoning, plans, questions, approvals, usage), so nothing is lost
//! on the way.
//!
//! - [`SnapshotDisplayFeed`]: for a machine that builds whole displays; it
//!   diffs each new display against the last and keeps the patches.
//! - [`RunSessions`]: for a machine that reports runs rather than a display
//!   (another computer's session server, the memory port); it follows each
//!   session's runs by sequence from its [`RunSource`] and builds their
//!   display ([`project_durable_runs`]).
use super::port::{
    SessionStatus, apply_run_event, current_run, project_durable_runs, takes_record,
};
use super::types::{DurableRun, DurableRunState, RunEvent, SessionPortError, SessionVisibility};
use super::wake::TeamSessionMeta;
use crate::agent::contract::display_state::create_agent_display_patch;
use crate::agent::contract::dto::{AgentProjection, DisplayPatch};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

/// How many patches a feed keeps for readers that fell behind; a reader
/// further behind gets the whole display.
pub const KEPT_DISPLAY_PATCHES: usize = 256;

/// What reading a session's display after a revision returned.
#[derive(Clone, Debug)]
pub enum DisplayRead {
    /// Nothing changed after the reader's revision.
    Unchanged,
    /// Every change after the reader's revision, oldest first; `revision` is
    /// the display's revision after the last of them.
    Patches {
        revision: u64,
        patches: Vec<DisplayPatch>,
    },
    /// The whole display at `revision`: the reader read for the first time,
    /// lost its place, or is further behind than the machine remembers.
    /// Boxed: a whole display is far larger than the other answers.
    Reset {
        revision: u64,
        display: Box<AgentProjection>,
    },
}

/// A reader's copy of a session's display and the revision it reflects.
#[derive(Clone, Debug, Default)]
pub struct FollowedDisplay {
    pub revision: u64,
    pub display: AgentProjection,
}

impl FollowedDisplay {
    /// Folds `read` into the copy; `false` when nothing changed. A patch
    /// that does not apply drops the copy, so the next read is the whole
    /// display.
    pub fn apply(&mut self, read: DisplayRead) -> bool {
        match read {
            DisplayRead::Unchanged => false,
            DisplayRead::Reset { revision, display } => {
                self.revision = revision;
                self.display = *display;
                true
            }
            DisplayRead::Patches { revision, patches } => {
                let mut display = self.display.clone();
                for patch in &patches {
                    match display.apply(patch) {
                        Ok(next) => display = next,
                        Err(_) => {
                            *self = Self::default();
                            return true;
                        }
                    }
                }
                self.revision = revision;
                self.display = display;
                true
            }
        }
    }
}

/// The display of a machine that builds it whole: each display published
/// becomes one patch against the one before.
#[derive(Default)]
pub struct SnapshotDisplayFeed {
    state: Mutex<FeedState>,
}

#[derive(Default)]
struct FeedState {
    revision: u64,
    current: AgentProjection,
    /// The last patches; the last one leads to `revision`.
    kept: VecDeque<DisplayPatch>,
}

impl SnapshotDisplayFeed {
    /// Makes `next` the display; `false` when it equals the current one.
    pub fn publish(&self, next: &AgentProjection) -> bool {
        let mut state = self.state.lock().unwrap();
        let patch = create_agent_display_patch(state.current.display(), next.display());
        let empty = |key: &str| {
            patch
                .get(key)
                .and_then(serde_json::Value::as_object)
                .is_none_or(|map| map.is_empty())
        };
        if empty("values") && empty("collections") {
            return false;
        }
        state
            .kept
            .push_back(DisplayPatch::from_validated_value(patch));
        if state.kept.len() > KEPT_DISPLAY_PATCHES {
            state.kept.pop_front();
        }
        state.revision += 1;
        state.current = next.clone();
        true
    }

    /// The changes after `after_revision`.
    pub fn read(&self, after_revision: u64) -> DisplayRead {
        let state = self.state.lock().unwrap();
        if after_revision == state.revision {
            return DisplayRead::Unchanged;
        }
        let oldest = state.revision - state.kept.len() as u64;
        if after_revision > state.revision || after_revision < oldest {
            return DisplayRead::Reset {
                revision: state.revision,
                display: Box::new(state.current.clone()),
            };
        }
        DisplayRead::Patches {
            revision: state.revision,
            patches: state
                .kept
                .iter()
                .skip((after_revision - oldest) as usize)
                .cloned()
                .collect(),
        }
    }

    /// The current display.
    pub fn current(&self) -> AgentProjection {
        self.state.lock().unwrap().current.clone()
    }

    pub fn revision(&self) -> u64 {
        self.state.lock().unwrap().revision
    }
}

/// A machine that reports a session's turns as runs, each read by sequence.
/// It is how such a machine's adapter reads it; the chat's contract has no
/// runs beyond the receipts of what it sends and controls.
pub trait RunSource {
    /// The session's runs, oldest first.
    fn get_runs(&self, session_id: &str) -> Result<Vec<DurableRun>, SessionPortError>;

    /// The run's events strictly after `after_seq`, in order. May wait a
    /// while for new ones.
    fn poll_events(&self, run_id: &str, after_seq: u64) -> Result<Vec<RunEvent>, SessionPortError>;
}

/// Sessions of a machine that reports runs rather than a display: each
/// session's runs, followed by sequence, and the display built from them.
pub struct RunSessions {
    /// The person reading, so their own messages show as theirs.
    current_user: Option<String>,
    sessions: Mutex<HashMap<String, RunSession>>,
}

#[derive(Default)]
struct RunSession {
    title: Option<String>,
    runs: Vec<DurableRun>,
    /// The machine's list of the session's runs was read.
    listed: bool,
    /// Runs known only from the Cloud's history, which names a turn by its own
    /// id: the machine's list, once read, takes their place.
    history: HashSet<String>,
    feed: Arc<SnapshotDisplayFeed>,
}

impl RunSession {
    fn upsert(&mut self, run: &DurableRun) {
        match self.runs.iter_mut().find(|r| r.id == run.id) {
            Some(known) if takes_record(known, run, run.sequence) => *known = run.clone(),
            Some(_) => {}
            None => self.runs.push(run.clone()),
        }
    }

    /// The run whose events are still coming.
    fn followed(&self) -> Option<(String, u64)> {
        current_run(&self.runs)
            // The approval may be answered in another window while this reader waits.
            .filter(|r| r.state.is_active())
            .map(|r| (r.id.clone(), r.sequence))
    }
}

impl RunSessions {
    pub fn new(current_user: Option<String>) -> Self {
        Self {
            current_user,
            sessions: Mutex::default(),
        }
    }

    fn publish(&self, session: &RunSession) {
        session.feed.publish(&project_durable_runs(
            &session.runs,
            self.current_user.as_deref(),
        ));
    }

    /// A run the machine answered with (sent, looked up, controlled): it
    /// joins its session, or replaces its older copy there.
    pub fn track(&self, run: &DurableRun) {
        if run.id.is_empty() || run.session_id.is_empty() {
            return;
        }
        let mut sessions = self.sessions.lock().unwrap();
        let session = sessions.entry(run.session_id.clone()).or_default();
        session.upsert(run);
        self.publish(session);
    }

    /// Merge one page of durable history atomically. Readers must not see
    /// intermediate revisions containing only a prefix of the page.
    pub fn track_history(&self, session_id: &str, runs: &[DurableRun]) {
        if session_id.is_empty() || runs.is_empty() {
            return;
        }
        let mut sessions = self.sessions.lock().unwrap();
        let session = sessions.entry(session_id.to_owned()).or_default();
        let mut index: HashMap<String, usize> = session
            .runs
            .iter()
            .enumerate()
            .map(|(i, run)| (run.id.clone(), i))
            .collect();
        for run in runs {
            if run.id.is_empty() || run.session_id != session_id {
                continue;
            }
            if let Some(&i) = index.get(&run.id) {
                if takes_record(&session.runs[i], run, run.sequence) {
                    session.runs[i] = run.clone();
                }
            } else {
                index.insert(run.id.clone(), session.runs.len());
                session.history.insert(run.id.clone());
                session.runs.push(run.clone());
            }
        }
        self.publish(session);
    }

    /// Capture only identities before a full Server read. In particular, don't
    /// clone the entire transcript just to protect racing submit replies.
    pub fn known_run_ids(&self, session_id: &str) -> HashSet<String> {
        self.sessions
            .lock()
            .unwrap()
            .get(session_id)
            .into_iter()
            .flat_map(|s| s.runs.iter().map(|r| r.id.clone()))
            .collect()
    }

    /// A watch starts with a complete ordered snapshot, never a history page.
    /// Server restarts may replace transient run IDs with recovered history IDs.
    /// Keep newer events and replies received *during* the read, not duplicates
    /// from the previous Server. Return the length of the confirmed prefix.
    pub fn install_watch_snapshot(
        &self,
        session_id: &str,
        before: &HashSet<String>,
        runs: Vec<DurableRun>,
    ) -> usize {
        let mut sessions = self.sessions.lock().unwrap();
        let session = sessions.entry(session_id.to_owned()).or_default();
        let mut previous = std::mem::take(&mut session.runs);
        let index: HashMap<_, _> = previous
            .iter()
            .enumerate()
            .map(|(i, r)| (r.id.clone(), i))
            .collect();
        for run in runs {
            if run.session_id != session_id || run.id.is_empty() {
                continue;
            }
            let newer = index
                .get(&run.id)
                .map(|i| std::mem::take(&mut previous[*i]))
                .filter(|old| !takes_record(old, &run, run.sequence));
            session.runs.push(newer.unwrap_or(run));
        }
        let confirmed = session.runs.len();
        session.runs.extend(
            previous
                .into_iter()
                .filter(|r| !r.id.is_empty() && !before.contains(&r.id)),
        );
        session.listed = true;
        self.publish(session);
        confirmed
    }

    /// The ordered admission feed, not the timing of local Submit replies,
    /// determines transcript order. Do not rewind a newer per-run cursor.
    pub fn track_admission(&self, run: &DurableRun, confirmed: &mut usize) {
        let mut sessions = self.sessions.lock().unwrap();
        let session = sessions.entry(run.session_id.clone()).or_default();
        let slot = (*confirmed).min(session.runs.len());
        match session.runs.iter().position(|r| r.id == run.id) {
            Some(i) if i < slot => return, // already included in the snapshot
            Some(i) => session.runs[slot..=i].rotate_right(1),
            None => session.runs.insert(slot, run.clone()),
        }
        *confirmed = slot + 1;
        self.publish(session);
    }

    /// The runs of `session_id` as followed so far.
    pub fn runs(&self, session_id: &str) -> Vec<DurableRun> {
        self.sessions
            .lock()
            .unwrap()
            .get(session_id)
            .map(|s| s.runs.clone())
            .unwrap_or_default()
    }

    /// Cursor to resume a specific live run without cloning its transcript or
    /// accidentally following a new turn in the same session.
    pub fn active_cursor(&self, session_id: &str, run_id: &str) -> Option<u64> {
        self.sessions
            .lock()
            .unwrap()
            .get(session_id)?
            .runs
            .iter()
            .rev()
            .find(|run| run.id == run_id && run.state.is_active())
            .map(|run| run.sequence)
    }

    /// Applies one pushed Channel 1 [`RunEvent`] into `session_id` and updates
    /// its display feed immediately (used by push-driven Channel 1 v2 clients).
    pub fn apply_pushed_event(&self, session_id: &str, event: &RunEvent) -> bool {
        let mut sessions = self.sessions.lock().unwrap();
        let Some(session) = sessions.get_mut(session_id) else {
            return false;
        };
        let Some(run) = session.runs.iter_mut().find(|r| r.id == event.run_id) else {
            return false;
        };
        if apply_run_event(run, event) {
            self.publish(session);
            return true;
        }
        false
    }

    /// Returns `true` if `session_id` has already been listed from the Server or
    /// already tracks at least one run locally (e.g. from `submit`).
    pub fn is_known_or_listed(&self, session_id: &str) -> bool {
        self.sessions
            .lock()
            .unwrap()
            .get(session_id)
            .is_some_and(|s| s.listed || !s.runs.is_empty())
    }

    /// Ensures `session_id`'s historical runs have been fetched from `port` at
    /// least once, publishing them to the display feed.
    pub fn ensure_listed(
        &self,
        port: &dyn RunSource,
        session_id: &str,
    ) -> Result<Vec<DurableRun>, SessionPortError> {
        if session_id.is_empty() {
            return Ok(Vec::new());
        }
        let listed = self
            .sessions
            .lock()
            .unwrap()
            .get(session_id)
            .is_some_and(|s| s.listed);
        if !listed {
            self.install_listing(session_id, &port.get_runs(session_id)?);
        }
        Ok(self.runs(session_id))
    }

    /// A complete history reply (including an empty chat), unlike an
    /// incremental cloud history page. Do not issue another GetRuns.
    pub fn install_listing(&self, session_id: &str, runs: &[DurableRun]) {
        let history = self
            .sessions
            .lock()
            .unwrap()
            .get_mut(session_id)
            .map(|s| std::mem::take(&mut s.history))
            .unwrap_or_default();
        self.install_watch_snapshot(session_id, &history, runs.to_vec());
    }

    /// Reads the already-published display feed for `session_id` without
    /// blocking on a long-poll RPC.
    pub fn read_cached_display(
        &self,
        session_id: Option<&str>,
        after_revision: u64,
    ) -> DisplayRead {
        let Some(session_id) = session_id.filter(|id| !id.is_empty()) else {
            return DisplayRead::Unchanged;
        };
        let sessions = self.sessions.lock().unwrap();
        sessions
            .get(session_id)
            .map(|s| s.feed.read(after_revision))
            .unwrap_or(DisplayRead::Unchanged)
    }

    /// Returns the latest cached [`AgentProjection`] for `session_id`.
    pub fn current_projection(&self, session_id: Option<&str>) -> AgentProjection {
        let Some(session_id) = session_id.filter(|id| !id.is_empty()) else {
            return AgentProjection::default();
        };
        self.sessions
            .lock()
            .unwrap()
            .get(session_id)
            .map(|s| s.feed.current())
            .unwrap_or_default()
    }

    /// Reads what changed in `session_id` from `port` (its runs the first
    /// time, then the events of the run still going; that read may wait
    /// for them) and answers the display's changes after `after_revision`.
    /// A reader behind the display gets what it missed without waiting.
    pub fn read_display(
        &self,
        port: &dyn RunSource,
        session_id: Option<&str>,
        after_revision: u64,
    ) -> Result<DisplayRead, SessionPortError> {
        let Some(session_id) = session_id.filter(|id| !id.is_empty()) else {
            return Ok(DisplayRead::Unchanged);
        };
        let listed = self
            .sessions
            .lock()
            .unwrap()
            .get(session_id)
            .is_some_and(|s| s.listed);
        if !listed {
            self.install_listing(session_id, &port.get_runs(session_id)?);
        }
        // What the reader has not seen yet goes out at once; only a reader
        // that is up to date waits for the running turn's next events.
        let (behind, followed) = {
            let sessions = self.sessions.lock().unwrap();
            let session = sessions.get(session_id);
            (
                session.is_some_and(|s| s.feed.revision() != after_revision),
                session.and_then(RunSession::followed),
            )
        };
        if !behind && let Some((run_id, after_seq)) = followed {
            let events = port.poll_events(&run_id, after_seq)?;
            let mut sessions = self.sessions.lock().unwrap();
            if let Some(session) = sessions.get_mut(session_id) {
                if let Some(run) = session.runs.iter_mut().find(|r| r.id == run_id) {
                    for event in &events {
                        apply_run_event(run, event);
                    }
                }
                self.publish(session);
            }
        }
        let sessions = self.sessions.lock().unwrap();
        Ok(sessions
            .get(session_id)
            .map(|s| s.feed.read(after_revision))
            .unwrap_or(DisplayRead::Unchanged))
    }

    /// The status of `session_id` as its runs tell it.
    pub fn install_title(&self, session_id: &str, title: Option<String>) {
        if let Some(title) = title.filter(|t| !t.trim().is_empty()) {
            self.sessions
                .lock()
                .unwrap()
                .entry(session_id.to_owned())
                .or_default()
                .title = Some(title);
        }
    }

    pub fn status(&self, session_id: Option<&str>) -> SessionStatus {
        let Some(session_id) = session_id.filter(|id| !id.is_empty()) else {
            return SessionStatus {
                runs_empty: true,
                can_release: true,
                ..SessionStatus::default()
            };
        };
        let sessions = self.sessions.lock().unwrap();
        let session = sessions.get(session_id);
        let runs = session.map(|s| s.runs.as_slice()).unwrap_or_default();
        let last = current_run(runs);
        let first = runs.first();
        let active = last.is_some_and(|r| r.state.is_active());
        SessionStatus {
            session_id: Some(session_id.to_owned()),
            observed_run: session.zip(last).map(|(session, run)| super::ObservedRun {
                id: run.id.clone(),
                state: run.state,
                display_revision: session.feed.revision(),
            }),
            record_title: session.and_then(|s| s.title.clone()),
            runs_empty: runs.is_empty(),
            running: active,
            stopping: last.is_some_and(DurableRun::stop_pending),
            waiting_approval: last.is_some_and(DurableRun::has_pending_approval),
            waiting_question: last.is_some_and(|r| r.accepts_answers() && !r.questions.is_empty()),
            can_release: true,
            exceptional_state: last.and_then(|r| {
                if r.awaiting_confirmation() {
                    Some(DurableRunState::OutcomeUnknown.as_str().to_owned())
                } else if matches!(
                    r.state,
                    DurableRunState::Failed
                        | DurableRunState::Conflict
                        | DurableRunState::OutcomeUnknown
                ) {
                    Some(r.state.as_str().to_owned())
                } else {
                    None
                }
            }),
            exceptional_code: last
                .filter(|r| !r.state.is_active() || r.awaiting_confirmation())
                .and_then(|r| r.error_code.clone()),
            exceptional_message: last
                .filter(|r| r.state == DurableRunState::Failed)
                .and_then(|r| r.error_message.clone()),
            team: TeamSessionMeta {
                visibility: if runs
                    .iter()
                    .any(|r| r.visibility == SessionVisibility::Project)
                {
                    SessionVisibility::Project
                } else {
                    SessionVisibility::Private
                },
                owner_user_id: first.and_then(|r| r.sender_id.clone()),
                owner_name: first.and_then(|r| r.sender_name.clone()),
                ..TeamSessionMeta::default()
            },
            ..SessionStatus::default()
        }
    }
}
