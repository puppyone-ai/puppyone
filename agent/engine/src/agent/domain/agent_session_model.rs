//! `domain/agent-session-model.mjs`: the Main-owned session record. Its
//! execution facts are read from the SessionActor; everything else is the
//! application's mutable bookkeeping for one live conversation.
use super::agent_control_view::project_agent_control_view;
use super::agent_event_workspace_paths::normalize_agent_event_workspace_paths;
use super::agent_session_actor::{ActorOptions, SessionActor};
use super::agent_session_control::is_agent_idle_disconnect;
use super::session_title::{TitleSource, is_low_signal_prompt};
use crate::agent::contract::dto::{
    AgentEvent, AgentProjection, Capabilities, Mode, Model, RuntimeDescriptor, SessionControl,
    SessionCursor,
};
use crate::agent::contract::event_schema::sanitize_agent_event_envelope;
use crate::agent::contract::js::{self, Obj};
use crate::agent::contract::runtime_schema::{
    normalize_capability_snapshot, sanitize_agent_runtime_descriptor,
};
use crate::agent::contract::types::AgentEventView;
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::domain::agent_events::is_agent_event_envelope;
use crate::agent::runtime::agent_runtime_port::{
    AdapterEventMessage, AgentRuntimeAdapter, ProviderSessionRecord,
};
use crate::agent::runtime::sender::Sender;
use crate::agent::runtime::tasks::SharedTask;
use crate::clock;
use serde_json::Value;
use std::cell::{Ref, RefCell, RefMut};
use std::rc::Rc;
use tokio::task::JoinHandle;

const MAX_REPLAY_EVENTS: usize = 1_000;

/// A timeout may mean the store committed this batch but lost the reply.
#[derive(Clone, Debug)]
pub struct RecordBatch {
    pub events: Vec<Value>,
    pub meta: Value,
    pub updated_at: String,
}

/// One reference claim: leased tokens and private paths to scrub.
#[derive(Clone, Debug, Default)]
pub struct ReferenceClaim {
    /// The staging principal may differ from the session's original owner.
    pub tokens: Vec<(u64, String)>,
    pub paths: Vec<(String, String)>,
}

/// The mutable fields of a session record.
pub struct SessionState {
    pub id: String,
    pub workspace_root: String,
    pub runtime_id: String,
    pub runtime: Value,
    pub provider_session_id: Option<String>,
    pub adapter: Option<Rc<dyn AgentRuntimeAdapter>>,
    /// `referenceClaims` (insertion-ordered).
    pub reference_claims: Vec<(String, ReferenceClaim)>,
    /// `privateReferencePaths`: private path → display name.
    pub private_reference_paths: Vec<(String, String)>,
    pub active_reference_tokens: Vec<(u64, String)>,
    pub account: Value,
    pub providers: Vec<Value>,
    pub models: Vec<Value>,
    pub modes: Vec<Value>,
    pub commands: Vec<Value>,
    pub capabilities: Option<Value>,
    pub selected_model: Option<String>,
    pub selected_effort: Option<String>,
    pub selected_mode: Option<String>,
    pub title: String,
    pub title_source: TitleSource,
    pub title_needs_refinement: bool,
    pub title_summary_in_flight: bool,
    pub title_summary_attempts: u8,
    pub created_at: String,
    pub updated_at: String,
    pub persist_timer: Option<JoinHandle<()>>,
    pub interrupt_fallback_timer: Option<JoinHandle<()>>,
    pub closing: bool,
    pub closed: bool,
    pub lifecycle_event_seen: bool,
    pub source_scope_id: Option<String>,
    pub history_coverage: Option<String>,
    pub model_binding_revision: Option<String>,
    pub native_persistence_confirmed: bool,
    pub bootstrap_events: Option<Vec<AdapterEventMessage>>,
    pub bootstrap_error: Option<AgentError>,
    pub close_promise: Option<SharedTask<AgentResult<()>>>,
    /// Optional exclusive tab/controller lease owner (`itemId` / `controllerId`)
    /// so multiple concurrent tabs of the same runtime in one workspace never
    /// hijack each other's live or retired session.
    pub lease_owner: Option<String>,
    /// Pre-turn bounded snapshot of workspace visual/document artifacts used for
    /// provider-agnostic Turn FS-Diff artifact discovery on turn completion
    /// (walked off-thread with a bounded wait at turn completion).
    pub active_turn_artifact_snapshot:
        Option<crate::agent::application::artifact_discovery::PendingArtifactSnapshot>,
    /// `true` when this session was initiated remotely and its native CLI
    /// process runs inside `exec::FolderSandbox`. Remote guests may submit new
    /// turns ONLY to sandboxed sessions; unsandboxed local sessions allow
    /// remote viewing, approval, question answers, and stopping only.
    pub sandboxed: bool,
    /// `true` when this conversation is recorded in `chats.sqlite` (new
    /// conversations and conversations reopened from `chats.sqlite`). Legacy
    /// conversations from `conversations.json` keep this `false` so continuing
    /// them preserves legacy behavior without writing to the new database.
    pub record_backed: bool,
    /// Ensures a non-blocking "chat records unavailable" warning is emitted at
    /// most once per session.
    pub record_warning_emitted: bool,
    /// `true` once this conversation's `sessions` row exists in `chats.sqlite`.
    /// The row is written at the first prompt, so a tab that never gets one
    /// leaves nothing behind.
    pub record_row_written: bool,
    /// The row metadata last written to `chats.sqlite`; a flush rewrites the
    /// row whenever the live metadata (title, routing, sandbox…) differs.
    pub record_written_meta: Option<Value>,
    /// Flushes of one session run one after another: the first writes the
    /// row and then appends, and a later flush (on close, say) must not run
    /// in between and find "no row yet".
    pub record_flush_gate: Rc<tokio::sync::Mutex<()>>,
    /// Next 1-based contiguous record `sequence` to assign in `chats.sqlite`.
    pub record_next_sequence: i64,
    /// Unflushed canonical events (with streaming deltas coalesced) waiting
    /// for item completion, turn completion, or periodic flush.
    pub record_pending_events: Vec<Value>,
    pub record_in_flight: Option<RecordBatch>,
    /// Periodic flush timer for coalesced streaming deltas.
    pub record_flush_timer: Option<JoinHandle<()>>,
}

/// `session`: shared by every coordinator; identity is the allocation
/// (`sessionStore.isCurrent(session)` compares objects).
pub struct AgentSession {
    pub actor: SessionActor,
    pub instance_id: String,
    pub owner_id: u64,
    pub sender: Sender,
    state: RefCell<SessionState>,
    // Private to this adapter generation. Never serialized into a Chat or the provider request.
    pub(crate) computer_cli:
        RefCell<Option<po_platform::platform::computer_context::ChatSession>>,
}

pub type SessionRef = Rc<AgentSession>;

/// `createAgentSessionRecord(input)`.
pub struct SessionRecordInput {
    pub id: String,
    pub owner_id: u64,
    pub sender: Sender,
    pub workspace_root: String,
    pub runtime_id: String,
    pub runtime: Option<Value>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
    pub events: Vec<Value>,
    pub sequence: i64,
    pub created_at: Option<String>,
    pub title: Option<String>,
    pub terminal_state: Option<String>,
}

/// `createAgentSessionRecord(input)`.
pub fn create_agent_session_record(input: SessionRecordInput) -> AgentResult<SessionRef> {
    let restored: Vec<Value> = {
        let valid: Vec<&Value> = input
            .events
            .iter()
            .filter(|e| is_agent_event_envelope(e))
            .collect();
        valid[valid.len().saturating_sub(MAX_REPLAY_EVENTS)..]
            .iter()
            .map(|event| {
                sanitize_agent_event_envelope(event).map(|sanitized| {
                    normalize_agent_event_workspace_paths(&sanitized, &input.workspace_root)
                })
            })
            .collect::<Result<_, _>>()?
    };
    let highest = restored.iter().map(|e| e.sequence()).max().unwrap_or(0);
    let actor = SessionActor::new(ActorOptions {
        events: restored,
        sequence: normalize_sequence(input.sequence).max(highest),
        terminal_state: Some(input.terminal_state.unwrap_or_else(|| "idle".into())),
        clock: None,
    })?;
    let runtime = input.runtime.unwrap_or_else(|| {
        Obj::new()
            .set("id", input.runtime_id.as_str())
            .set("displayName", input.runtime_id.as_str())
            .build()
    });
    let display_name = runtime["displayName"]
        .as_str()
        .filter(|n| !n.is_empty())
        .unwrap_or("Agent")
        .to_string();
    let title = input
        .title
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| format!("{display_name} session"));
    let title_source = TitleSource::from_persisted(None, &title, &display_name);
    let title_needs_refinement = title_source == TitleSource::Placeholder
        || (title_source == TitleSource::ProvisionalPrompt && is_low_signal_prompt(&title));
    let now = clock::now_iso();
    Ok(Rc::new(AgentSession {
        computer_cli: RefCell::new(None),
        actor,
        instance_id: uuid::Uuid::new_v4().to_string(),
        owner_id: input.owner_id,
        sender: input.sender,
        state: RefCell::new(SessionState {
            id: input.id,
            workspace_root: input.workspace_root,
            runtime_id: input.runtime_id,
            runtime,
            provider_session_id: None,
            adapter: None,
            reference_claims: Vec::new(),
            private_reference_paths: Vec::new(),
            active_reference_tokens: Vec::new(),
            account: Value::Null,
            providers: Vec::new(),
            models: Vec::new(),
            modes: Vec::new(),
            commands: Vec::new(),
            capabilities: None,
            selected_model: input.model,
            selected_effort: input.effort,
            selected_mode: input.mode,
            title,
            title_source,
            title_needs_refinement,
            title_summary_in_flight: false,
            title_summary_attempts: 0,
            created_at: input
                .created_at
                .filter(|c| !c.is_empty())
                .unwrap_or_else(|| now.clone()),
            updated_at: now,
            persist_timer: None,
            interrupt_fallback_timer: None,
            closing: false,
            closed: false,
            lifecycle_event_seen: false,
            source_scope_id: None,
            history_coverage: None,
            model_binding_revision: None,
            native_persistence_confirmed: false,
            bootstrap_events: None,
            bootstrap_error: None,
            close_promise: None,
            lease_owner: None,
            active_turn_artifact_snapshot: None,
            sandboxed: false,
            record_backed: false,
            record_warning_emitted: false,
            record_row_written: false,
            record_written_meta: None,
            record_flush_gate: Rc::default(),
            record_next_sequence: 1,
            record_pending_events: Vec::new(),
            record_in_flight: None,
            record_flush_timer: None,
        }),
    }))
}

pub use crate::agent::contract::display_state::{
    is_placeholder_session_title, session_title_from_prompt,
};

impl AgentSession {
    pub fn state(&self) -> Ref<'_, SessionState> {
        self.state.borrow()
    }
    pub fn state_mut(&self) -> RefMut<'_, SessionState> {
        self.state.borrow_mut()
    }
    pub fn id(&self) -> String {
        self.state().id.clone()
    }
    pub fn workspace_root(&self) -> String {
        self.state().workspace_root.clone()
    }
    pub fn runtime_id(&self) -> String {
        self.state().runtime_id.clone()
    }
    pub fn lease_owner(&self) -> Option<String> {
        self.state().lease_owner.clone()
    }
    pub fn is_sandboxed(&self) -> bool {
        self.state().sandboxed
    }
    pub fn set_lease_owner(&self, lease_owner: Option<String>) {
        self.state_mut().lease_owner = lease_owner;
    }
    pub fn provider_session_id(&self) -> Option<String> {
        self.state().provider_session_id.clone()
    }
    pub fn adapter(&self) -> Option<Rc<dyn AgentRuntimeAdapter>> {
        self.state().adapter.clone()
    }
    pub fn closing(&self) -> bool {
        self.state().closing
    }
    pub fn capabilities(&self) -> Option<Value> {
        self.state().capabilities.clone()
    }
    /// `session.capabilities?.[flag] === true`.
    pub fn capability(&self, flag: &str) -> bool {
        self.state()
            .capabilities
            .as_ref()
            .is_some_and(|c| c[flag] == true)
    }
    pub fn runtime_display_name(&self) -> String {
        self.state().runtime["displayName"]
            .as_str()
            .filter(|n| !n.is_empty())
            .unwrap_or("Agent runtime")
            .to_string()
    }

    fn control(&self) -> Value {
        self.actor.control()
    }
    /// Typed [`SessionControl`] view owned by this session's actor.
    pub fn typed_control(&self) -> SessionControl {
        self.actor.typed_control()
    }
    /// Typed [`SessionCursor`] of this session's actor.
    pub fn typed_cursor(&self) -> SessionCursor {
        self.actor.typed_cursor()
    }
    /// Typed [`AgentProjection`] of this session's display.
    pub fn typed_projection(&self) -> AgentProjection {
        self.actor.typed_projection()
    }
    /// `session.activeTurnId`.
    pub fn active_turn_id(&self) -> Option<String> {
        self.actor.typed_control().execution.active_turn_id
    }
    /// `session.activeTurnStartedAtMs`.
    pub fn active_turn_started_at_ms(&self) -> Option<i64> {
        self.actor.typed_control().execution.started_at_ms
    }
    /// `session.lastStartedTurnId`.
    pub fn last_started_turn_id(&self) -> Option<String> {
        self.active_turn_id()
    }
    /// `session.pendingPrompt`.
    pub fn pending_prompt(&self) -> Option<String> {
        self.actor.read(|a| {
            a.control()["pendingSubmission"]["prompt"]
                .as_str()
                .map(str::to_string)
        })
    }
    /// `session.pendingPromptMentions`.
    pub fn pending_prompt_mentions(&self) -> Value {
        self.actor.read(|a| {
            a.control()["pendingSubmission"]
                .get("promptMentions")
                .cloned()
                .unwrap_or_else(|| Value::Array(Vec::new()))
        })
    }
    /// `session.pendingReferenceDisplays`.
    pub fn pending_reference_displays(&self) -> Value {
        self.actor.read(|a| {
            a.control()["pendingSubmission"]
                .get("referenceDisplays")
                .cloned()
                .unwrap_or_else(|| Value::Array(Vec::new()))
        })
    }
    /// `session.turnStarting`.
    pub fn turn_starting(&self) -> bool {
        self.actor.typed_control().execution.status == "starting"
    }
    /// `session.interruptingTurnId`.
    pub fn interrupting_turn_id(&self) -> Option<String> {
        self.actor
            .typed_control()
            .commands
            .into_iter()
            .find(|c| c.kind == "interrupt" && c.status == "dispatching")
            .and_then(|c| c.target_turn_id)
    }
    /// `session.pendingApprovals.get(requestId)`.
    pub fn pending_approval(&self, request_id: &str) -> Option<Value> {
        self.blocker("approvals", request_id)
    }
    /// `session.pendingQuestions.get(requestId)`.
    pub fn pending_question(&self, request_id: &str) -> Option<Value> {
        self.blocker("questions", request_id)
    }
    /// `session.pendingApprovals.values()` / `pendingQuestions.values()`.
    pub fn pending_blockers(&self, key: &str) -> Vec<Value> {
        self.actor.read(|a| {
            a.control()["interaction"][key]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
    }
    fn blocker(&self, key: &str, request_id: &str) -> Option<Value> {
        self.pending_blockers(key)
            .into_iter()
            .find(|entry| entry["requestId"] == request_id)
    }
    /// `session.sequence`.
    pub fn sequence(&self) -> i64 {
        self.actor.sequence()
    }
    /// `session.events`.
    pub fn events(&self) -> Vec<Value> {
        self.actor.events()
    }
    /// Typed canonical events retained by this session's actor.
    pub fn typed_events(&self) -> Vec<AgentEvent> {
        self.actor.typed_events()
    }
    /// Typed runtime descriptor view of `session.runtime`.
    pub fn typed_runtime(&self) -> RuntimeDescriptor {
        serde_json::from_value(self.state().runtime.clone()).unwrap_or_default()
    }
    /// Typed runtime capabilities view of `session.capabilities`.
    pub fn typed_capabilities(&self) -> Option<Capabilities> {
        self.state()
            .capabilities
            .as_ref()
            .and_then(|value| serde_json::from_value(value.clone()).ok())
    }
    /// Typed model catalog view of `session.models`.
    pub fn typed_models(&self) -> Vec<Model> {
        decode_models(&self.state().models)
    }
    /// Typed mode catalog view of `session.modes`.
    pub fn typed_modes(&self) -> Vec<Mode> {
        decode_modes(&self.state().modes)
    }
    /// `session.terminalState`.
    pub fn terminal_state(&self) -> String {
        terminal_state_from_control(&self.control())
    }
    /// `session.providerExited`.
    pub fn provider_exited(&self) -> bool {
        self.actor.typed_control().connection.status == "exited"
    }
    pub fn updated_at(&self) -> String {
        self.state().updated_at.clone()
    }
}

/// `requireConnectedSession(session)`.
pub fn require_connected_session(session: &AgentSession) -> AgentResult<()> {
    if session.provider_exited() || session.adapter().is_none() {
        let name = session.state().runtime["displayName"]
            .as_str()
            .filter(|n| !n.is_empty())
            .unwrap_or("Agent runtime")
            .to_string();
        return Err(AgentError::new(format!(
            "{name} is disconnected. Refresh to resume the saved session."
        )));
    }
    Ok(())
}

/// `persistedRecordFromSession(session)`.
pub fn persisted_record_from_session(session: &AgentSession) -> Value {
    let state = session.state();
    Obj::new()
        .set("sessionId", state.id.as_str())
        .set("workspaceRoot", state.workspace_root.as_str())
        .set("runtimeId", state.runtime_id.as_str())
        .set("runtime", state.runtime.clone())
        .set("provider", state.runtime_id.as_str())
        .set("providerSessionId", state.provider_session_id.clone())
        .set(
            "sourceScopeId",
            state
                .source_scope_id
                .clone()
                .unwrap_or_else(|| "default".into()),
        )
        .opt("historyCoverage", state.history_coverage.clone())
        .set("title", state.title.as_str())
        .set("titleSource", state.title_source.as_str())
        .set("createdAt", state.created_at.as_str())
        .set("updatedAt", state.updated_at.as_str())
        .set(
            "terminalState",
            terminal_state_from_control(&session.actor.control()),
        )
        .set("selectedModel", state.selected_model.clone())
        .opt(
            "modelBindingRevision",
            state
                .model_binding_revision
                .clone()
                .filter(|r| !r.is_empty()),
        )
        .set("selectedEffort", state.selected_effort.clone())
        .set("selectedMode", state.selected_mode.clone())
        .opt("sandboxed", state.sandboxed.then_some(true))
        .set("lastSequence", session.sequence())
        .set("events", session.events())
        .build()
}

/// `applyProviderSession(session, providerSession)`.
pub fn apply_provider_session(session: &AgentSession, provider_session: &ProviderSessionRecord) {
    let text = |field: &Option<String>| field.clone().filter(|v| !v.is_empty());
    let display_name = session.runtime_display_name();
    let mut state = session.state_mut();
    if let Some(revision) = text(&provider_session.model_binding_revision) {
        state.model_binding_revision = Some(revision);
    }
    state.provider_session_id = provider_session.provider_session_id.clone();
    if let Some(title) = text(&provider_session.title) {
        let is_placeholder = is_placeholder_session_title(&title, &display_name);
        if is_placeholder {
            if state.title_source == TitleSource::Placeholder {
                state.title = title;
            }
        } else if state.title_source != TitleSource::UserCustom {
            state.title = title;
            state.title_source = TitleSource::AutoSummary;
            state.title_needs_refinement = false;
        }
    }
    if let Some(model) = text(&provider_session.model) {
        state.selected_model = Some(model);
    }
    if let Some(effort) = text(&provider_session.effort) {
        state.selected_effort = Some(effort);
    }
    if let Some(mode) = text(&provider_session.mode) {
        state.selected_mode = Some(mode);
    }
    if let Some(created) = text(&provider_session.created_at) {
        state.created_at = created;
    }
    state.updated_at = text(&provider_session.updated_at).unwrap_or_else(clock::now_iso);
}

fn list(value: Option<&Value>) -> Vec<Value> {
    value.and_then(Value::as_array).cloned().unwrap_or_default()
}

/// `applyInspection(session, inspection)`.
pub fn apply_inspection(session: &AgentSession, inspection: &Value) {
    let mut state = session.state_mut();
    state.account = inspection.get("account").cloned().unwrap_or(Value::Null);
    state.providers = list(inspection.get("providers"));
    state.models = list(inspection.get("models"));
    state.modes = list(inspection.get("modes"));
    state.commands = list(inspection.get("commands"));
    state.capabilities = Some(normalize_capability_snapshot(
        inspection.get("capabilities").unwrap_or(&Value::Null),
    ));
    if let Some(runtime) = inspection.get("runtime").filter(|r| js::truthy(r))
        && let Ok(descriptor) = sanitize_agent_runtime_descriptor(runtime)
    {
        state.runtime = Obj::from(&state.runtime).spread(&descriptor).build();
    }
    let typed_models = decode_models(&state.models);
    let typed_modes = decode_modes(&state.modes);
    let model_connections = state
        .capabilities
        .as_ref()
        .and_then(|caps| serde_json::from_value::<Capabilities>(caps.clone()).ok())
        .is_some_and(|caps| caps.model_connections);
    let has_model = |model: &str| typed_models.iter().any(|m| m.model == model);
    if !model_connections
        && let Some(model) = state.selected_model.clone()
        && !has_model(&model)
    {
        state.selected_model = None;
    }
    if state.selected_model.is_none() && !model_connections {
        let mut provider_ids: Vec<String> = Vec::new();
        for model in &typed_models {
            if let Some(id) = typed_model_provider_id(model)
                && !provider_ids.contains(&id)
            {
                provider_ids.push(id);
            }
        }
        if provider_ids.len() <= 1 {
            let provider = provider_ids.first().cloned();
            let provider_models: Vec<&Model> = typed_models
                .iter()
                .filter(|m| provider.is_none() || typed_model_provider_id(m) == provider)
                .collect();
            state.selected_model = provider_models
                .iter()
                .find(|m| m.is_default)
                .or(provider_models.first())
                .filter(|m| !m.model.is_empty())
                .map(|m| m.model.clone());
        }
    }
    if state.selected_model.is_none() && model_connections {
        let defaults: Vec<&Model> = typed_models.iter().filter(|m| m.is_default).collect();
        state.selected_model = (defaults.len() == 1 && !defaults[0].model.is_empty())
            .then(|| defaults[0].model.clone());
    }
    let selected = state
        .selected_model
        .as_deref()
        .and_then(|model| typed_models.iter().find(|m| m.model == model));
    let efforts: Vec<String> = selected
        .and_then(|m| m.variants.clone())
        .unwrap_or_default();
    if state
        .selected_effort
        .as_ref()
        .is_none_or(|effort| !efforts.contains(effort))
    {
        let default_variant = selected.and_then(|m| m.default_variant.clone());
        state.selected_effort = match default_variant {
            Some(variant) if efforts.contains(&variant) => Some(variant),
            _ if efforts.iter().any(|e| e == "medium") => Some("medium".into()),
            _ => efforts.first().cloned(),
        };
    }
    if state.selected_mode.is_none() {
        state.selected_mode = typed_modes
            .iter()
            .find(|m| m.is_default)
            .or(typed_modes.first())
            .filter(|m| !m.id.is_empty())
            .map(|m| m.id.clone());
    }
}

/// `sessionMetadata(session, control)`.
pub fn session_metadata(session: &AgentSession, control: Option<&Value>) -> Value {
    let owned;
    let control = match control {
        Some(control) => control,
        None => {
            owned = session.actor.control();
            &owned
        }
    };
    let state = session.state();
    Obj::new()
        .set("instanceId", session.instance_id.as_str())
        .set("id", state.id.as_str())
        .set("runtimeId", state.runtime_id.as_str())
        .set("runtime", state.runtime.clone())
        .set("provider", state.runtime_id.as_str())
        .set("providerSessionId", state.provider_session_id.clone())
        .set(
            "sourceScopeId",
            state
                .source_scope_id
                .clone()
                .unwrap_or_else(|| "default".into()),
        )
        .set("workspaceRoot", state.workspace_root.as_str())
        .opt("historyCoverage", state.history_coverage.clone())
        .set("title", state.title.as_str())
        .set("titleSource", state.title_source.as_str())
        .set("createdAt", state.created_at.as_str())
        .set("updatedAt", state.updated_at.as_str())
        .set("terminalState", terminal_state_from_control(control))
        .set("selectedModel", state.selected_model.clone())
        .set("selectedEffort", state.selected_effort.clone())
        .set("selectedMode", state.selected_mode.clone())
        .set("activeTurnId", control["execution"]["activeTurnId"].clone())
        .set("lastSequence", session.sequence())
        .build()
}

/// `sessionSnapshot(session)`.
pub fn session_snapshot(session: &AgentSession) -> Value {
    let snapshot = session.actor.snapshot();
    let state = session.state();
    let metadata = {
        drop(state);
        session_metadata(session, Some(&snapshot.control))
    };
    let state = session.state();
    Obj::new()
        .set("session", metadata)
        .set("account", state.account.clone())
        .set("providers", state.providers.clone())
        .set("models", state.models.clone())
        .set("modes", state.modes.clone())
        .set("commands", state.commands.clone())
        .set(
            "capabilities",
            state.capabilities.clone().unwrap_or(Value::Null),
        )
        .set("runtime", state.runtime.clone())
        .set("cursor", snapshot.cursor.clone())
        .set("control", project_agent_control_view(&snapshot.control))
        .set("display", snapshot.display.to_value())
        .set("timeline", snapshot.timeline.clone())
        .set("events", snapshot.timeline["events"].clone())
        .set("partial", snapshot.timeline["partial"].clone())
        .set(
            "firstAvailableSequence",
            snapshot.timeline["firstAvailableSequence"].clone(),
        )
        .set("lastSequence", snapshot.timeline["lastSequence"].clone())
        .build()
}

/// `terminalStateFromControl(control)`.
pub fn terminal_state_from_control(control: &Value) -> String {
    if control["connection"]["status"] == "exited" && !is_agent_idle_disconnect(control) {
        return "provider-exited".into();
    }
    if js::truthy_opt(control["execution"].get("activeTurnId")) {
        return "running".into();
    }
    if control["execution"]["status"] == "outcome-unknown" {
        return "outcome-unknown".into();
    }
    control["execution"]["nativeOutcome"]
        .as_str()
        .filter(|o| !o.is_empty())
        .unwrap_or("idle")
        .to_string()
}

fn decode_models(raw: &[Value]) -> Vec<Model> {
    raw.iter()
        .filter_map(|value| serde_json::from_value(value.clone()).ok())
        .collect()
}

fn decode_modes(raw: &[Value]) -> Vec<Mode> {
    raw.iter()
        .filter_map(|value| serde_json::from_value(value.clone()).ok())
        .collect()
}

fn typed_model_provider_id(model: &Model) -> Option<String> {
    if let Some(id) = model.provider_id.as_deref().filter(|id| !id.is_empty()) {
        return Some(id.to_string());
    }
    let slash = model.model.find('/')?;
    (slash > 0).then(|| model.model[..slash].to_string())
}

fn normalize_sequence(value: i64) -> i64 {
    value.max(0)
}
