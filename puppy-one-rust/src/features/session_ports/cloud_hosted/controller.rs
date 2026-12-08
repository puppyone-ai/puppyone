//! The hosted Agent as an `agent-chat` runtime (`CloudAgentController`,
//! `CloudAgentWorkbench`'s history and `cloudAgentProjection`).
//!
//! - One controller per tab owns its receipts and run copies; the Hub of a
//!   target shares the known Agents, the history catalog (one request per
//!   Agent, concurrent refreshes joined) and which sessions are open.
//! - Opening a tab, a new chat or typing sends nothing; the first send goes
//!   through durable admission with a persisted request UUID. A lost
//!   receipt is queried before the same UUID is submitted again; only a
//!   definite 4xx forgets it.
//! - Event reads are bounded batches resumed by sequence; EOF is never
//!   completion; `reset` replaces the copy. Dropping a tab cancels its
//!   observation only — it never sends Stop. Stop and approvals are commands
//!   against the exact run.
//! - A run whose publication is `committed` invalidates the Cloud content
//!   once (`onPublication`); chat text is never parsed for success.

use crate::{
    cloud::auth::Cancellation,
    wake::Wake,
    workspace::cloud::agent::{Client, Run, Session, Submission},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

/// `CLOUD_AGENT_LABEL`: the hosted runtime's name and assistant role.
pub const LABEL: &str = "Puppyone Agent";
pub const INSTALLATION_ID: &str = "puppyone-cloud-agent";

/// Where a target's receipts and known Agents persist.
pub fn storage_dir() -> PathBuf {
    if cfg!(test) {
        std::env::temp_dir().join(format!("puppyone-cloud-agent-tests-{}", std::process::id()))
    } else {
        crate::platform::data_dir().join("cloud-agent")
    }
}

/// Background sync interval while a shared team channel is idle (waiting for
/// teammates to post new runs).
const IDLE_SHARED_POLL_MS: u64 = 2_000;
/// Maximum time `take_over` waits for an active run to transition out of an
/// active state after requesting Stop.
const TAKEOVER_WAIT_MS: u64 = 10_000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Saved {
    session_id: Option<String>,
    agent_id: Option<String>,
    #[serde(default)]
    visibility: Option<String>,
    #[serde(default)]
    owner_user_id: Option<String>,
    #[serde(default)]
    owner_name: Option<String>,
    pending: Option<Submission>,
}

/// `HistoryState`: the target's conversations, newest first.
#[derive(Clone, Debug, Default)]
pub struct CloudHistory {
    pub sessions: Vec<Session>,
    pub loading: bool,
    pub loaded: bool,
    pub error: Option<String>,
    pub revision: u64,
}

/// One target's shared state (`CloudAgentWorkbench` minus its layout).
pub struct Hub {
    client: Client,
    personal_agent: Mutex<Option<crate::workspace::cloud::agent_compute_api::Client>>,
    dir: PathBuf,
    storage: String,
    current_user: Option<String>,
    team_machine: AtomicBool,
    idle_poll_ms: AtomicU64,
    agents: Mutex<BTreeSet<String>>,
    open: Mutex<HashMap<u64, String>>,
    history: Mutex<CloudHistory>,
    wakes: Mutex<HashMap<u64, Wake>>,
    next_actor: AtomicU64,
    on_publication: Box<dyn Fn() + Send + Sync>,
}
impl Hub {
    /// `storage` namespaces persistence (API, account, Project, root).
    pub fn new(
        client: Client,
        storage: String,
        dir: PathBuf,
        on_publication: Box<dyn Fn() + Send + Sync>,
    ) -> Arc<Self> {
        Self::new_with_user(client, storage, dir, None, on_publication)
    }
    /// Like [`Hub::new`], also recording the signed-in user's ID so shared
    /// team channels can distinguish self vs teammate messages.
    pub fn new_with_user(
        client: Client,
        storage: String,
        dir: PathBuf,
        current_user: Option<String>,
        on_publication: Box<dyn Fn() + Send + Sync>,
    ) -> Arc<Self> {
        let agents: BTreeSet<String> = read_json(&agents_path(&dir, &storage)).unwrap_or_default();
        Arc::new(Self {
            client,
            personal_agent: Mutex::new(None),
            dir,
            storage,
            current_user,
            team_machine: AtomicBool::new(false),
            idle_poll_ms: AtomicU64::new(IDLE_SHARED_POLL_MS),
            agents: Mutex::new(agents),
            open: Mutex::default(),
            history: Mutex::default(),
            wakes: Mutex::default(),
            next_actor: AtomicU64::new(1),
            on_publication,
        })
    }
    /// Signed-in user's ID, when known.
    pub fn current_user(&self) -> Option<&str> {
        self.current_user.as_deref()
    }
    /// Attaches the Personal Agent Compute control-plane API client used to
    /// sync Personal BYO sessions (`Codex`, `Claude Code`, `OpenCode`, `Pi`)
    /// across devices without waking any VM.
    pub fn set_personal_agent_client(
        &self,
        client: crate::workspace::cloud::agent_compute_api::Client,
    ) {
        *self.personal_agent.lock().unwrap() = Some(client);
    }
    /// Personal Agent Compute control-plane API client, when available.
    pub fn personal_agent_client(
        &self,
    ) -> Option<crate::workspace::cloud::agent_compute_api::Client> {
        self.personal_agent.lock().unwrap().clone()
    }
    /// Marks whether this Hub serves a shared Team Cloud Computer (as opposed
    /// to the user's own Personal Cloud Computer).
    pub fn set_team_machine(&self, team: bool) {
        if self.team_machine.swap(team, Ordering::SeqCst) != team {
            self.notify_all();
        }
    }
    /// Whether this Hub serves a shared Team Cloud Computer.
    pub fn is_team_machine(&self) -> bool {
        self.team_machine.load(Ordering::SeqCst)
    }
    /// Updates a session's visibility (`"project"` or `"private"`) on the
    /// server and immediately refreshes the local history snapshot.
    pub fn set_session_visibility(
        self: &Arc<Self>,
        session_id: String,
        shared: bool,
        done: Box<dyn FnOnce(crate::workspace::cloud::agent::Result<Session>) + Send>,
    ) {
        let hub = self.clone();
        let visibility = if shared { "project" } else { "private" };
        std::thread::spawn(move || {
            let result = hub.client.set_session_visibility(&session_id, visibility);
            if let Ok(updated) = &result {
                {
                    let mut history = hub.history.lock().unwrap();
                    if let Some(existing) = history.sessions.iter_mut().find(|s| s.id == updated.id)
                    {
                        existing.visibility = updated.visibility.clone();
                        existing.owner_user_id = updated.owner_user_id.clone();
                        existing.owner_name = updated.owner_name.clone();
                        if !updated.updated_at.is_empty() {
                            existing.updated_at = updated.updated_at.clone();
                        }
                    } else {
                        history.sessions.insert(0, updated.clone());
                    }
                    history.revision += 1;
                }
                hub.notify_all();
            }
            done(result);
        });
    }
    #[cfg(test)]
    pub(crate) fn set_idle_poll_ms(&self, ms: u64) {
        self.idle_poll_ms.store(ms.max(20), Ordering::SeqCst);
    }
    fn notify_all(&self) {
        for wake in self.wakes.lock().unwrap().values() {
            wake.notify();
        }
    }
    /// Upserts a confirmed run's session metadata (visibility, owner, title)
    /// into the local history snapshot so the sidebar immediately reflects
    /// newly created tasks without waiting for a full history poll.
    fn upsert_session_from_run(&self, run: &Run, fallback_visibility: Option<&str>) {
        if run.session_id.is_empty() {
            return;
        }
        let visibility = run
            .session_visibility
            .clone()
            .or_else(|| fallback_visibility.map(str::to_owned));
        let owner_user_id = run
            .session_owner_user_id
            .clone()
            .or_else(|| run.user_id.clone())
            .or_else(|| self.current_user.clone());
        let owner_name = run
            .session_owner_name
            .clone()
            .or_else(|| run.sender_name.clone());
        let prompt_title =
            crate::agent::contract::display_state::clean_provisional_title(&run.prompt);
        {
            let mut history = self.history.lock().unwrap();
            if let Some(existing) = history.sessions.iter_mut().find(|s| s.id == run.session_id) {
                if visibility.is_some() {
                    existing.visibility = visibility;
                }
                if owner_user_id.is_some() {
                    existing.owner_user_id = owner_user_id;
                }
                if owner_name.is_some() {
                    existing.owner_name = owner_name;
                }
                if existing
                    .title
                    .as_deref()
                    .is_none_or(|t| t.trim().is_empty())
                {
                    existing.title = prompt_title;
                }
                if !run.updated_at.is_empty() {
                    existing.updated_at = run.updated_at.clone();
                }
            } else {
                history.sessions.insert(
                    0,
                    Session {
                        id: run.session_id.clone(),
                        agent_id: run.agent_id.clone(),
                        title: prompt_title,
                        mode: "cloud_pi".into(),
                        visibility,
                        owner_user_id,
                        owner_name,
                        updated_at: run.updated_at.clone(),
                    },
                );
            }
            history.revision += 1;
        }
        self.notify_all();
    }
    fn remember_agent(&self, agent: &str) {
        let mut agents = self.agents.lock().unwrap();
        if agents.insert(agent.to_owned()) {
            write_json(&agents_path(&self.dir, &self.storage), &*agents);
        }
    }
    /// `refreshHistory`: one request per distinct Agent, shared by every tab;
    /// a refresh in flight is joined. Never reads transcripts.
    pub fn refresh_history(self: &Arc<Self>) {
        {
            let mut history = self.history.lock().unwrap();
            if history.loading {
                return;
            }
            history.loading = true;
            history.error = None;
            history.revision += 1;
        }
        self.notify_all();
        let hub = self.clone();
        std::thread::spawn(move || {
            let mut agents: Vec<String> = hub.agents.lock().unwrap().iter().cloned().collect();
            let mut discovery_error: Option<String> = None;
            if agents.is_empty() {
                match hub.client.project_agents() {
                    Ok(discovered) => {
                        crate::platform::diagnostics::note(
                            "[cloud-agent] discovered project agents",
                            &[
                                ("project", &hub.client.project),
                                ("count", &discovered.len().to_string()),
                            ],
                        );
                        for agent in discovered {
                            hub.remember_agent(&agent);
                            agents.push(agent);
                        }
                    }
                    Err(e) => {
                        crate::platform::diagnostics::warn(
                            "[cloud-agent] project_agents failed",
                            serde_json::json!({
                                "project": hub.client.project,
                                "status": e.status,
                                "code": e.code,
                                "request_id": e.request_id,
                            }),
                        );
                        discovery_error = Some(e.message);
                    }
                }
            }
            let mut rows: HashMap<String, Session> = HashMap::new();
            let mut error = None;
            for agent in &agents {
                match hub.client.sessions(agent) {
                    Ok(list) => rows.extend(list.into_iter().map(|s| (s.id.clone(), s))),
                    Err(e) => {
                        crate::platform::diagnostics::warn(
                            "[cloud-agent] sessions query failed",
                            serde_json::json!({
                                "project": hub.client.project,
                                "status": e.status,
                                "code": e.code,
                                "request_id": e.request_id,
                            }),
                        );
                        error = Some(e.message);
                    }
                }
            }
            // Fresh devices whose project has no `kind=agent` access surface
            // (or whose discovered surface has 0 hosted sessions) fall back to
            // querying `/agents/sessions?project_id=...` directly and caching
            // any `agent_id`s returned by the server.
            if rows.is_empty() && error.is_none() {
                match hub.client.project_sessions() {
                    Ok(list) => {
                        crate::platform::diagnostics::note(
                            "[cloud-agent] project_sessions fallback",
                            &[
                                ("project", &hub.client.project),
                                ("sessions", &list.len().to_string()),
                            ],
                        );
                        for s in list {
                            if !s.agent_id.trim().is_empty() {
                                hub.remember_agent(&s.agent_id);
                            }
                            rows.insert(s.id.clone(), s);
                        }
                    }
                    Err(e) => {
                        crate::platform::diagnostics::warn(
                            "[cloud-agent] project_sessions fallback failed",
                            serde_json::json!({
                                "project": hub.client.project,
                                "status": e.status,
                                "code": e.code,
                                "request_id": e.request_id,
                            }),
                        );
                        // Older/strict servers require `agent_id` on `/agents/sessions`
                        // and return 400/404/405/422; don't surface a false error banner
                        // when `project_agents()` already succeeded with 0 surfaces.
                        let unsupported_fallback =
                            matches!(e.status, Some(400 | 404 | 405 | 422));
                        if agents.is_empty() {
                            error = discovery_error
                                .take()
                                .or_else(|| (!unsupported_fallback).then_some(e.message));
                        }
                    }
                }
            }
            let mut sessions: Vec<Session> = rows.into_values().collect();
            sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
            // Sync user-scoped Personal BYO sessions (`Codex`, `Claude Code`,
            // `OpenCode`, `Pi`) via Control Plane (zero VM wake):
            // 1. Pull remote summaries & soft-delete tombstones into local index.
            // 2. Backfill-upload any local sessions missing from or newer than cloud.
            if let Some(pa) = hub.personal_agent_client() {
                match pa.list_sessions(hub.project(), 200) {
                    Ok(remote) => {
                        let deleted_set: HashSet<&str> = remote
                            .deleted_session_ids
                            .iter()
                            .map(String::as_str)
                            .collect();
                        let remote_ms_by_id: HashMap<&str, i64> = remote
                            .sessions
                            .iter()
                            .map(|s| (s.session_id.as_str(), s.updated_at_ms))
                            .collect();
                        let summaries: Vec<crate::features::session_ports::cloud_byo::ByoSessionSummary> = remote
                            .sessions
                            .iter()
                            .cloned()
                            .filter_map(crate::features::session_ports::cloud_byo::ByoSessionSummary::from_wire)
                            .collect();
                        crate::features::session_ports::cloud_byo::merge_remote_summaries(
                            hub.dir(),
                            hub.storage(),
                            &summaries,
                            &remote.deleted_session_ids,
                        );
                        // Backfill local BYO sessions created before cloud sync
                        // or while offline (bounded to 20 per refresh).
                        let mut uploaded = 0usize;
                        for local in crate::features::session_ports::cloud_byo::list(hub.dir(), hub.storage()) {
                            if uploaded >= 20 {
                                break;
                            }
                            if deleted_set.contains(local.session_id.as_str()) {
                                continue;
                            }
                            let needs_push = remote_ms_by_id
                                .get(local.session_id.as_str())
                                .is_none_or(|&remote_ms| local.updated_at_ms > remote_ms);
                            if !needs_push {
                                continue;
                            }
                            if let Some(record) =
                                crate::features::session_ports::cloud_byo::load(hub.dir(), hub.storage(), &local.session_id)
                                && !record.runs.is_empty()
                            {
                                let wire = record.to_wire();
                                let _ = pa.upsert_session(hub.project(), &record.session_id, &wire);
                                uploaded += 1;
                            }
                        }
                    }
                    Err(err)
                        if !crate::workspace::cloud::agent_compute_api::Client::is_route_unsupported(
                            &err,
                        ) =>
                    {
                        crate::platform::diagnostics::warn(
                            "[cloud-agent] personal_agent sessions sync failed",
                            serde_json::json!({
                                "project": hub.client.project,
                                "status": err.status_code(),
                            }),
                        );
                    }
                    Err(_) => {}
                }
            }
            {
                let mut history = hub.history.lock().unwrap();
                if error.is_none() {
                    history.sessions = sessions;
                    history.loaded = true;
                }
                history.error = error;
                history.loading = false;
                history.revision += 1;
            }
            hub.notify_all();
        });
    }
    /// The Project this Hub serves.
    pub fn project(&self) -> &str {
        &self.client.project
    }
    /// Local persistence root for this Hub (`<data_dir>/cloud-agent`).
    pub(crate) fn dir(&self) -> &std::path::Path {
        &self.dir
    }
    /// Deterministic persistence namespace (`(api, user, project, root)`).
    pub(crate) fn storage(&self) -> &str {
        &self.storage
    }
    /// Signals watchers (e.g. History browsers & `Sessions`) that locally
    /// catalogued Personal BYO sessions for this Hub changed.
    pub(crate) fn notify_history_changed(&self) {
        {
            let mut history = self.history.lock().unwrap();
            history.revision += 1;
        }
        self.notify_all();
    }
    /// Whether this Hub currently has a live Compute-Plane `workbench_id`.
    pub fn has_workbench(&self) -> bool {
        self.client.has_workbench()
    }
    /// Attaches or refreshes the live Compute-Plane `workbench_id` on this Hub
    /// without replacing the Hub or interrupting open chat controllers.
    pub fn attach_workbench(&self, workbench: String) {
        self.client.attach_workbench(workbench);
    }
    /// Clears any cached Compute-Plane `workbench_id` when the sandbox sleeps
    /// or its lease is invalidated, keeping Control-Plane reads intact so the
    /// next `TypingIntent` or `Submit` cleanly re-wakes compute.
    pub fn detach_workbench(&self) {
        self.client.detach_workbench();
    }
    /// The conversation `id` a link names, when this person can read it
    /// (`GET /agents/sessions/{id}/runs` is the Cloud's own check): `done`
    /// gets it, or `None` when it is unknown, not theirs or unreachable.
    /// Reads no transcript beyond the first run's prompt.
    pub fn resolve_session(
        self: &Arc<Self>,
        id: String,
        done: Box<dyn FnOnce(Option<Session>) + Send>,
    ) {
        let hub = self.clone();
        std::thread::spawn(move || {
            let found = hub.client.runs(&id).ok().and_then(|runs| {
                let first = runs.first()?;
                let last = runs.last()?;
                Some(Session {
                    id: id.clone(),
                    agent_id: first.agent_id.clone(),
                    title: crate::agent::contract::display_state::clean_provisional_title(
                        &first.prompt,
                    ),
                    mode: "cloud_pi".into(),
                    visibility: last
                        .session_visibility
                        .clone()
                        .or_else(|| first.session_visibility.clone()),
                    owner_user_id: last
                        .session_owner_user_id
                        .clone()
                        .or_else(|| first.session_owner_user_id.clone())
                        .or_else(|| first.user_id.clone()),
                    owner_name: last
                        .session_owner_name
                        .clone()
                        .or_else(|| first.session_owner_name.clone())
                        .or_else(|| first.sender_name.clone()),
                    updated_at: last.updated_at.clone(),
                })
            });
            done(found);
        });
    }
    /// `getHistory()`.
    pub fn history(&self) -> CloudHistory {
        self.history.lock().unwrap().clone()
    }
    /// Follows the shared history (`subscribeHistory`).
    pub fn watch_history(&self, wake: Wake) -> u64 {
        let id = self.next_actor.fetch_add(1, Ordering::SeqCst);
        self.wakes.lock().unwrap().insert(id, wake);
        id
    }
    pub fn unwatch(&self, id: u64) {
        self.wakes.lock().unwrap().remove(&id);
    }
    /// The open conversation of every other tab.
    fn open_elsewhere(&self, actor: u64) -> HashSet<String> {
        self.open
            .lock()
            .unwrap()
            .iter()
            .filter(|(a, _)| **a != actor)
            .map(|(_, s)| s.clone())
            .collect()
    }
    /// Allocates an actor id for a Personal BYO tab and optionally claims
    /// `session_id` in `hub.open` so duplicate-open and History guards stay accurate.
    pub(crate) fn register_open_actor(
        &self,
        session_id: Option<&str>,
    ) -> Result<u64, String> {
        let actor = self.next_actor.fetch_add(1, Ordering::SeqCst);
        if let Some(sid) = session_id.filter(|s| !s.trim().is_empty()) {
            if self.open_elsewhere(actor).contains(sid) {
                return Err("This conversation is already open.".into());
            }
            self.open.lock().unwrap().insert(actor, sid.to_owned());
        }
        Ok(actor)
    }
    /// Updates the open session id recorded for `actor`.
    pub(crate) fn set_open_session(&self, actor: u64, session_id: &str) {
        if !session_id.trim().is_empty() {
            self.open
                .lock()
                .unwrap()
                .insert(actor, session_id.to_owned());
        }
    }
    /// Releases `actor` from `hub.open` when its tab drops.
    pub(crate) fn unregister_actor(&self, actor: u64) {
        self.open.lock().unwrap().remove(&actor);
    }
}
fn agents_path(dir: &std::path::Path, storage: &str) -> PathBuf {
    dir.join(format!(
        "{}-agents.json",
        blake3::hash(storage.as_bytes()).to_hex()
    ))
}
fn read_json<T: serde::de::DeserializeOwned>(path: &std::path::Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}
/// Unavailable storage never blocks chat; the memory copy stays usable.
fn write_json<T: Serialize>(path: &std::path::Path, value: &T) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec(value) {
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

#[derive(Default)]
struct CoreState {
    saved: Saved,
    /// Optional known title carried when reopening a Cloud session directly by
    /// `session_id` before `Hub::history()` or `runs` arrive.
    seed_title: Option<String>,
    runs: Vec<Run>,
    loading: bool,
    submitting: bool,
    /// Compute Plane is currently waking (`ensure_workbench`) to accept this submission.
    waking_compute: bool,
    /// `send` handed a prompt over; `submit` has not taken it yet.
    sending: bool,
    /// The composer's text (`state.draft`).
    draft: String,
    resolving: Option<String>,
    visibility_updating: bool,
    taken_over_notice: Option<String>,
    error: Option<String>,
    /// The failed request's HTTP status (`error.status`).
    error_status: Option<u16>,
    /// Allowlisted server reason code for the failed request.
    error_code: Option<&'static str>,
    /// Server `X-Request-Id` for the failed request, if provided.
    error_request_id: Option<String>,
    reconnecting: bool,
    /// Selection epoch: a new chat or session drops late results.
    revision: u64,
    published: HashSet<String>,
    decisions: HashMap<String, (String, bool)>,
    changed: u64,
}
impl CoreState {
    fn clear_error(&mut self) {
        self.error = None;
        self.error_status = None;
        self.error_code = None;
        self.error_request_id = None;
    }
    fn set_error(&mut self, error: &crate::workspace::cloud::agent::Error) {
        self.error = Some(error.message.clone());
        self.error_status = error.status;
        self.error_code = error.code;
        self.error_request_id = error.request_id.clone();
        crate::platform::diagnostics::warn(
            "[cloud-agent] request failed",
            serde_json::json!({
                "status": error.status,
                "code": error.code,
                "request_id": error.request_id,
                "unknown": error.unknown,
            }),
        );
    }
}
/// One tab's controller, shared with its command and observation threads.
struct Core {
    hub: Arc<Hub>,
    actor: u64,
    path: PathBuf,
    state: Mutex<CoreState>,
    wake: Wake,
    cancel: Cancellation,
}
impl Core {
    fn patch(&self, f: impl FnOnce(&mut CoreState)) {
        {
            let mut state = self.state.lock().unwrap();
            f(&mut state);
            state.changed += 1;
        }
        self.wake.notify();
    }
    fn save(&self) {
        let saved = self.state.lock().unwrap().saved.clone();
        if let Some(session) = &saved.session_id {
            self.hub
                .open
                .lock()
                .unwrap()
                .insert(self.actor, session.clone());
        } else {
            self.hub.open.lock().unwrap().remove(&self.actor);
        }
        write_json(&self.path, &saved);
    }
    fn persist_transcript_cache(&self) {
        let (session_id, runs) = {
            let s = self.state.lock().unwrap();
            (s.saved.session_id.clone(), s.runs.clone())
        };
        if let Some(sid) = session_id {
            super::transcript_cache::store(&self.hub.dir, &self.hub.storage, &sid, &runs);
        }
    }
    fn revision(&self) -> u64 {
        self.state.lock().unwrap().revision
    }
    fn alive(&self) -> bool {
        self.cancel.check().is_ok()
    }
    /// Sleeps in slices, returning `false` once observation ended.
    fn pause(&self, ms: u64) -> bool {
        let mut left = ms;
        while left > 0 {
            if !self.alive() {
                return false;
            }
            let step = left.min(50);
            std::thread::sleep(Duration::from_millis(step));
            left -= step;
        }
        self.alive()
    }
    /// A newer copy of a run; receipts without tools keep the known ones.
    fn accept(state: &mut CoreState, run: Run) {
        if let Some(vis) = run
            .session_visibility
            .as_deref()
            .filter(|v| matches!(*v, "project" | "private"))
        {
            state.saved.visibility = Some(vis.to_owned());
        }
        if let Some(owner_id) = run
            .session_owner_user_id
            .as_deref()
            .filter(|s| !s.is_empty())
        {
            state.saved.owner_user_id = Some(owner_id.to_owned());
        } else if state.saved.owner_user_id.is_none()
            && let Some(uid) = run.user_id.as_deref().filter(|s| !s.is_empty())
        {
            state.saved.owner_user_id = Some(uid.to_owned());
        }
        if let Some(owner_name) = run
            .session_owner_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            state.saved.owner_name = Some(owner_name.to_owned());
        } else if state.saved.owner_name.is_none()
            && let Some(sender) = run
                .sender_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            state.saved.owner_name = Some(sender.to_owned());
        }
        if state
            .saved
            .agent_id
            .as_deref()
            .is_none_or(|a| a.trim().is_empty())
            && !run.agent_id.trim().is_empty()
        {
            state.saved.agent_id = Some(run.agent_id.clone());
        }
        let old = state.runs.iter().find(|r| r.id == run.id);
        if old.is_some_and(|old| old.sequence > run.sequence) {
            return;
        }
        let tools = run
            .tools
            .clone()
            .or_else(|| old.and_then(|o| o.tools.clone()))
            .unwrap_or_default();
        let user_id = run
            .user_id
            .clone()
            .or_else(|| old.and_then(|o| o.user_id.clone()));
        let sender_name = run
            .sender_name
            .clone()
            .or_else(|| old.and_then(|o| o.sender_name.clone()));
        let sender_avatar_url = run
            .sender_avatar_url
            .clone()
            .or_else(|| old.and_then(|o| o.sender_avatar_url.clone()));
        let session_visibility = run
            .session_visibility
            .clone()
            .or_else(|| old.and_then(|o| o.session_visibility.clone()));
        let session_owner_user_id = run
            .session_owner_user_id
            .clone()
            .or_else(|| old.and_then(|o| o.session_owner_user_id.clone()));
        let session_owner_name = run
            .session_owner_name
            .clone()
            .or_else(|| old.and_then(|o| o.session_owner_name.clone()));
        state.runs.retain(|r| r.id != run.id);
        state.runs.push(Run {
            tools: Some(tools),
            user_id,
            sender_name,
            sender_avatar_url,
            session_visibility,
            session_owner_user_id,
            session_owner_name,
            ..run
        });
        state.runs.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        if state.taken_over_notice.is_some()
            && state.runs.last().is_some_and(|last| {
                last.user_id.is_some() && last.user_id == state.saved.owner_user_id
            })
        {
            state.taken_over_notice = None;
        }
    }
    /// Mirrors session-level metadata (visibility, owner) updated from sidebar
    /// actions or background history polls into this open tab's state.
    fn sync_from_history(&self, revision: u64) {
        let session_id = {
            let s = self.state.lock().unwrap();
            if s.revision != revision {
                return;
            }
            s.saved.session_id.clone()
        };
        let Some(session_id) = session_id else {
            return;
        };
        let remote = self
            .hub
            .history()
            .sessions
            .into_iter()
            .find(|s| s.id == session_id);
        let Some(remote) = remote else {
            return;
        };
        let mut changed = false;
        self.patch(|s| {
            if s.revision != revision {
                return;
            }
            if let Some(vis) = remote.visibility.as_deref()
                && s.saved.visibility.as_deref() != Some(vis)
            {
                s.saved.visibility = Some(vis.to_owned());
                changed = true;
            }
            if let Some(owner_id) = remote.owner_user_id.as_deref().filter(|v| !v.is_empty())
                && s.saved.owner_user_id.as_deref() != Some(owner_id)
            {
                s.saved.owner_user_id = Some(owner_id.to_owned());
                changed = true;
            }
            if let Some(owner_name) = remote
                .owner_name
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                && s.saved.owner_name.as_deref() != Some(owner_name)
            {
                s.saved.owner_name = Some(owner_name.to_owned());
                changed = true;
            }
        });
        if changed {
            self.save();
        }
    }
    fn confirm(&self, run: Run, revision: u64) -> bool {
        let agent = run.agent_id.clone();
        let confirmed_run = run.clone();
        let mut confirmed = false;
        let mut fallback_visibility = None;
        self.patch(|s| {
            if s.revision != revision {
                return;
            }
            if s.saved
                .pending
                .as_ref()
                .is_some_and(|p| p.prompt == s.draft)
            {
                s.draft.clear();
            }
            s.saved.session_id = Some(run.session_id.clone());
            s.saved.agent_id = Some(run.agent_id.clone());
            s.saved.pending = None;
            s.clear_error();
            Self::accept(s, run);
            fallback_visibility = s.saved.visibility.clone();
            confirmed = true;
        });
        if confirmed {
            self.hub.remember_agent(&agent);
            self.save();
            self.persist_transcript_cache();
            self.hub
                .upsert_session_from_run(&confirmed_run, fallback_visibility.as_deref());
        }
        confirmed
    }
    /// `load`: the pending receipt, the session's runs, its latest snapshot.
    /// Fetches `runs` and the latest run's full `snapshot` (including tools)
    /// before committing them in one atomic patch so reopening a chat never
    /// paints a tool-less page first and jumps once tools arrive.
    fn load(self: &Arc<Self>) {
        let revision = self.revision();
        self.patch(|s| {
            s.loading = true;
            s.clear_error();
        });
        let mut fetched_runs: Vec<Run> = Vec::new();
        let mut fetched_last: Option<Run> = None;
        let mut learned_agent: Option<String> = None;
        let result = (|| -> Result<(), crate::workspace::cloud::agent::Error> {
            let pending = self.state.lock().unwrap().saved.pending.clone();
            if let Some(pending) = pending {
                match self.hub.client.receipt(&pending.request_id) {
                    Ok(run) => {
                        self.confirm(run, revision);
                    }
                    Err(e) if e.status == Some(404) => {}
                    Err(e) => return Err(e),
                }
            }
            let session = self.state.lock().unwrap().saved.session_id.clone();
            if let Some(session) = session {
                let runs = self.hub.client.runs(&session)?;
                if self.revision() != revision {
                    return Ok(());
                }
                let last = runs.last().map(|r| r.id.clone());
                learned_agent = runs
                    .iter()
                    .rev()
                    .find(|r| !r.agent_id.trim().is_empty())
                    .map(|r| r.agent_id.clone());
                fetched_runs = runs;
                if let Some(last) = last {
                    let next = self.hub.client.snapshot(&last)?;
                    if self.revision() != revision {
                        return Ok(());
                    }
                    fetched_last = Some(next);
                }
            }
            Ok(())
        })();
        if self.revision() == revision
            && let Some(agent) = learned_agent
        {
            self.hub.remember_agent(&agent);
            self.save();
        }
        self.patch(|s| {
            if s.revision == revision {
                for run in fetched_runs {
                    Self::accept(s, run);
                }
                if let Some(next) = fetched_last {
                    Self::accept(s, next);
                }
                if let Err(e) = result {
                    s.set_error(&e);
                }
                s.loading = false;
            }
        });
        self.persist_transcript_cache();
    }
    fn busy(s: &CoreState) -> bool {
        s.submitting || s.loading || s.runs.last().is_some_and(Run::active)
    }
    fn submit(
        self: &Arc<Self>,
        prompt: String,
        attachments: Vec<crate::workspace::cloud::agent::CloudAttachment>,
        request_id: Option<String>,
    ) {
        // A send while the tab is still loading waits for it (the composer
        // has already handed over its text).
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while self.state.lock().unwrap().loading && std::time::Instant::now() < deadline {
            if !self.pause(20) {
                break;
            }
        }
        let effective_prompt = if prompt.trim().is_empty() && !attachments.is_empty() {
            "Inspect the attached image(s).".to_owned()
        } else {
            prompt
        };
        let (input, pending, revision) = {
            let mut s = self.state.lock().unwrap();
            s.sending = false;
            s.changed += 1;
            if Self::busy(&s) || (effective_prompt.trim().is_empty() && attachments.is_empty()) {
                drop(s);
                self.wake.notify();
                return;
            }
            // A lost receipt keeps its original body and UUID.
            let pending = s.saved.pending.clone();
            if let Some(p) = &pending
                && (p.prompt != effective_prompt || p.attachments != attachments)
            {
                s.clear_error();
                s.error = Some("Confirm the previous message before sending another.".into());
                s.changed += 1;
                drop(s);
                self.wake.notify();
                return;
            }
            let input = pending.clone().unwrap_or_else(|| {
                let session_visibility = if s.saved.session_id.is_none()
                    && s.saved.visibility.as_deref() == Some("project")
                {
                    Some("project".into())
                } else {
                    None
                };
                Submission {
                    request_id: request_id
                        .clone()
                        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                    prompt: effective_prompt.clone(),
                    session_id: s.saved.session_id.clone(),
                    agent_id: s.saved.agent_id.clone(),
                    session_visibility,
                    attachments: attachments.clone(),
                }
            });
            s.saved.pending = Some(input.clone());
            s.submitting = true;
            s.clear_error();
            s.changed += 1;
            (input, pending, s.revision)
        };
        self.save();
        self.wake.notify();
        let on_waking = || {
            self.patch(|s| {
                if s.revision == revision {
                    s.waking_compute = true;
                }
            });
        };
        let result = if pending.is_some() {
            match self.hub.client.receipt(&input.request_id) {
                Err(e) if e.status == Some(404) => {
                    self.hub.client.submit_with_progress(&input, on_waking)
                }
                other => other,
            }
        } else {
            self.hub.client.submit_with_progress(&input, on_waking)
        };
        match result {
            Ok(run) => {
                self.confirm(run, revision);
            }
            Err(error) => {
                // A definite refusal is unaccepted; transport loss stays
                // pending for receipt recovery.
                self.patch(|s| {
                    if s.revision == revision {
                        if error.refused() {
                            s.saved.pending = None;
                        }
                        s.set_error(&error);
                    }
                });
                self.save();
            }
        }
        self.patch(|s| {
            if s.revision == revision {
                s.submitting = false;
                s.waking_compute = false;
            }
        });
    }
    fn command(
        self: &Arc<Self>,
        id: String,
        action: impl FnOnce(&Client) -> crate::workspace::cloud::agent::Result<Run>,
    ) {
        let revision = self.revision();
        self.patch(|s| {
            s.resolving = Some(id);
            s.clear_error();
        });
        let result = action(&self.hub.client).and_then(|run| self.hub.client.snapshot(&run.id));
        self.patch(|s| {
            if s.revision == revision {
                match result {
                    Ok(run) => Self::accept(s, run),
                    Err(e) => s.set_error(&e),
                }
                s.resolving = None;
            }
        });
    }
    fn stop(self: &Arc<Self>) {
        let run = {
            let s = self.state.lock().unwrap();
            match s.runs.last() {
                Some(run) if run.active() && !run.stop_requested && s.resolving.is_none() => {
                    run.id.clone()
                }
                _ => return,
            }
        };
        self.command("stop".into(), |client| client.stop(&run));
    }
    /// Stops the active run (including a teammate's run in a shared team
    /// channel), waits for it to settle, and optionally submits `prompt` right
    /// afterward so takeover feels single-step and never drops user text.
    fn take_over(self: &Arc<Self>, prompt: Option<String>) {
        let prompt = prompt.filter(|p| !p.trim().is_empty());
        let (active_run, revision) = {
            let s = self.state.lock().unwrap();
            match s.runs.last() {
                Some(run) if run.active() => {
                    (Some((run.id.clone(), run.stop_requested)), s.revision)
                }
                _ => (None, s.revision),
            }
        };
        let Some((run_id, already_stopping)) = active_run else {
            if let Some(text) = prompt {
                self.submit(text, Vec::new(), None);
            }
            return;
        };
        let Some(text) = prompt else {
            self.stop();
            return;
        };
        self.patch(|s| {
            if s.revision == revision {
                s.resolving = Some("takeover".into());
                s.clear_error();
            }
        });
        if !already_stopping {
            match self.hub.client.stop(&run_id) {
                Ok(run) => {
                    self.patch(|s| {
                        if s.revision == revision {
                            Self::accept(s, run);
                        }
                    });
                }
                Err(error) => {
                    self.patch(|s| {
                        if s.revision == revision {
                            s.sending = false;
                            s.resolving = None;
                            s.set_error(&error);
                        }
                    });
                    return;
                }
            }
        }
        let deadline = std::time::Instant::now() + Duration::from_millis(TAKEOVER_WAIT_MS);
        let mut settled = false;
        while self.alive() && self.revision() == revision && std::time::Instant::now() < deadline {
            match self.hub.client.snapshot(&run_id) {
                Ok(next) => {
                    let done = !next.active();
                    self.patch(|s| {
                        if s.revision == revision {
                            Self::accept(s, next);
                        }
                    });
                    if done {
                        settled = true;
                        break;
                    }
                }
                Err(error) if error.terminal() => {
                    self.patch(|s| {
                        if s.revision == revision {
                            s.sending = false;
                            s.resolving = None;
                            s.set_error(&error);
                        }
                    });
                    return;
                }
                Err(_) => {}
            }
            if !self.pause(150) {
                break;
            }
        }
        self.patch(|s| {
            if s.revision == revision {
                s.resolving = None;
                if !settled {
                    s.sending = false;
                }
            }
        });
        if settled && self.alive() && self.revision() == revision {
            self.submit(text, Vec::new(), None);
        }
    }
    /// Changes a live session's visibility (`"project"` or `"private"`) on the
    /// server. Pre-send drafts are mutated locally by `set_shared`.
    fn update_visibility(self: &Arc<Self>, shared: bool) {
        let (session_id, revision) = {
            let mut s = self.state.lock().unwrap();
            if s.saved.session_id.is_none() && s.runs.is_empty() && !s.submitting {
                s.saved.visibility = if shared {
                    Some("project".into())
                } else {
                    Some("private".into())
                };
                s.changed += 1;
                drop(s);
                self.save();
                self.wake.notify();
                return;
            }
            if s.visibility_updating {
                return;
            }
            let Some(sid) = s.saved.session_id.clone() else {
                return;
            };
            s.visibility_updating = true;
            s.clear_error();
            s.changed += 1;
            (sid, s.revision)
        };
        self.wake.notify();
        let visibility = if shared { "project" } else { "private" };
        let result = self
            .hub
            .client
            .set_session_visibility(&session_id, visibility);
        match result {
            Ok(session) => {
                self.patch(|s| {
                    if s.revision == revision {
                        s.saved.visibility = session
                            .visibility
                            .clone()
                            .or_else(|| Some(visibility.to_owned()));
                        if session.owner_user_id.is_some() {
                            s.saved.owner_user_id = session.owner_user_id.clone();
                        }
                        if session.owner_name.is_some() {
                            s.saved.owner_name = session.owner_name.clone();
                        }
                        s.visibility_updating = false;
                    }
                });
                self.save();
                {
                    let mut history = self.hub.history.lock().unwrap();
                    if let Some(existing) = history.sessions.iter_mut().find(|s| s.id == session.id)
                    {
                        existing.visibility = session.visibility.clone();
                        existing.owner_user_id = session.owner_user_id.clone();
                        existing.owner_name = session.owner_name.clone();
                        if !session.updated_at.is_empty() {
                            existing.updated_at = session.updated_at.clone();
                        }
                        history.revision += 1;
                    }
                }
                self.hub.notify_all();
            }
            Err(error) => {
                self.patch(|s| {
                    if s.revision == revision {
                        s.visibility_updating = false;
                        s.set_error(&error);
                    }
                });
            }
        }
    }
    /// Explicitly takes over a teammate's team-visible task so it becomes yours
    /// (stopping any active run by the previous owner and unlocking the
    /// composer). Falls back cleanly if talking to an older server without
    /// `POST /agents/sessions/{id}/takeover`.
    fn takeover_task(self: &Arc<Self>) {
        let (session_id, active_run, revision) = {
            let mut s = self.state.lock().unwrap();
            if s.resolving.is_some() {
                return;
            }
            let Some(sid) = s.saved.session_id.clone() else {
                return;
            };
            let active = s
                .runs
                .last()
                .filter(|r| r.active())
                .map(|r| (r.id.clone(), r.stop_requested));
            s.resolving = Some("takeover".into());
            s.clear_error();
            s.changed += 1;
            (sid, active, s.revision)
        };
        self.wake.notify();
        let me_id = self.hub.current_user().map(str::to_owned);
        match self.hub.client.takeover_session(&session_id) {
            Ok(session) => {
                let notice_name = session
                    .owner_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| crate::localization::t("cloud.agent.sender.you").to_owned());
                self.patch(|s| {
                    if s.revision == revision {
                        s.saved.owner_user_id = session.owner_user_id.clone().or(me_id.clone());
                        s.saved.owner_name = session.owner_name.clone();
                        if session.visibility.is_some() {
                            s.saved.visibility = session.visibility.clone();
                        }
                        s.taken_over_notice = Some(notice_name);
                        s.resolving = None;
                    }
                });
                self.save();
                if let Some((run_id, _)) = active_run
                    && let Ok(next) = self.hub.client.snapshot(&run_id)
                {
                    self.patch(|s| {
                        if s.revision == revision {
                            Self::accept(s, next);
                        }
                    });
                }
                {
                    let mut history = self.hub.history.lock().unwrap();
                    if let Some(existing) = history.sessions.iter_mut().find(|s| s.id == session.id)
                    {
                        existing.owner_user_id = session.owner_user_id.clone().or(me_id);
                        existing.owner_name = session.owner_name.clone();
                        existing.visibility = session.visibility.clone();
                        history.revision += 1;
                    }
                }
                self.hub.notify_all();
            }
            Err(error) if matches!(error.status, Some(404 | 405)) => {
                // Backward-compatible fallback for older cloud backends that
                // do not yet expose `/agents/sessions/{id}/takeover`.
                if let Some((run_id, already_stopping)) = active_run
                    && !already_stopping
                    && let Ok(run) = self.hub.client.stop(&run_id)
                {
                    self.patch(|s| {
                        if s.revision == revision {
                            Self::accept(s, run);
                        }
                    });
                }
                let notice_name = crate::localization::t("cloud.agent.sender.you").to_owned();
                self.patch(|s| {
                    if s.revision == revision {
                        s.saved.owner_user_id = me_id.clone();
                        s.saved.owner_name = None;
                        s.taken_over_notice = Some(notice_name);
                        s.resolving = None;
                    }
                });
                self.save();
                self.hub.notify_all();
            }
            Err(error) => {
                self.patch(|s| {
                    if s.revision == revision {
                        s.resolving = None;
                        s.set_error(&error);
                    }
                });
            }
        }
    }
    /// The same decision UUID for a retried answer; a different answer to
    /// the same call is refused.
    fn approve(self: &Arc<Self>, call: String, allow: bool) {
        let (run, decision) = {
            let mut s = self.state.lock().unwrap();
            let Some(run) = s.runs.last().map(|r| r.id.clone()) else {
                return;
            };
            if s.resolving.is_some() {
                return;
            }
            let key = format!("{run}:{call}");
            let decision = match s.decisions.get(&key) {
                Some((_, previous)) if *previous != allow => return,
                Some((id, _)) => id.clone(),
                None => uuid::Uuid::new_v4().to_string(),
            };
            s.decisions.insert(key, (decision.clone(), allow));
            (run, decision)
        };
        let id = call.clone();
        self.command(id, |client| client.approve(&run, &call, &decision, allow));
    }
    fn notify_publications(&self) {
        let fresh = {
            let mut s = self.state.lock().unwrap();
            let ids: Vec<String> = s
                .runs
                .iter()
                .filter(|r| r.committed())
                .map(|r| r.id.clone())
                .collect();
            ids.into_iter()
                .filter(|id| s.published.insert(id.clone()))
                .count()
        };
        for _ in 0..fresh {
            (self.hub.on_publication)();
        }
    }
    /// `observe`: bounded batches by sequence; EOF still asks for the
    /// server's fact; 401/403/404 end observation. In shared team channels,
    /// idle observation also polls the session for teammates' new runs and
    /// immediately attaches to their SSE event stream.
    fn observe(self: &Arc<Self>) {
        self.load();
        let mut last_idle_sync = std::time::Instant::now();
        while self.alive() {
            let revision = self.revision();
            self.sync_from_history(revision);
            let (run, shared_session) = {
                let s = self.state.lock().unwrap();
                let is_shared = s.saved.visibility.as_deref() == Some("project")
                    || s.runs.iter().any(Run::is_shared);
                let session = is_shared.then(|| s.saved.session_id.clone()).flatten();
                (s.runs.last().cloned(), session)
            };
            self.notify_publications();
            let Some(run) = run.filter(Run::active) else {
                if let Some(session_id) = shared_session {
                    let poll_every =
                        Duration::from_millis(self.hub.idle_poll_ms.load(Ordering::SeqCst));
                    if last_idle_sync.elapsed() >= poll_every {
                        last_idle_sync = std::time::Instant::now();
                        match self.hub.client.runs(&session_id) {
                            Ok(runs) => {
                                if !self.alive() || self.revision() != revision {
                                    continue;
                                }
                                let latest_active =
                                    runs.last().filter(|r| r.active()).map(|r| r.id.clone());
                                let changed = {
                                    let s = self.state.lock().unwrap();
                                    runs.iter().any(|incoming| {
                                        s.runs
                                            .iter()
                                            .find(|existing| existing.id == incoming.id)
                                            .is_none_or(|existing| {
                                                existing.sequence < incoming.sequence
                                                    || existing.state != incoming.state
                                                    || existing.stop_requested
                                                        != incoming.stop_requested
                                            })
                                    })
                                };
                                if changed {
                                    let active_snapshot =
                                        latest_active.as_deref().and_then(|active_id| {
                                            self.hub.client.snapshot(active_id).ok()
                                        });
                                    if !self.alive() || self.revision() != revision {
                                        continue;
                                    }
                                    self.patch(|s| {
                                        if s.revision == revision {
                                            for run in runs {
                                                Self::accept(s, run);
                                            }
                                            if let Some(next) = active_snapshot {
                                                Self::accept(s, next);
                                            }
                                            s.reconnecting = false;
                                        }
                                    });
                                    self.persist_transcript_cache();
                                    self.notify_publications();
                                    continue;
                                }
                            }
                            Err(error) if error.terminal() => {
                                self.patch(|s| {
                                    if s.revision == revision {
                                        s.set_error(&error);
                                        s.reconnecting = false;
                                    }
                                });
                                break;
                            }
                            Err(_) => {}
                        }
                    }
                    let slice = self.hub.idle_poll_ms.load(Ordering::SeqCst).min(200);
                    if !self.pause(slice) {
                        break;
                    }
                    continue;
                }
                if !self.pause(500) {
                    break;
                }
                continue;
            };
            last_idle_sync = std::time::Instant::now();
            let step =
                (|| -> crate::workspace::cloud::agent::Result<bool> {
                    let events = self
                        .hub
                        .client
                        .events(&run.id, run.sequence, &self.cancel)?;
                    if !self.alive() || self.revision() != revision {
                        return Ok(false);
                    }
                    let next =
                        match events.iter().rev().find(|e| e.event == "reset") {
                            Some(reset) => serde_json::from_value::<Run>(reset.data.clone())
                                .map_err(|_| crate::workspace::cloud::agent::Error {
                                    status: None,
                                    code: None,
                                    request_id: None,
                                    unknown: false,
                                    message: "Cloud Agent returned an invalid reset.".into(),
                                })?,
                            None => self.hub.client.snapshot(&run.id)?,
                        };
                    if next.id != run.id || next.project_id != self.hub.client.project {
                        return Err(crate::workspace::cloud::agent::Error {
                            status: None,
                            code: None,
                            request_id: None,
                            unknown: false,
                            message: "Cloud Agent event target changed.".into(),
                        });
                    }
                    self.patch(|s| {
                        if s.revision == revision {
                            Self::accept(s, next);
                            s.reconnecting = false;
                        }
                    });
                    self.notify_publications();
                    Ok(events.is_empty())
                })();
            match step {
                Ok(idle) => {
                    if idle && !self.pause(200) {
                        break;
                    }
                }
                Err(error) => {
                    if !self.alive() {
                        break;
                    }
                    if error.terminal() {
                        self.patch(|s| {
                            s.set_error(&error);
                            s.reconnecting = false;
                        });
                        break;
                    }
                    self.patch(|s| s.reconnecting = true);
                    if !self.pause(1500) {
                        break;
                    }
                }
            }
        }
    }
}

/// Coarse lifecycle badge for a Cloud task's top bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CloudTaskStatus {
    #[default]
    Draft,
    Running,
    WaitingApproval,
    Done,
    Failed,
}

/// `CloudAgentState`: what a hosted chat shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CloudAgentState {
    pub session_id: Option<String>,
    pub agent_id: Option<String>,
    pub visibility: Option<String>,
    pub seed_title: Option<String>,
    pub owner_user_id: Option<String>,
    pub owner_name: Option<String>,
    pub current_user: Option<String>,
    pub team_machine: bool,
    pub visibility_updating: bool,
    pub taken_over_notice: Option<String>,
    pub pending: Option<Submission>,
    pub draft: String,
    pub runs: Vec<Run>,
    pub loading: bool,
    pub submitting: bool,
    pub waking_compute: bool,
    pub resolving: Option<String>,
    pub error: Option<String>,
    pub error_status: Option<u16>,
    pub error_code: Option<&'static str>,
    pub error_request_id: Option<String>,
    pub reconnecting: bool,
}

impl CloudAgentState {
    /// The latest run, while it is the server's to finish.
    pub fn running(&self) -> bool {
        self.runs.last().is_some_and(Run::active)
    }
    /// Whether this task is visible to the team (`visibility == "project"`).
    /// Note: locking a previously shared task clears `visibility` to `"private"`
    /// on the session, so explicit `"private"` wins over older run snapshots.
    pub fn is_shared(&self) -> bool {
        match self.visibility.as_deref() {
            Some("project") => true,
            Some("private") => false,
            _ => self.runs.last().is_some_and(Run::is_shared),
        }
    }
    /// Whether this task currently belongs to the signed-in user (or is an
    /// unsent draft / legacy task without owner attribution).
    pub fn is_owner(&self) -> bool {
        if self.session_id.is_none() && self.runs.is_empty() {
            return true;
        }
        let Some(me) = self.current_user.as_deref().filter(|s| !s.is_empty()) else {
            return true;
        };
        let owner = self
            .owner_user_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.runs
                    .last()
                    .and_then(|r| r.session_owner_user_id.as_deref())
                    .filter(|s| !s.is_empty())
            })
            .or_else(|| {
                self.runs
                    .first()
                    .and_then(|r| r.user_id.as_deref())
                    .filter(|s| !s.is_empty())
            });
        owner.is_none_or(|uid| uid == me)
    }
    /// Whether this task is currently owned by a teammate (read-only until the
    /// user explicitly clicks Take Over or Starts a New Task from it).
    pub fn is_teammate_task(&self) -> bool {
        !self.is_owner()
    }
    /// Display name of the current task owner, when known.
    pub fn owner_display_name(&self) -> Option<String> {
        self.owner_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                self.runs
                    .last()
                    .and_then(|r| r.session_owner_name.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            })
            .or_else(|| {
                self.runs
                    .first()
                    .and_then(|r| r.sender_name.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            })
            .or_else(|| {
                self.owner_user_id
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(|uid| uid.chars().take(8).collect())
            })
    }
    /// Task status shown next to the title in the task header bar.
    pub fn task_status(&self) -> CloudTaskStatus {
        if self.runs.is_empty() && !self.submitting {
            return CloudTaskStatus::Draft;
        }
        if let Some(last) = self.runs.last() {
            match last.state.as_str() {
                "waiting_approval" => CloudTaskStatus::WaitingApproval,
                "queued" | "running" | "publishing" => CloudTaskStatus::Running,
                "failed" | "conflict" | "outcome_unknown" => CloudTaskStatus::Failed,
                _ => CloudTaskStatus::Done,
            }
        } else {
            CloudTaskStatus::Running
        }
    }
    /// Whether the currently active run was started by a teammate rather than
    /// the signed-in user.
    pub fn active_run_is_teammate(&self) -> bool {
        let Some(run) = self.runs.last().filter(|r| r.active()) else {
            return false;
        };
        let Some(me) = self.current_user.as_deref().filter(|s| !s.is_empty()) else {
            return false;
        };
        run.user_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .is_some_and(|uid| uid != me)
    }
    /// Display name of the person who owns the currently active run, if any.
    pub fn active_sender_name(&self) -> Option<String> {
        let run = self.runs.last().filter(|r| r.active())?;
        run.sender_name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
    }
}

/// `CloudAgentController`: one tab's conversation. Opening a tab, a new chat
/// or typing sends nothing; dropping it ends its observation only.
pub struct CloudAgentController {
    core: Arc<Core>,
}

impl CloudAgentController {
    /// `key` names this tab's persisted receipts within the target; a
    /// History `session` opens it (`prepare(id, session)`), unless another
    /// tab has it open.
    pub fn new(
        hub: Arc<Hub>,
        key: &str,
        session: Option<Session>,
        wake: Wake,
    ) -> Result<Self, String> {
        Self::new_with_shared(hub, key, session, false, wake)
    }

    /// Like [`CloudAgentController::new`], optionally starting a fresh session
    /// as a project-shared team channel (`shared = true`).
    pub fn new_with_shared(
        hub: Arc<Hub>,
        key: &str,
        session: Option<Session>,
        shared: bool,
        wake: Wake,
    ) -> Result<Self, String> {
        let actor = hub.next_actor.fetch_add(1, Ordering::SeqCst);
        if let Some(session) = &session
            && hub.open_elsewhere(actor).contains(&session.id)
        {
            return Err("This conversation is already open.".into());
        }
        let path = hub.dir.join(format!(
            "{}.json",
            blake3::hash(format!("{}\u{0}{key}", hub.storage).as_bytes()).to_hex()
        ));
        let mut saved: Saved = read_json(&path).unwrap_or_default();
        let seed_title = session
            .as_ref()
            .and_then(|s| s.title.clone())
            .filter(|t| !t.trim().is_empty());
        if let Some(session) = &session {
            let previous_agent = saved
                .agent_id
                .clone()
                .filter(|_| saved.session_id.as_deref() == Some(session.id.as_str()));
            let agent_id = (!session.agent_id.trim().is_empty())
                .then(|| session.agent_id.clone())
                .or(previous_agent);
            let visibility = session.visibility.clone().or_else(|| {
                (saved.session_id.as_deref() == Some(session.id.as_str()))
                    .then(|| saved.visibility.clone())
                    .flatten()
            });
            saved = Saved {
                session_id: Some(session.id.clone()),
                agent_id,
                visibility,
                owner_user_id: session.owner_user_id.clone(),
                owner_name: session.owner_name.clone(),
                pending: None,
            };
        } else if shared && saved.session_id.is_none() {
            saved.visibility = Some("project".into());
        }
        let initial_runs = saved
            .session_id
            .as_deref()
            .map(|sid| super::transcript_cache::load(&hub.dir, &hub.storage, sid))
            .unwrap_or_default();
        if saved
            .agent_id
            .as_deref()
            .is_none_or(|a| a.trim().is_empty())
            && let Some(agent) = initial_runs
                .iter()
                .rev()
                .find(|r| !r.agent_id.trim().is_empty())
                .map(|r| r.agent_id.clone())
        {
            saved.agent_id = Some(agent);
        }
        if saved.visibility.is_none() && initial_runs.iter().any(Run::is_shared) {
            saved.visibility = Some("project".into());
        }
        if let Some(agent) = saved.agent_id.as_deref().filter(|a| !a.trim().is_empty()) {
            hub.remember_agent(agent);
        }
        hub.wakes.lock().unwrap().insert(actor, wake.clone());
        let draft = saved
            .pending
            .as_ref()
            .map(|p| p.prompt.clone())
            .unwrap_or_default();
        let core = Arc::new(Core {
            hub,
            actor,
            path,
            state: Mutex::new(CoreState {
                saved,
                seed_title,
                runs: initial_runs,
                draft,
                loading: true,
                ..Default::default()
            }),
            wake,
            cancel: Cancellation::default(),
        });
        core.save();
        let observer = core.clone();
        std::thread::spawn(move || observer.observe());
        Ok(Self { core })
    }

    fn spawn(&self, f: impl FnOnce(Arc<Core>) + Send + 'static) {
        let core = self.core.clone();
        std::thread::spawn(move || f(core));
    }

    pub fn hub(&self) -> &Arc<Hub> {
        &self.core.hub
    }

    /// `getSnapshot()`, with a send already handed over counted as one.
    pub fn snapshot(&self) -> CloudAgentState {
        let s = self.core.state.lock().unwrap();
        CloudAgentState {
            session_id: s.saved.session_id.clone(),
            agent_id: s.saved.agent_id.clone(),
            visibility: s.saved.visibility.clone(),
            seed_title: s.seed_title.clone(),
            owner_user_id: s.saved.owner_user_id.clone(),
            owner_name: s.saved.owner_name.clone(),
            current_user: self.core.hub.current_user().map(str::to_owned),
            team_machine: self.core.hub.is_team_machine(),
            visibility_updating: s.visibility_updating,
            taken_over_notice: s.taken_over_notice.clone(),
            pending: s.saved.pending.clone(),
            draft: s.draft.clone(),
            runs: s.runs.clone(),
            loading: s.loading,
            submitting: s.submitting || s.sending,
            waking_compute: s.waking_compute,
            resolving: s.resolving.clone(),
            error: s.error.clone(),
            error_status: s.error_status,
            error_code: s.error_code,
            error_request_id: s.error_request_id.clone(),
            reconnecting: s.reconnecting,
        }
    }

    /// Toggles task visibility before the first message is sent (for live
    /// sessions use [`Self::update_visibility`]).
    pub fn set_shared(&self, shared: bool) {
        self.core.patch(|s| {
            if s.saved.session_id.is_none() && s.runs.is_empty() && !s.submitting {
                s.saved.visibility = if shared {
                    Some("project".into())
                } else {
                    Some("private".into())
                };
            }
        });
        self.core.save();
    }

    /// Updates task visibility before or after the first message is sent.
    pub fn update_visibility(&self, shared: bool) {
        self.spawn(move |core| core.update_visibility(shared));
    }

    /// Transfers ownership of a teammate's team-visible task to the current
    /// user so they can continue it directly.
    pub fn takeover_task(&self) {
        self.spawn(|core| core.takeover_task());
    }

    /// `setDraft(draft)`.
    pub fn set_draft(&self, draft: String) {
        self.core.patch(|s| s.draft = draft);
    }

    /// `submit(prompt)`.
    pub fn submit(&self, prompt: String) {
        self.submit_with_attachments(prompt, Vec::new());
    }

    /// Submits `prompt` along with validated inline image attachments to the
    /// Cloud Agent run endpoint.
    pub fn submit_with_attachments(
        &self,
        prompt: String,
        attachments: Vec<crate::workspace::cloud::agent::CloudAttachment>,
    ) {
        // The view reads the state right after handing a prompt over: it
        // must already say so.
        self.core.patch(|s| s.sending = true);
        self.spawn(move |core| core.submit(prompt, attachments, None));
    }

    /// Submits a turn the caller names by `request_id`, the key the Cloud
    /// dedupes it on and its receipt is found by.
    pub fn submit_request(
        &self,
        request_id: String,
        prompt: String,
        attachments: Vec<crate::workspace::cloud::agent::CloudAttachment>,
    ) {
        self.core.patch(|s| s.sending = true);
        self.spawn(move |core| core.submit(prompt, attachments, Some(request_id)));
    }

    pub fn stop(&self) {
        self.spawn(|core| core.stop());
    }

    /// Stops the active run (including a teammate's run) and optionally sends
    /// `prompt` as soon as the stopped run settles.
    pub fn take_over(&self, prompt: Option<String>) {
        if prompt.as_ref().is_some_and(|p| !p.trim().is_empty()) {
            self.core.patch(|s| s.sending = true);
        }
        self.spawn(move |core| core.take_over(prompt));
    }

    /// `approve(call, allow)`.
    pub fn approve(&self, call: String, allow: bool) {
        self.spawn(move |core| core.approve(call, allow));
    }

    /// The status's Retry: the unconfirmed submission again, else a reload.
    pub fn retry(&self) {
        let pending = self.core.state.lock().unwrap().saved.pending.clone();
        match pending {
            Some(pending) => self.submit_with_attachments(pending.prompt, pending.attachments),
            None => self.spawn(|core| core.load()),
        }
    }

    /// `canClose`: an unconfirmed submission keeps its tab.
    pub fn can_release(&self) -> bool {
        let s = self.core.state.lock().unwrap();
        s.saved.pending.is_none() && !s.submitting && !s.sending
    }
}

impl Drop for CloudAgentController {
    /// Closing the view ends its subscription; the run stays the server's.
    fn drop(&mut self) {
        self.core.persist_transcript_cache();
        self.core.cancel.cancel();
        self.core.hub.wakes.lock().unwrap().remove(&self.core.actor);
        self.core.hub.open.lock().unwrap().remove(&self.core.actor);
    }
}

#[cfg(test)]
#[path = "controller/tests.rs"]
mod integration_tests;
