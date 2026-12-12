//! `runtime/agent-runtime-port.mjs`: the provider-neutral port every
//! runtime adapter implements. Application code holds no provider method
//! names or wire envelopes; requests and results are the product's plain
//! objects.
pub use crate::agent::runtime::adapter_commands::{
    AdapterCommand, AdapterInspection, ApprovalResolution, ProviderSessionRecord,
    QuestionResolution, SessionResume, SessionSelection, TurnInterrupt, TurnStart, TurnStarted,
    TurnSteer,
};
use super::agent_session_history_port::{
    SessionHistoryPort, assert_agent_session_history_capabilities,
};
use crate::agent::contract::dto::NormalizedAdapterEvent;
use crate::agent::contract::js::{self, Obj};
use crate::agent::contract::runtime_schema::{
    assert_agent_inspection, assert_agent_runtime_capabilities,
};
use crate::agent::domain::agent_error::{AgentError, AgentErrorCode, AgentResult};
use futures_util::future::LocalBoxFuture;
use serde_json::Value;
use std::path::PathBuf;
use std::rc::Rc;

/// An adapter operation (`Promise<…>`).
pub type AdapterFuture<'a, T> = LocalBoxFuture<'a, AgentResult<T>>;

/// Optional methods a runtime adapter may advertise and implement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AdapterCapability {
    BootstrapSession,
    SteerTurn,
    ResolveApproval,
    ResolveQuestion,
    ForkSession,
    CompactSession,
    ArchiveNativeSession,
    DeleteNativeSession,
    ReferenceMentionDelivery,
}

impl AdapterCapability {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BootstrapSession => "bootstrapSession",
            Self::SteerTurn => "steerTurn",
            Self::ResolveApproval => "resolveApproval",
            Self::ResolveQuestion => "resolveQuestion",
            Self::ForkSession => "forkSession",
            Self::CompactSession => "compactSession",
            Self::ArchiveNativeSession => "archiveNativeSession",
            Self::DeleteNativeSession => "deleteNativeSession",
            Self::ReferenceMentionDelivery => "referenceMentionDelivery",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "bootstrapSession" => Some(Self::BootstrapSession),
            "steerTurn" => Some(Self::SteerTurn),
            "resolveApproval" => Some(Self::ResolveApproval),
            "resolveQuestion" => Some(Self::ResolveQuestion),
            "forkSession" => Some(Self::ForkSession),
            "compactSession" => Some(Self::CompactSession),
            "archiveNativeSession" => Some(Self::ArchiveNativeSession),
            "deleteNativeSession" => Some(Self::DeleteNativeSession),
            "referenceMentionDelivery" => Some(Self::ReferenceMentionDelivery),
            _ => None,
        }
    }
}

/// How an adapter wants a workspace reference mention delivered in prompts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferenceMentionDelivery {
    Path,
    Resource,
}

impl ReferenceMentionDelivery {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Path => "path",
            Self::Resource => "resource",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "path" => Some(Self::Path),
            "resource" => Some(Self::Resource),
            _ => None,
        }
    }
}

/// Whether a native session bootstrap creates a new thread or resumes an existing one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootstrapKind {
    Create,
    Resume,
}

impl BootstrapKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Resume => "resume",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "create" => Some(Self::Create),
            "resume" => Some(Self::Resume),
            _ => None,
        }
    }
}

/// Typed request for [`AgentRuntimeAdapter::bootstrap_session_typed`].
#[derive(Clone, Debug, PartialEq)]
pub struct SessionBootstrapRequest {
    pub kind: BootstrapKind,
    pub thread_id: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
}

impl SessionBootstrapRequest {
    pub fn to_value(&self) -> Value {
        Obj::new()
            .set("kind", self.kind.as_str())
            .set("threadId", self.thread_id.clone())
            .set("model", self.model.clone())
            .opt("effort", self.effort.clone())
            .opt("mode", self.mode.clone())
            .build()
    }
}

/// Typed result of [`AgentRuntimeAdapter::bootstrap_session_typed`].
#[derive(Clone, Debug, PartialEq)]
pub struct SessionBootstrapResult {
    pub inspection: AdapterInspection,
    pub provider_session: Option<ProviderSessionRecord>,
}

/// Typed exit metadata delivered via `AdapterOptions::on_exit`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdapterExitInfo {
    pub expected: bool,
    pub diagnostics: Option<String>,
    pub error: Option<String>,
}

impl AdapterExitInfo {
    pub fn from_value(value: &Value) -> Self {
        Self {
            expected: js::truthy_opt(value.get("expected")),
            diagnostics: value
                .get("diagnostics")
                .and_then(Value::as_str)
                .map(str::to_string),
            error: value
                .get("error")
                .and_then(Value::as_str)
                .map(str::to_string),
        }
    }

    /// Actionable diagnostic text (`diagnostics` preferred over `error`).
    pub fn diagnostic_text(&self) -> &str {
        self.diagnostics
            .as_deref()
            .filter(|d| !d.is_empty())
            .or(self.error.as_deref())
            .unwrap_or("")
    }
}

/// Typed persistence confirmation delivered via `AdapterOptions::on_session_persisted`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PersistedSessionIdentity {
    pub provider_session_id: Option<String>,
    pub source_scope_id: Option<String>,
}

impl PersistedSessionIdentity {
    pub fn from_value(value: &Value) -> Self {
        Self {
            provider_session_id: value
                .get("providerSessionId")
                .and_then(Value::as_str)
                .map(str::to_string),
            source_scope_id: value
                .get("sourceScopeId")
                .and_then(Value::as_str)
                .map(str::to_string),
        }
    }
}

/// Event delivered across the adapter callback boundary: canonical events arrive
/// strongly typed; malformed/unknown events remain visible for safe diagnostic
/// isolation in the journal.
// Typed events are the usual case; boxing them would allocate for every event.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum AdapterEventMessage {
    Typed(NormalizedAdapterEvent),
    RawInvalid(Value),
}

impl AdapterEventMessage {
    pub fn from_value(value: Value) -> Self {
        match NormalizedAdapterEvent::from_value(&value) {
            Ok(typed) => Self::Typed(typed),
            Err(_) => Self::RawInvalid(value),
        }
    }
}

/// What a runtime definition creates an adapter with.
#[derive(Clone)]
pub struct AdapterOptions {
    /// The runtime's (internal) readiness, with `workspaceRoot`.
    pub readiness: Value,
    pub workspace_root: String,
    /// `onEvent(event)`: an adapter-normalized event (`{ type, turnId?, … }`).
    pub on_event: Rc<dyn Fn(Value)>,
    /// `onExit(info)`.
    pub on_exit: Rc<dyn Fn(Value)>,
    /// `onSessionPersisted(identity)`.
    pub on_session_persisted: Option<Rc<dyn Fn(Value)>>,
    /// When `Some(root)`, this session was initiated remotely and MUST run its
    /// native CLI inside `exec::FolderSandbox` confined to `root` ("there is no
    /// unsandboxed tier"). Standby unsandboxed processes must never be claimed.
    pub sandbox_folder_root: Option<PathBuf>,
}

impl AdapterOptions {
    /// Construct adapter options backed by strongly-typed application callbacks.
    pub fn with_typed_callbacks(
        readiness: Value,
        workspace_root: String,
        on_event: Rc<dyn Fn(AdapterEventMessage)>,
        on_exit: Rc<dyn Fn(AdapterExitInfo)>,
        on_session_persisted: Option<Rc<dyn Fn(PersistedSessionIdentity)>>,
    ) -> Self {
        Self {
            readiness,
            workspace_root,
            on_event: Rc::new(move |raw| on_event(AdapterEventMessage::from_value(raw))),
            on_exit: Rc::new(move |raw| on_exit(AdapterExitInfo::from_value(&raw))),
            on_session_persisted: on_session_persisted.map(|callback| {
                Rc::new(move |raw: Value| callback(PersistedSessionIdentity::from_value(&raw)))
                    as Rc<dyn Fn(Value)>
            }),
            sandbox_folder_root: None,
        }
    }

    /// Options for a catalog inspection or History query: events are ignored.
    pub fn detached(readiness: Value, workspace_root: &str) -> Self {
        Self {
            readiness,
            workspace_root: workspace_root.to_string(),
            on_event: Rc::new(|_| {}),
            on_exit: Rc::new(|_| {}),
            on_session_persisted: None,
            sandbox_folder_root: None,
        }
    }

    /// Confines the adapter's launched Agent process inside `exec::FolderSandbox`.
    pub fn with_sandbox_folder_root(mut self, root: Option<PathBuf>) -> Self {
        self.sandbox_folder_root = root;
        self
    }
}

fn unsupported<'a, T: 'a>(method: &str) -> AdapterFuture<'a, T> {
    let error = AgentError::new(format!(
        "The active Agent runtime does not implement {method}()."
    ));
    Box::pin(async move { Err(error) })
}

/// One live native connection. The required methods are the trait's
/// required methods; an optional method exists when [`Self::supports`] /
/// [`Self::implements`] reports it.
pub trait AgentRuntimeAdapter {
    /// The runtime's inspection (`assertAgentRuntimeInspection` checks it).
    fn inspect(&self) -> AdapterFuture<'_, AdapterInspection>;
    /// Opens a native session; resolves with the provider session record.
    fn create_session(&self, selection: SessionSelection) -> AdapterFuture<'_, ProviderSessionRecord>;
    /// Reopens a native session; resolves with the provider session record.
    fn resume_session(&self, request: SessionResume) -> AdapterFuture<'_, ProviderSessionRecord>;
    fn start_turn(&self, request: TurnStart) -> AdapterFuture<'_, TurnStarted>;
    fn interrupt_turn(&self, request: TurnInterrupt) -> AdapterFuture<'_, ()>;

    /// Optional one-shot, read-only check after an interrupt goes unconfirmed.
    /// Report verified outcomes through the normal event sink. Other adapters
    /// keep waiting for native events without repeating any command.
    fn reconcile_turn(&self, _turn_id: String) -> AdapterFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }

    fn dispose(&self) -> AdapterFuture<'_, ()>;

    /// Whether the optional method `name` exists.
    fn implements(&self, _name: &str) -> bool {
        false
    }

    /// Strongly-typed capability check delegating to [`Self::implements`].
    fn supports(&self, capability: AdapterCapability) -> bool {
        self.implements(capability.as_str())
    }

    fn bootstrap_session(&self, _request: Value) -> AdapterFuture<'_, Value> {
        unsupported("bootstrapSession")
    }

    /// Strongly-typed wrapper around [`Self::bootstrap_session`].
    fn bootstrap_session_typed(
        &self,
        request: SessionBootstrapRequest,
    ) -> AdapterFuture<'_, SessionBootstrapResult> {
        Box::pin(async move {
            let raw = self.bootstrap_session(request.to_value()).await?;
            Ok(SessionBootstrapResult {
                inspection: AdapterInspection::from_value(
                    raw.get("inspection").unwrap_or(&Value::Null),
                )?,
                provider_session: raw
                    .get("providerSession")
                    .filter(|p| !p.is_null())
                    .map(ProviderSessionRecord::from_value)
                    .transpose()?,
            })
        })
    }

    fn steer_turn(&self, _request: TurnSteer) -> AdapterFuture<'_, ()> {
        unsupported("steerTurn")
    }
    fn resolve_approval(&self, _request: ApprovalResolution) -> AdapterFuture<'_, ()> {
        unsupported("resolveApproval")
    }
    fn resolve_question(&self, _request: QuestionResolution) -> AdapterFuture<'_, ()> {
        unsupported("resolveQuestion")
    }
    fn fork_session(&self, _request: Value) -> AdapterFuture<'_, Value> {
        unsupported("forkSession")
    }
    fn compact_session(&self) -> AdapterFuture<'_, Value> {
        unsupported("compactSession")
    }
    fn archive_native_session(&self, _request: Value) -> AdapterFuture<'_, Value> {
        unsupported("archiveNativeSession")
    }
    fn delete_native_session(&self, _request: Value) -> AdapterFuture<'_, Value> {
        unsupported("deleteNativeSession")
    }
    /// `referenceMentionDelivery(reference)`: `"path"` or `"resource"`.
    fn reference_mention_delivery(&self, _reference: &Value) -> Option<&'static str> {
        None
    }

    /// Strongly-typed mention delivery preference.
    fn reference_mention_delivery_kind(
        &self,
        reference: &Value,
    ) -> Option<ReferenceMentionDelivery> {
        self.reference_mention_delivery(reference)
            .and_then(ReferenceMentionDelivery::parse)
    }

    /// `getSessionHistoryPort()`.
    fn session_history_port(&self) -> Option<Rc<dyn SessionHistoryPort>> {
        None
    }
}

/// `AgentProviderSessionUnavailableError`: a persisted native conversation
/// points at a provider thread that no longer exists. This is a recoverable
/// cache miss, not a runtime-readiness failure.
pub fn agent_provider_session_unavailable_error(message: Option<&str>) -> AgentError {
    AgentError::with_typed_code(
        AgentErrorCode::ProviderSessionUnavailable,
        message.unwrap_or("The native Agent session is no longer available."),
    )
    .with_name("AgentProviderSessionUnavailableError")
}

/// `isAgentProviderSessionUnavailableError(error)`.
pub fn is_agent_provider_session_unavailable_error(error: &AgentError) -> bool {
    error.is_code(AgentErrorCode::ProviderSessionUnavailable)
}

/// `assertAgentRuntimeInspection(adapter, inspection, runtimeId)`.
pub fn assert_agent_runtime_inspection(
    adapter: &dyn AgentRuntimeAdapter,
    inspection: &AdapterInspection,
    runtime_id: &str,
) -> AgentResult<Value> {
    let inspection = &inspection.to_value();
    assert_agent_inspection(inspection)?;
    let capabilities = assert_agent_runtime_capabilities(
        |method| adapter.implements(method),
        inspection.get("capabilities").unwrap_or(&Value::Null),
        runtime_id,
    )?;
    assert_agent_session_history_capabilities(adapter, &capabilities, runtime_id)?;
    Ok(js::with(inspection, "capabilities", capabilities))
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::agent::contract::dto::EventPayload;
    use core::prelude::v1::test;
    use serde_json::json;
    use std::cell::RefCell;

    #[test]
    fn round_trips_adapter_capabilities_and_typed_callbacks() {
        for cap in [
            AdapterCapability::BootstrapSession,
            AdapterCapability::SteerTurn,
            AdapterCapability::ResolveApproval,
            AdapterCapability::ResolveQuestion,
            AdapterCapability::ForkSession,
            AdapterCapability::CompactSession,
            AdapterCapability::ArchiveNativeSession,
            AdapterCapability::DeleteNativeSession,
            AdapterCapability::ReferenceMentionDelivery,
        ] {
            assert_eq!(AdapterCapability::parse(cap.as_str()), Some(cap));
        }
        assert_eq!(
            ReferenceMentionDelivery::parse(ReferenceMentionDelivery::Path.as_str()),
            Some(ReferenceMentionDelivery::Path)
        );
        assert_eq!(
            ReferenceMentionDelivery::parse(ReferenceMentionDelivery::Resource.as_str()),
            Some(ReferenceMentionDelivery::Resource)
        );

        let seen_events = Rc::new(RefCell::new(Vec::new()));
        let seen_exits = Rc::new(RefCell::new(Vec::new()));
        let seen_persisted = Rc::new(RefCell::new(Vec::new()));
        let opts = AdapterOptions::with_typed_callbacks(
            json!({}),
            "/repo".into(),
            {
                let sink = seen_events.clone();
                Rc::new(move |msg| sink.borrow_mut().push(msg))
            },
            {
                let sink = seen_exits.clone();
                Rc::new(move |info| sink.borrow_mut().push(info))
            },
            Some({
                let sink = seen_persisted.clone();
                Rc::new(move |id| sink.borrow_mut().push(id))
            }),
        );

        (opts.on_event)(json!({
            "type": "assistant.delta",
            "providerSessionId": "s-1",
            "turnId": "t-1",
            "itemId": "m-1",
            "payload": { "delta": "hi" }
        }));
        (opts.on_event)(json!({ "type": "unknown.custom.event" }));
        (opts.on_exit)(json!({ "expected": false, "diagnostics": "segfault" }));
        opts.on_session_persisted.as_ref().unwrap()(json!({
            "providerSessionId": "s-1",
            "sourceScopeId": "default"
        }));

        let events = seen_events.borrow();
        assert!(matches!(
            &events[0],
            AdapterEventMessage::Typed(ev)
                if matches!(&ev.payload, EventPayload::AssistantDelta(p) if p.delta == "hi")
        ));
        assert!(matches!(&events[1], AdapterEventMessage::RawInvalid(_)));
        assert_eq!(seen_exits.borrow()[0].diagnostic_text(), "segfault");
        assert!(!seen_exits.borrow()[0].expected);
        assert_eq!(
            seen_persisted.borrow()[0].provider_session_id.as_deref(),
            Some("s-1")
        );
    }
}
