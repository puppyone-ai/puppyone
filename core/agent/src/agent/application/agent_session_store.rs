//! `application/agent-session-store.mjs`: Main-owned application-session
//! identity, window ownership and retirement.
use super::agent_input_policy::{normalize_required_id, require_sender_id};
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::domain::agent_session_actor::SessionActor;
use crate::agent::domain::agent_session_model::SessionRef;
use crate::agent::host::session_status::{
    HostSessionState, SessionStatusObservation, derive_session_state,
};
use crate::agent::runtime::sender::Sender;
use crate::clock;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use tokio::task::spawn_local;

/// `projectSessionError(code, message, retryable)`.
pub fn project_session_error(code: &str, message: &str, retryable: bool) -> AgentError {
    AgentError::coded(code, message).with_retryable(retryable)
}

struct OwnerCleanup {
    sender: Sender,
    listener: u64,
    session_ids: Vec<String>,
}

struct StatusBinding {
    actor: SessionActor,
    listener: u64,
    last_revision: u64,
    emitted_active: bool,
}

type StatusListener = Rc<dyn Fn(SessionStatusObservation)>;

#[derive(Default)]
struct StoreState {
    sessions: Vec<(String, SessionRef)>,
    owner_cleanups: HashMap<u64, OwnerCleanup>,
    closed_instances: Vec<(String, (String, String))>,
    /// Registered remote-proxy guest windows and the canonical shared folder
    /// roots (never `$HOME`) they may access as guests.
    remote_guests: HashMap<u64, HashSet<PathBuf>>,
    status_listeners: Vec<StatusListener>,
    status_bindings: HashMap<String, StatusBinding>,
}

fn canonical_non_home_root(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = Path::new(trimmed);
    let canonical =
        crate::platform::paths::canonical_user_path(path).unwrap_or_else(|_| path.to_path_buf());
    let home = crate::platform::paths::home_dir();
    if !home.as_os_str().is_empty() {
        let home_canonical =
            crate::platform::paths::canonical_user_path(&home).unwrap_or_else(|_| home.clone());
        if path == home || canonical == home_canonical {
            return None;
        }
    }
    Some(canonical)
}

type OwnerDestroyed = Rc<RefCell<Option<Rc<dyn Fn(u64)>>>>;

#[derive(Clone)]
pub struct AgentSessionStore {
    state: Rc<RefCell<StoreState>>,
    on_owner_destroyed: OwnerDestroyed,
}

impl AgentSessionStore {
    pub fn new() -> Self {
        Self {
            state: Rc::default(),
            on_owner_destroyed: Rc::default(),
        }
    }

    /// The `onOwnerDestroyed` callback (wired after the lifecycle exists).
    pub fn set_on_owner_destroyed(&self, callback: Rc<dyn Fn(u64)>) {
        *self.on_owner_destroyed.borrow_mut() = Some(callback);
    }

    pub fn add(&self, session: &SessionRef) -> AgentResult<()> {
        let id = session.id();
        if self
            .state
            .borrow()
            .sessions
            .iter()
            .any(|(key, _)| *key == id)
        {
            return Err(AgentError::new(format!("Duplicate Agent session: {id}")));
        }
        self.state.borrow_mut().sessions.push((id, session.clone()));
        self.attach_owner(session);
        self.bind_status_observer(session);
        Ok(())
    }

    /// `store.adoptIdentity(session, id)`.
    pub fn adopt_identity(&self, session: &SessionRef, id: &str) -> AgentResult<()> {
        if session.id() == id {
            return Ok(());
        }
        if !self.is_current(session) || session.sequence() > 0 || self.get(id).is_some() {
            return Err(AgentError::new(
                "Native conversation is already owned by another Agent session.",
            ));
        }
        self.remove(session);
        session.state_mut().id = id.to_string();
        self.add(session)
    }

    pub fn get(&self, id: &str) -> Option<SessionRef> {
        self.state
            .borrow()
            .sessions
            .iter()
            .find(|(key, _)| key == id)
            .map(|(_, s)| s.clone())
    }

    /// `store.isCurrent(session)`.
    pub fn is_current(&self, session: &SessionRef) -> bool {
        self.get(&session.id())
            .is_some_and(|current| Rc::ptr_eq(&current, session))
    }

    pub fn values(&self) -> Vec<SessionRef> {
        self.state
            .borrow()
            .sessions
            .iter()
            .map(|(_, s)| s.clone())
            .collect()
    }

    pub fn remove(&self, session: &SessionRef) -> bool {
        if !self.is_current(session) {
            return false;
        }
        let id = session.id();
        self.state
            .borrow_mut()
            .sessions
            .retain(|(key, _)| *key != id);
        self.detach_owner(session);
        self.unbind_status_observer(session);
        true
    }

    /// Registers a read-only observer invoked whenever any live session's
    /// coarse status changes or the session is closed.
    pub fn on_status_change(&self, listener: StatusListener) {
        self.state.borrow_mut().status_listeners.push(listener);
    }

    /// Returns a point-in-time snapshot of all non-draft live sessions across
    /// every window (including the remote proxy virtual window).
    pub fn snapshot_statuses(&self) -> Vec<SessionStatusObservation> {
        let now = clock::now_iso();
        let sessions = self.values();
        let mut out = Vec::new();
        for session in sessions {
            let control = session.actor.control();
            let seq = session.sequence();
            let terminal = session.terminal_state();
            if let Some(state) = derive_session_state(&control, Some(terminal.as_str()), seq) {
                let rev = control["revision"].as_i64().unwrap_or(0).max(0) as u64;
                let rev = if rev == 0 && seq > 0 { 1 } else { rev };
                let occurred_at = {
                    let updated = session.updated_at();
                    if updated.is_empty() {
                        now.clone()
                    } else {
                        updated
                    }
                };
                out.push(SessionStatusObservation {
                    session_id: session.id(),
                    workspace_root: session.workspace_root(),
                    owner_window_id: session.owner_id,
                    state,
                    revision: rev,
                    occurred_at,
                });
            }
        }
        out
    }

    fn emit_status_observation(state: &Rc<RefCell<StoreState>>, obs: SessionStatusObservation) {
        let listeners: Vec<StatusListener> = state.borrow().status_listeners.clone();
        for listener in listeners {
            listener(obs.clone());
        }
    }

    fn bind_status_observer(&self, session: &SessionRef) {
        let id = session.id();
        let control = session.actor.control();
        let initial_rev = control["revision"].as_i64().unwrap_or(0).max(0) as u64;
        let initial_terminal = session.terminal_state();
        let initial_state = derive_session_state(
            &control,
            Some(initial_terminal.as_str()),
            session.sequence(),
        );
        let initial_rev = if initial_state.is_some() && initial_rev == 0 {
            1
        } else {
            initial_rev
        };
        let state_weak = Rc::downgrade(&self.state);
        let session_weak: Weak<_> = Rc::downgrade(session);
        let listener = session.actor.subscribe(move |commit| {
            let (Some(state), Some(session)) = (state_weak.upgrade(), session_weak.upgrade())
            else {
                return;
            };
            let terminal = session.terminal_state();
            let Some(derived) =
                derive_session_state(&commit.control, Some(terminal.as_str()), commit.sequence)
            else {
                return;
            };
            let sid = session.id();
            let rev = commit.revision.max(0) as u64;
            {
                let mut guard = state.borrow_mut();
                if let Some(binding) = guard.status_bindings.get_mut(&sid) {
                    binding.last_revision = binding.last_revision.max(rev);
                    binding.emitted_active = true;
                }
            }
            let occurred_at = commit
                .emitted_at
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(clock::now_iso);
            Self::emit_status_observation(
                &state,
                SessionStatusObservation {
                    session_id: sid,
                    workspace_root: session.workspace_root(),
                    owner_window_id: session.owner_id,
                    state: derived,
                    revision: rev,
                    occurred_at,
                },
            );
        });
        {
            let mut guard = self.state.borrow_mut();
            if let Some(prev) = guard.status_bindings.remove(&id) {
                prev.actor.unsubscribe(prev.listener);
            }
            guard.status_bindings.insert(
                id.clone(),
                StatusBinding {
                    actor: session.actor.clone(),
                    listener,
                    last_revision: initial_rev,
                    emitted_active: initial_state.is_some(),
                },
            );
        }
        if let Some(state) = initial_state {
            let occurred_at = {
                let updated = session.updated_at();
                if updated.is_empty() {
                    clock::now_iso()
                } else {
                    updated
                }
            };
            Self::emit_status_observation(
                &self.state,
                SessionStatusObservation {
                    session_id: id,
                    workspace_root: session.workspace_root(),
                    owner_window_id: session.owner_id,
                    state,
                    revision: initial_rev,
                    occurred_at,
                },
            );
        }
    }

    fn unbind_status_observer(&self, session: &SessionRef) {
        let id = session.id();
        let removed = self.state.borrow_mut().status_bindings.remove(&id);
        let Some(binding) = removed else {
            return;
        };
        binding.actor.unsubscribe(binding.listener);
        if binding.emitted_active {
            Self::emit_status_observation(
                &self.state,
                SessionStatusObservation {
                    session_id: id,
                    workspace_root: session.workspace_root(),
                    owner_window_id: session.owner_id,
                    state: HostSessionState::Closed,
                    revision: binding.last_revision.saturating_add(1),
                    occurred_at: clock::now_iso(),
                },
            );
        }
    }

    /// Registers (or updates) a remote proxy guest window with its allowed
    /// canonical shared-with-agent folder roots. `$HOME` is always rejected.
    pub fn register_remote_guest(
        &self,
        window_id: u64,
        allowed_roots: impl IntoIterator<Item = String>,
    ) {
        let roots: HashSet<PathBuf> = allowed_roots
            .into_iter()
            .filter_map(|root| canonical_non_home_root(&root))
            .collect();
        self.state
            .borrow_mut()
            .remote_guests
            .insert(window_id, roots);
    }

    /// Removes a remote proxy guest registration.
    pub fn unregister_remote_guest(&self, window_id: u64) {
        self.state.borrow_mut().remote_guests.remove(&window_id);
    }

    /// Returns `true` when `window_id` is registered as a remote proxy guest.
    pub fn is_remote_guest(&self, window_id: u64) -> bool {
        self.state.borrow().remote_guests.contains_key(&window_id)
    }

    /// Owner + Guest access policy (Phase 1):
    /// 1. Owner always has access.
    /// 2. Registered remote proxy guest window has guest access ONLY to
    ///    sessions whose `workspace_root` lies inside its shared folder roots
    ///    (never `$HOME`).
    /// 3. Ordinary local UI windows have symmetric guest access to sessions
    ///    owned by a registered remote proxy window (e.g. a session created or
    ///    resumed from another computer).
    /// 4. Two ordinary UI windows remain strictly isolated from each other.
    pub fn can_access(&self, sender_id: u64, session: &SessionRef) -> bool {
        if session.owner_id == sender_id {
            return true;
        }
        let state = self.state.borrow();
        if let Some(allowed_roots) = state.remote_guests.get(&sender_id) {
            let Some(session_root) = canonical_non_home_root(&session.workspace_root()) else {
                return false;
            };
            return allowed_roots
                .iter()
                .any(|allowed| session_root == *allowed || session_root.starts_with(allowed));
        }
        state.remote_guests.contains_key(&session.owner_id)
    }

    /// `store.requireOwned(sender, id)`: strict owner-only check (used for
    /// destructive / owner-only commands such as fork, archive, delete,
    /// compact, steer, and owner close).
    pub fn require_owned(&self, sender: &Sender, id: Option<&Value>) -> AgentResult<SessionRef> {
        let normalized = normalize_required_id(id, "Agent session id")?;
        let Some(session) = self.get(&normalized) else {
            return Err(project_session_error(
                "SESSION_NOT_FOUND",
                "Agent session was not found or has already closed.",
                false,
            ));
        };
        if session.owner_id != require_sender_id(sender)? {
            return Err(project_session_error(
                "SESSION_UNAUTHORIZED",
                "Agent session is owned by another window.",
                false,
            ));
        }
        Ok(session)
    }

    /// Owner or authorized Guest access check (snapshot, subscribe/feed,
    /// start_turn, resolve_approval, resolve_question, interrupt_turn, replay).
    pub fn require_accessible(
        &self,
        sender: &Sender,
        id: Option<&Value>,
    ) -> AgentResult<SessionRef> {
        let normalized = normalize_required_id(id, "Agent session id")?;
        let Some(session) = self.get(&normalized) else {
            return Err(project_session_error(
                "SESSION_NOT_FOUND",
                "Agent session was not found or has already closed.",
                false,
            ));
        };
        if !self.can_access(require_sender_id(sender)?, &session) {
            return Err(project_session_error(
                "SESSION_UNAUTHORIZED",
                "Agent session is owned by another window.",
                false,
            ));
        }
        Ok(session)
    }

    /// `store.assertInstance(sender, request, workspaceRoot, { allowClosed })`.
    pub fn assert_instance(
        &self,
        sender: &Sender,
        request: &Value,
        workspace_root: Option<&str>,
        allow_closed: bool,
    ) -> AgentResult<Option<SessionRef>> {
        if allow_closed && self.was_closed(sender, request, workspace_root) {
            return Ok(None);
        }
        let session = self.require_accessible(sender, request.get("sessionId"))?;
        let instance = request["instanceId"].as_str().filter(|i| !i.is_empty());
        if instance != Some(session.instance_id.as_str()) {
            return Err(project_session_error(
                "SESSION_STALE",
                "This running conversation instance has ended.",
                false,
            ));
        }
        if Some(session.workspace_root().as_str()) != workspace_root {
            return Err(project_session_error(
                "SESSION_UNAUTHORIZED",
                "The conversation belongs to another project.",
                false,
            ));
        }
        Ok(Some(session))
    }

    /// `store.rememberClosed(session)`.
    pub fn remember_closed(&self, session: &SessionRef) {
        let key = format!("{}:{}", session.owner_id, session.instance_id);
        let mut state = self.state.borrow_mut();
        state.closed_instances.retain(|(k, _)| *k != key);
        state
            .closed_instances
            .push((key, (session.id(), session.workspace_root())));
        let excess = state.closed_instances.len().saturating_sub(512);
        state.closed_instances.drain(..excess);
    }

    /// `store.wasClosed(sender, request, workspaceRoot)`.
    pub fn was_closed(
        &self,
        sender: &Sender,
        request: &Value,
        workspace_root: Option<&str>,
    ) -> bool {
        let Some(instance) = request["instanceId"].as_str().filter(|i| !i.is_empty()) else {
            return false;
        };
        let key = format!("{}:{instance}", sender.id());
        self.state
            .borrow()
            .closed_instances
            .iter()
            .find(|(k, _)| *k == key)
            .is_some_and(|(_, (id, root))| {
                request["sessionId"] == id.as_str() && Some(root.as_str()) == workspace_root
            })
    }

    fn by_recency(mut sessions: Vec<SessionRef>) -> Vec<SessionRef> {
        sessions.sort_by_key(|s| std::cmp::Reverse(s.updated_at()));
        sessions
    }

    /// `store.findOwned(ownerId, workspaceRoot, { runtimeId, leaseOwner, connectedOnly })`.
    pub fn find_owned(
        &self,
        owner_id: u64,
        workspace_root: &str,
        runtime_id: Option<&str>,
        lease_owner: Option<&str>,
        connected_only: bool,
    ) -> Option<SessionRef> {
        Self::by_recency(
            self.values()
                .into_iter()
                .filter(|s| {
                    s.owner_id == owner_id
                        && s.workspace_root() == workspace_root
                        && runtime_id.is_none_or(|rt| s.runtime_id() == rt)
                        && lease_owner.is_none_or(|lo| s.lease_owner().as_deref() == Some(lo))
                        && (!connected_only || !s.provider_exited())
                })
                .collect(),
        )
        .into_iter()
        .next()
    }

    /// `store.takeRetired(ownerId, workspaceRoot, requestedSessionId, runtimeId, leaseOwner)`.
    pub fn take_retired(
        &self,
        owner_id: u64,
        workspace_root: &str,
        requested: Option<&str>,
        runtime_id: Option<&str>,
        lease_owner: Option<&str>,
    ) -> Option<SessionRef> {
        let retired = Self::by_recency(
            self.values()
                .into_iter()
                .filter(|s| {
                    s.owner_id == owner_id
                        && s.workspace_root() == workspace_root
                        && s.provider_exited()
                        && s.provider_session_id().is_some()
                        && requested.is_none_or(|id| s.id() == id)
                        && runtime_id.is_none_or(|rt| s.runtime_id() == rt)
                        && (requested.is_some()
                            || lease_owner
                                .is_none_or(|lo| s.lease_owner().as_deref() == Some(lo)))
                })
                .collect(),
        )
        .into_iter()
        .next()?;
        if let Some(timer) = retired.state_mut().persist_timer.take() {
            timer.abort();
        }
        if let Some(timer) = retired.state_mut().record_flush_timer.take() {
            timer.abort();
        }
        self.remove(&retired);
        Some(retired)
    }

    /// `store.discardRetired(ownerId, workspaceRoot, runtimeId, leaseOwner)`.
    /// When `runtime_id` or `lease_owner` is `Some`, only retired sessions
    /// belonging to that runtime/tab are discarded so creating a session on one
    /// tab never discards retired sessions of another tab or runtime sharing
    /// the same workspace root.
    pub fn discard_retired(
        &self,
        owner_id: u64,
        workspace_root: &str,
        runtime_id: Option<&str>,
        lease_owner: Option<&str>,
    ) {
        for session in self.values() {
            if session.owner_id != owner_id
                || session.workspace_root() != workspace_root
                || !session.provider_exited()
                || runtime_id.is_some_and(|rt| session.runtime_id() != rt)
                || lease_owner.is_some_and(|lo| session.lease_owner().as_deref() != Some(lo))
            {
                continue;
            }
            if let Some(timer) = session.state_mut().persist_timer.take() {
                timer.abort();
            }
            if let Some(timer) = session.state_mut().record_flush_timer.take() {
                timer.abort();
            }
            self.remove(&session);
        }
    }

    /// `store.activeCount()`.
    #[cfg(test)]
    pub fn active_count(&self) -> usize {
        self.values()
            .iter()
            .filter(|s| !s.provider_exited())
            .count()
    }

    /// `store.size`.
    #[cfg(test)]
    pub fn size(&self) -> usize {
        self.state.borrow().sessions.len()
    }

    fn attach_owner(&self, session: &SessionRef) {
        let owner = session.owner_id;
        let id = session.id();
        if let Some(cleanup) = self.state.borrow_mut().owner_cleanups.get_mut(&owner) {
            cleanup.session_ids.push(id);
            return;
        }
        let state = self.state.clone();
        let callback = self.on_owner_destroyed.clone();
        let listener = session.sender.once_destroyed(move || {
            state.borrow_mut().owner_cleanups.remove(&owner);
            let callback = callback.borrow().clone();
            if let Some(callback) = callback {
                spawn_local(async move { callback(owner) });
            }
        });
        self.state.borrow_mut().owner_cleanups.insert(
            owner,
            OwnerCleanup {
                sender: session.sender.clone(),
                listener,
                session_ids: vec![id],
            },
        );
    }

    fn detach_owner(&self, session: &SessionRef) {
        let owner = session.owner_id;
        let id = session.id();
        let mut state = self.state.borrow_mut();
        let Some(cleanup) = state.owner_cleanups.get_mut(&owner) else {
            return;
        };
        cleanup.session_ids.retain(|s| *s != id);
        if !cleanup.session_ids.is_empty() {
            return;
        }
        let cleanup = state.owner_cleanups.remove(&owner).expect("owner cleanup");
        cleanup.sender.remove_destroyed_listener(cleanup.listener);
    }
}

impl Default for AgentSessionStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::agent::application::tests::harness::{create_sender, run};
    use crate::agent::domain::agent_session_model::{
        SessionRecordInput, create_agent_session_record,
    };
    use core::prelude::v1::test;
    use serde_json::json;

    #[test]
    fn missing_retired_lookup_preserves_the_exact_allocation_until_it_is_taken() {
        run(async {
            let (sender, _) = create_sender(8);
            let retained = create_agent_session_record(SessionRecordInput {
                id: "retained".into(),
                owner_id: 8,
                sender,
                workspace_root: "/workspace".into(),
                runtime_id: "codex".into(),
                runtime: None,
                model: None,
                effort: None,
                mode: None,
                events: vec![],
                sequence: 0,
                created_at: None,
                title: None,
                terminal_state: None,
            })
            .unwrap();
            retained.state_mut().provider_session_id = Some("native-retained".into());
            retained
                .actor
                .dispatch(json!({"type": "adapter.attached"}))
                .unwrap();
            let generation = retained.actor.control()["adapterGeneration"].clone();
            retained.actor.dispatch(json!({"type": "adapter.exited", "adapterGeneration": generation, "reason": "connection-lost"})).unwrap();
            assert!(retained.provider_exited());
            let store = AgentSessionStore::new();
            store.add(&retained).unwrap();
            for (owner, root, requested, runtime) in [
                (8, "/workspace", Some("missing"), None),
                (9, "/workspace", None, None),
                (8, "/other", None, None),
                (8, "/workspace", None, Some("claude")),
            ] {
                assert!(store.take_retired(owner, root, requested, runtime, None).is_none());
                assert_eq!(store.size(), 1);
            }
            let taken = store
                .take_retired(8, "/workspace", None, Some("codex"), None)
                .unwrap();
            assert!(Rc::ptr_eq(&taken, &retained));
            assert_eq!(store.size(), 0);
            assert_eq!(taken.sender.destroyed_listener_count(), 0);
            assert!(store.take_retired(8, "/workspace", None, None, None).is_none());
        });
    }
}
