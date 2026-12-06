//! `CloudAgentConversation`: thin Cloud adapter over the shared
//! [`crate::features::chat_session`] presentation layer (`ChatSessionShell`,
//! `TaskBar`, `StatusCard`, `ReadOnlyTaskDock`) and shared chat primitives
//! (`TranscriptView`, `ComposerView`, `DocksView`, `EmptyStateView`,
//! `ProviderNoticesView`). Zero private shell margins or duplicated card CSS.
use super::byo_store::{self, ByoSessionRecord};
use super::{
    CloudAgentController, CloudAgentState, CloudHistory, CloudTaskStatus, LABEL,
    project_cloud_agent_runs_with_context,
};
use crate::agent::application::remote_byo_runner::RemoteByoUpdate;
use crate::agent::connections::legacy_runtime_registry::Runtime;
use crate::agent::contract::dto::{
    Capabilities, DraftReference, EntryType, PromptMention, ReferenceKind, ReferenceStatus,
    RuntimeCatalogEntry, RuntimeDescriptor, RuntimeInspection, RuntimeReadiness, SessionMetadata,
};
use crate::agent::contract::session_port::MachineCapabilities;
use crate::features::chat_session::{
    ChatSessionShell, DiagnosticsBlock, ReadOnlyTaskDock, StatusCard, StatusTone, TaskBar,
    TaskBarStatus, TaskOwner, TaskVisibility, reconnecting_notice,
};
use crate::features::cloud::account;
use crate::features::cloud::clients::personal_agent_client;
use crate::features::cloud::personal_agent::{
    self, PersonalByoStreamHandle, cli_icon_key, cli_label, cli_runtime,
    cloud_byo_installation_id, cloud_pinned_byo_session_menu, cloud_pinned_byo_trigger_summary,
    cloud_session_menu, cloud_trigger_summary, global_personal_agent, reasoning_effort_from_str,
};
use crate::features::desktop_agent::{
    AgentChatTabPresentation, AgentChatViewModel, AgentControllerPhase, AgentControllerState,
    AgentSessionControlId, AgentTheme, ButtonTone, ComposerEvent, ComposerInput, ComposerView,
    DockEvent, DocksInput, DocksView, EmptyStateView, ProviderNoticesView, ReplicaStatus,
    SessionPickers, SubmitPrompt, TranscriptEvent, TranscriptInput, TranscriptView,
    WorkspaceMediaSource, agent_button, can_submit, default_chat_view_model,
    session_menu::session_trigger,
};
use crate::localization::{Arg, bidi_isolate, t, tf};
use crate::theme;
use crate::ui::{
    appearance::ActiveAppearance,
    components::{Menu, PopoverMenu},
    form_input::TextInput,
    resource_drag::ResourceDrag,
};
use crate::workspace::cloud::agent::{CloudAttachment, Run, RunSnapshot, Tool, ToolResult};
use crate::workspace::cloud::personal_agent::{
    CliAgentId, PersonalAgentRunRequest, ReasoningEffort,
};
use gpui::{prelude::*, *};
use std::collections::HashMap;
use std::rc::Rc;

fn global_personal_agent_read_selected(cx: &App, project_id: &str) -> Option<CliAgentId> {
    // Only read if the global store has already been initialized.
    crate::features::cloud::personal_agent::try_selected_agent(cx, project_id)
}

/// The hosted runtime's id (`CloudAgentHistory`'s `cloud-pi`).
pub const HOSTED_RUNTIME_ID: &str = "cloud-pi";
/// `iconKey: "puppyone-agent"`.
pub const HOSTED_ICON_KEY: &str = "puppyone-agent";

/// The hosted conversation as the panel's controller state.
fn hosted_controller_state(chat: &CloudAgentState) -> AgentControllerState {
    let descriptor = RuntimeDescriptor {
        id: HOSTED_RUNTIME_ID.into(),
        display_name: LABEL.into(),
        icon_key: Some(HOSTED_ICON_KEY.into()),
        ..RuntimeDescriptor::default()
    };
    let readiness = RuntimeReadiness {
        runtime_id: Some(HOSTED_RUNTIME_ID.into()),
        status: "ready".into(),
        selectable: Some(true),
        ..RuntimeReadiness::default()
    };
    let run = chat.runs.last();
    AgentControllerState {
        phase: if chat.running() {
            AgentControllerPhase::Running
        } else {
            AgentControllerPhase::Ready
        },
        initialized: true,
        inspection: Some(RuntimeInspection {
            selected_runtime_id: Some(HOSTED_RUNTIME_ID.into()),
            runtime: Some(descriptor.clone()),
            runtimes: Some(vec![RuntimeCatalogEntry {
                descriptor: descriptor.clone(),
                readiness: readiness.clone(),
            }]),
            readiness: Some(readiness),
            modes: Some(Vec::new()),
            commands: Some(Vec::new()),
            providers: Some(Vec::new()),
            capabilities: Some(Capabilities {
                streaming_text: true,
                manual_approvals: true,
                ..Capabilities::default()
            }),
            ..RuntimeInspection::default()
        }),
        selected_runtime_id: Some(HOSTED_RUNTIME_ID.into()),
        session: chat.session_id.as_ref().map(|id| SessionMetadata {
            id: id.clone(),
            runtime_id: Some(HOSTED_RUNTIME_ID.into()),
            runtime: Some(descriptor.clone()),
            ..SessionMetadata::default()
        }),
        replica_status: ReplicaStatus::Live,
        projection: project_cloud_agent_runs_with_context(
            &chat.runs,
            chat.current_user.as_deref(),
            chat.team_machine
                || chat.is_shared()
                || chat.is_teammate_task()
                || chat.runs.iter().any(|r| {
                    r.user_id.as_deref().is_some_and(|uid| {
                        chat.current_user
                            .as_deref()
                            .is_some_and(|me| !me.is_empty() && uid != me)
                    })
                }),
        ),
        draft: chat.draft.clone(),
        pending_prompt: chat
            .pending
            .as_ref()
            .filter(|_| chat.submitting)
            .map(|p| p.prompt.clone()),
        submitting: chat.submitting,
        stopping: run.is_some_and(|r| r.stop_requested)
            || matches!(chat.resolving.as_deref(), Some("stop" | "takeover")),
        ..Default::default()
    }
}

/// The props `CloudAgentConversation` passes instead of the local policy.
///
/// `reveal_loading` implements the 150ms delayed loading threshold
/// (`src/app/ARCHITECTURE.md` §1) so fast Control-Plane `/runs` responses paint
/// with zero loading flash, while the composer remains immediately interactive
/// for draft typing even before initial runs finish arriving.
fn hosted_view(view: &mut AgentChatViewModel, chat: &CloudAgentState, reveal_loading: bool) {
    let running = chat.running();
    let exceptional = exceptional_state(chat).is_some();
    view.show_runtime_launcher = false;
    view.show_status = chat.reconnecting || chat.error.is_some() || exceptional;
    view.startup_loading = chat.loading && chat.runs.is_empty() && reveal_loading;
    view.working = running;
    view.running = running;
    view.submission_pending = chat.submitting;
    view.composer_disabled = chat.submitting;
    view.configuration_disabled = true;
    view.show_ready_empty_state = !chat.loading && chat.runs.is_empty() && !chat.submitting;
    view.composer_placeholder = t("agent.composer.placeholder.default").into();
    view.pending_submission_id = chat.pending.as_ref().map(|p| p.request_id.clone());
    view.pending_references = Vec::new();
    view.pending_prompt_mentions = Vec::new();
    view.approval_resolving = chat.resolving.is_some();
    view.question = None;
    view.session_controls = Vec::new();
    view.commands = Vec::new();
    view.steer_available = false;
    view.queue_available = false;
    view.reference_capabilities = None;
    view.model_connections = false;
    view.read_only = chat.is_teammate_task();
    view.degraded_recovery = None;
    view.panel_error = None;
}

/// `CloudAgentStatus`'s exceptional run.
fn exceptional_state(chat: &CloudAgentState) -> Option<&str> {
    chat.runs
        .last()
        .map(|run| run.state.as_str())
        .filter(|state| matches!(*state, "conflict" | "outcome_unknown" | "failed"))
}

/// Classify a hosted Agent refusal strictly by `(status, allowlisted code)` so
/// an unrelated HTTP 409 (e.g. unconfigured model, unready project, stale
/// workbench) is never mislabeled as `cloud.agent.busy`.
fn error_label_key(status: Option<u16>, code: Option<&str>) -> &'static str {
    match (status, code) {
        (Some(401), _) => "cloud.auth.signInRequired",
        (Some(403), _) => "cloud.agent.permissionDenied",
        (Some(409), Some("agent_session_busy")) => "cloud.agent.busy",
        (Some(409), Some("agent_model_unconfigured")) => "native.cloudAgent.modelUnconfigured",
        (Some(409), Some("project_agent_not_ready")) => "native.cloudAgent.projectNotReady",
        (Some(409), Some("agent_unavailable")) => "native.cloudAgent.unavailable",
        (Some(409), Some("agent_request_conflict")) => "native.cloudAgent.requestConflict",
        (
            Some(409 | 404),
            Some(
                "interactive_workspace_required"
                | "workbench_not_running"
                | "workbench_generation_changed"
                | "workbench_not_found",
            ),
        ) => "native.cloudAgent.workspaceChanged",
        (Some(503), Some("managed_agent_inference_disabled" | "cloud_workbench_unavailable")) => {
            "native.cloudAgent.serviceUnavailable"
        }
        (Some(409), _) => "native.cloudAgent.conflict",
        (Some(422), _) => "cloud.agent.channel.upgradeRequired",
        _ => "cloud.agent.connectionError",
    }
}

fn error_diagnostic_lines(chat: &CloudAgentState, error: String) -> Vec<String> {
    let mut lines = Vec::new();
    match (chat.error_status, chat.error_code) {
        (Some(status), Some(code)) => lines.push(format!("HTTP {status} · {code}")),
        (Some(status), None) => lines.push(format!("HTTP {status}")),
        (None, Some(code)) => lines.push(code.to_owned()),
        (None, None) => {}
    }
    if let Some(request_id) = &chat.error_request_id {
        lines.push(format!("Request ID: {request_id}"));
    }
    if !error.is_empty() {
        lines.push(error);
    }
    lines
}

/// `CloudAgentWorkbench.update(id)`: the tab's title and status.
fn hosted_presentation(chat: &CloudAgentState, history: &CloudHistory) -> AgentChatTabPresentation {
    let titled = |id: &str| {
        history
            .sessions
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| s.title.clone())
            .filter(|t| !t.is_empty())
    };
    let title = chat
        .runs
        .first()
        .map(|run| run.prompt.chars().take(80).collect::<String>())
        .filter(|t| !t.is_empty())
        .or_else(|| chat.session_id.as_deref().and_then(titled))
        .or_else(|| chat.seed_title.clone().filter(|t| !t.trim().is_empty()))
        .unwrap_or_else(|| LABEL.into());
    let running = chat.running();
    let status = if chat.error.is_some() {
        "error"
    } else if chat.loading {
        "starting"
    } else if running {
        "running"
    } else {
        "idle"
    };
    AgentChatTabPresentation {
        title,
        runtime_label: Some(LABEL.into()),
        runtime_icon_key: Some(HOSTED_ICON_KEY.into()),
        session_id: chat.session_id.clone(),
        status_code: status.into(),
        running: chat.submitting || running,
        waiting: false,
    }
}

/// Debounce before non-empty composer typing triggers silent Compute-Plane pre-warm.
const TYPING_WAKE_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(400);
/// Delay before showing the startup loading indicator on an uncached Control-Plane
/// `/runs` fetch so fast responses (`< 150ms`) never flash a loading spinner.
const LOADING_REVEAL_DELAY: std::time::Duration = std::time::Duration::from_millis(150);

/// What the conversation asks of its tab.
pub enum ConversationEvent {
    /// The tab's title or status changed.
    Presentation,
    /// `onOpenFile(path)`.
    OpenFile(String),
    /// `onOpenUrl(url)`.
    OpenUrl(String),
    /// Start a new task on the same Cloud Computer seeded from this task.
    ForkTask {
        title: String,
        owner_name: Option<String>,
    },
    /// Explicit compute intent (debounced typing or cold submission) asking
    /// the shell's `IntentWakeRouter` to silently wake the Cloud sandbox.
    ComputeIntent { submit: bool },
}
impl EventEmitter<ConversationEvent> for CloudAgentConversation {}

/// One hosted chat tab's view.
pub struct CloudAgentConversation {
    chat: Rc<CloudAgentController>,
    presented: bool,
    transcript: Entity<TranscriptView>,
    composer: Entity<ComposerView>,
    docks: Entity<DocksView>,
    empty_state: Entity<EmptyStateView>,
    notices: Entity<ProviderNoticesView>,
    diagnostics_open: bool,
    last_presentation: Option<AgentChatTabPresentation>,
    draft_references: Vec<DraftReference>,
    draft_mentions: Vec<PromptMention>,
    draft_images: HashMap<String, CloudAttachment>,
    draft_previews: HashMap<String, String>,
    next_ref_id: u64,
    drop_notice: Option<SharedString>,
    typing_wake_task: Option<Task<()>>,
    typing_wake_emitted: bool,
    loading_reveal_task: Option<Task<()>>,
    loading_reveal_ready: bool,
    media_source: Option<WorkspaceMediaSource>,
    /// Pinned Personal BYO CLI for this conversation once a BYO turn starts or
    /// a persisted BYO conversation is reopened (`None` for fresh/Hosted chats).
    byo_cli: Option<CliAgentId>,
    /// Pinned/last-selected model id for this Personal BYO conversation.
    byo_model: Option<String>,
    /// Pinned/last-selected reasoning effort for this Personal BYO conversation.
    byo_effort: Option<ReasoningEffort>,
    /// ISO-8601 creation timestamp for this Personal BYO conversation.
    byo_created_at: Option<String>,
    /// Saved title restored from disk (used when a fallback record has no runs).
    byo_seed_title: Option<String>,
    /// Personal BYO Agent turns executed inside the caller's own Personal Agent VM.
    byo_runs: Vec<Run>,
    /// Active Personal BYO run id while streaming over `execd` (or legacy HTTP fallback).
    byo_active_run_id: Option<String>,
    /// Active live stream handle for instant native cancellation (`interrupt_turn` -> `proc.stop`).
    byo_active_stream: Option<PersonalByoStreamHandle>,
    /// Native provider session/thread IDs per BYO CLI for multi-turn continuity.
    byo_provider_sessions: HashMap<CliAgentId, String>,
    /// Whether Stop has been requested for the active Personal BYO run.
    byo_stopping: bool,
    /// Last error returned by a Personal BYO run or stop command.
    byo_error: Option<String>,
    /// Whether the Cloud Computer model picker popover is open in this chat.
    byo_picker_open: bool,
    /// Filter input inside this conversation's Cloud model picker.
    byo_query: Entity<TextInput>,
    /// Stable per-tab session id forwarded to Personal BYO turns.
    byo_session_id: String,
    /// Monotonic sequence counter for synthetic BYO runs.
    byo_next_seq: u64,
}

impl CloudAgentConversation {
    /// The conversation over `chat`, which wakes `changes`.
    pub fn new(
        chat: CloudAgentController,
        changes: async_channel::Receiver<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn_in(window, async move |this, cx| {
            while changes.recv().await.is_ok() {
                if this
                    .update_in(cx, |s, window, cx| s.on_state_change(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let transcript = cx.new(TranscriptView::new);
        cx.subscribe(&transcript, |_, _, event, cx| match event {
            TranscriptEvent::OpenFile(path) => cx.emit(ConversationEvent::OpenFile(path.clone())),
            TranscriptEvent::OpenUrl(url) => cx.emit(ConversationEvent::OpenUrl(url.clone())),
        })
        .detach();
        // The hosted Agent has no session controls; the pickers stay closed.
        let pickers = cx.new(|cx| SessionPickers::new(window, cx));
        let composer = cx.new(|cx| ComposerView::new(pickers, window, cx));
        cx.subscribe_in(&composer, window, |s, _, event, window, cx| {
            s.composer_event(event, window, cx)
        })
        .detach();
        let docks = cx.new(|_| DocksView::default());
        cx.subscribe(&docks, |s: &mut Self, _, event, cx| s.dock_event(event, cx))
            .detach();
        let byo_query = cx.new(|cx| {
            let mut input =
                TextInput::new(t("puppytwo.picker.searchModels"), false, 120, window, cx);
            input.appearance = false;
            input
        });
        cx.observe(&byo_query, |_, _, cx| cx.notify()).detach();
        let personal_store = global_personal_agent(cx);
        cx.observe_in(&personal_store, window, |s, _, window, cx| {
            s.on_state_change(window, cx);
        })
        .detach();
        let project_id = chat.hub().project().to_owned();
        let conv_weak = cx.weak_entity();
        let store_for_picker = personal_store.clone();
        let query_for_picker = byo_query.clone();
        composer.update(cx, |c, cx| {
            c.set_custom_picker(
                Some(Rc::new(move |_window, cx| {
                    let (open, disabled, pinned_byo, hosted_started, saved_model, saved_effort) =
                        conv_weak
                            .upgrade()
                            .map(|e| {
                                let s = e.read(cx);
                                (
                                    s.byo_picker_open,
                                    s.is_picker_disabled(),
                                    s.byo_cli,
                                    !s.is_personal_byo() && s.chat.snapshot().session_id.is_some(),
                                    s.byo_model.clone(),
                                    s.byo_effort,
                                )
                            })
                            .unwrap_or((false, false, None, false, None, None));
                    if hosted_started {
                        let selector = SharedString::from(format!("cloud-chat-agent-picker:{LABEL}"));
                        return session_trigger(
                            "cloud-chat-agent-picker-trigger",
                            selector,
                            Some(HOSTED_ICON_KEY),
                            (LABEL.to_owned(), None),
                            false,
                            true,
                            cx,
                        )
                        .into_any_element();
                    }
                    let (icon_key, label, effort) = if let Some(cli) = pinned_byo {
                        cloud_pinned_byo_trigger_summary(
                            store_for_picker.read(cx),
                            &project_id,
                            cli,
                            saved_model.as_deref(),
                            saved_effort,
                        )
                    } else {
                        cloud_trigger_summary(store_for_picker.read(cx), &project_id)
                    };
                    let selector = SharedString::from(format!("cloud-chat-agent-picker:{label}"));
                    let trigger = session_trigger(
                        "cloud-chat-agent-picker-trigger",
                        selector,
                        icon_key,
                        (label, effort),
                        open,
                        disabled,
                        cx,
                    );
                    let conv_toggle = conv_weak.clone();
                    let conv_control = conv_weak.clone();
                    let store_toggle = store_for_picker.clone();
                    let pid_toggle = project_id.clone();
                    let store_menu = store_for_picker.clone();
                    let pid_menu = project_id.clone();
                    let query_menu = query_for_picker.clone();
                    PopoverMenu::new("cloud-chat-agent-popover-menu")
                        .anchor(Anchor::BottomRight)
                        .open(open)
                        .on_open_change(move |opened, _, cx| {
                            if *opened {
                                store_toggle.update(cx, |s, cx| s.probe_status(&pid_toggle, cx));
                            }
                            let _ = conv_toggle.update(cx, |s, cx| {
                                s.byo_picker_open = *opened;
                                if !*opened {
                                    s.byo_query.update(cx, |q, cx| q.clear(cx));
                                }
                                cx.notify();
                            });
                        })
                        .trigger(trigger)
                        .content(move |dismiss, _, cx| {
                            let menu = Menu::new("cloud-chat-agent-menu")
                                .on_dismiss(move |window, cx| dismiss(window, cx));
                            let spec = if let Some(cli) = pinned_byo {
                                let conv_ctrl = conv_control.clone();
                                cloud_pinned_byo_session_menu(
                                    "cloud-chat",
                                    pid_menu.clone(),
                                    cli,
                                    saved_model.clone(),
                                    saved_effort,
                                    store_menu.clone(),
                                    Some(query_menu.clone()),
                                    disabled,
                                    Rc::new(move |id, value, window, cx| {
                                        let _ = conv_ctrl.update(cx, |s, cx| {
                                            s.set_byo_control(id, value, window, cx);
                                        });
                                    }),
                                    cx,
                                )
                            } else {
                                cloud_session_menu(
                                    "cloud-chat",
                                    pid_menu.clone(),
                                    store_menu.clone(),
                                    Some(query_menu.clone()),
                                    disabled,
                                    |_, _| None,
                                    cx,
                                )
                            };
                            div()
                                .debug_selector(|| "cloud-chat-agent-popover".into())
                                .child(spec.build(menu, cx))
                        })
                        .into_any_element()
                })),
                cx,
            );
        });
        let mut conversation = Self {
            chat: Rc::new(chat),
            presented: true,
            transcript,
            composer,
            docks,
            empty_state: cx.new(|_| EmptyStateView::default()),
            notices: cx.new(|_| ProviderNoticesView::default()),
            diagnostics_open: false,
            last_presentation: None,
            draft_references: Vec::new(),
            draft_mentions: Vec::new(),
            draft_images: HashMap::new(),
            draft_previews: HashMap::new(),
            next_ref_id: 1,
            drop_notice: None,
            typing_wake_task: None,
            typing_wake_emitted: false,
            loading_reveal_task: None,
            loading_reveal_ready: false,
            media_source: None,
            byo_cli: None,
            byo_model: None,
            byo_effort: None,
            byo_created_at: None,
            byo_seed_title: None,
            byo_runs: Vec::new(),
            byo_active_run_id: None,
            byo_active_stream: None,
            byo_provider_sessions: HashMap::new(),
            byo_stopping: false,
            byo_error: None,
            byo_picker_open: false,
            byo_query,
            byo_session_id: format!("{}{}", byo_store::BYO_SESSION_PREFIX, uuid::Uuid::new_v4()),
            byo_next_seq: 1,
        };
        conversation.on_state_change(window, cx);
        conversation
    }

    /// Reopens a persisted Personal BYO conversation from [`ByoSessionRecord`]
    /// at `0ms` with full transcript history and native `provider_sessions`
    /// resume state intact.
    pub fn new_restored_byo(
        chat: CloudAgentController,
        changes: async_channel::Receiver<()>,
        record: ByoSessionRecord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut conv = Self::new(chat, changes, window, cx);
        conv.restore_personal_byo(record, window, cx);
        conv
    }

    /// Hydrates this conversation from a persisted [`ByoSessionRecord`].
    pub fn restore_personal_byo(
        &mut self,
        record: ByoSessionRecord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let record = record.into_restored();
        self.byo_session_id = record.session_id.clone();
        self.byo_cli = Some(record.cli);
        self.byo_model = record.model;
        self.byo_effort = record.reasoning_effort;
        self.byo_created_at = (!record.created_at.trim().is_empty()).then_some(record.created_at);
        self.byo_seed_title = (!record.title.trim().is_empty()).then_some(record.title);
        self.byo_provider_sessions = record.provider_sessions;
        self.byo_runs = record.runs;
        self.byo_next_seq = record.next_seq;
        self.byo_active_run_id = None;
        self.byo_active_stream = None;
        self.byo_stopping = false;
        self.byo_error = None;
        self.chat.register_open_session(&self.byo_session_id);
        self.on_state_change(window, cx);
    }

    /// Whether this conversation belongs to a Personal BYO CLI (`Codex`,
    /// `Claude Code`, `OpenCode`, `Pi`) rather than Hosted `cloud-pi`.
    pub fn is_personal_byo(&self) -> bool {
        self.byo_cli.is_some() || !self.byo_runs.is_empty()
    }

    /// Whether a Personal BYO streaming turn is actively running.
    pub fn is_byo_running(&self) -> bool {
        self.byo_active_run_id.is_some()
    }

    /// Canonical `(runtime_id, Runtime)` persisted in `RetainedItem::Chat` so
    /// sleeping and restarted sidebar rows retain their real provider icon and
    /// reopen into the right runtime.
    pub fn retained_runtime(&self) -> (&'static str, Runtime) {
        if let Some(cli) = self.pinned_byo_cli() {
            (cloud_byo_installation_id(cli), cli_runtime(cli))
        } else {
            (HOSTED_RUNTIME_ID, Runtime::PuppyOne)
        }
    }

    fn pinned_byo_cli(&self) -> Option<CliAgentId> {
        self.byo_cli.or_else(|| {
            self.byo_runs
                .last()
                .and_then(|r| personal_agent::cloud_byo_agent_from_installation_id(&r.agent_id))
        })
    }

    fn set_byo_control(
        &mut self,
        id: AgentSessionControlId,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match id {
            AgentSessionControlId::Model => {
                self.byo_model = Some(value);
            }
            AgentSessionControlId::Effort => {
                self.byo_effort = reasoning_effort_from_str(&value);
            }
            AgentSessionControlId::Mode => return,
        }
        if self.is_personal_byo() {
            self.persist_byo_session(false);
        }
        self.on_state_change(window, cx);
    }

    fn byo_title(&self, cli: CliAgentId) -> String {
        self.byo_runs
            .first()
            .and_then(|run| {
                crate::agent::contract::display_state::clean_provisional_title(&run.prompt)
                    .or_else(|| {
                        let trimmed = run.prompt.trim();
                        (!trimmed.is_empty()).then(|| trimmed.chars().take(80).collect())
                    })
            })
            .or_else(|| {
                self.byo_seed_title
                    .as_deref()
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| cli_label(cli).to_owned())
    }

    /// Persists the current Personal BYO conversation state (runs, metadata,
    /// selected model/effort, and native `provider_sessions`) atomically to
    /// disk under `<hub.dir>/byo-sessions/`.
    fn persist_byo_session(&self, notify_history: bool) {
        let Some(cli) = self.pinned_byo_cli() else {
            return;
        };
        let hub = self.chat.hub();
        let now_iso = crate::clock::now_iso();
        let now_ms = crate::clock::now_ms();
        let created_at = self
            .byo_created_at
            .clone()
            .unwrap_or_else(|| now_iso.clone());
        let record = ByoSessionRecord {
            version: 1,
            session_id: self.byo_session_id.clone(),
            project_id: hub.project().to_owned(),
            cli,
            runtime_id: cloud_byo_installation_id(cli).to_owned(),
            model: self.byo_model.clone(),
            reasoning_effort: self.byo_effort,
            title: self.byo_title(cli),
            created_at,
            updated_at: now_iso,
            updated_at_ms: now_ms,
            next_seq: self.byo_next_seq,
            provider_sessions: self.byo_provider_sessions.clone(),
            runs: self.byo_runs.clone(),
        };
        byo_store::save(hub.dir(), hub.storage(), &record);
        if notify_history {
            hub.notify_history_changed();
        }
    }

    fn is_picker_disabled(&self) -> bool {
        let snapshot = self.chat.snapshot();
        snapshot.is_teammate_task() || snapshot.running() || self.byo_active_run_id.is_some()
    }

    /// Attaches a Channel 2 [`WorkspaceMediaSource`] (backed by Cloud
    /// `Workspace::markdown_asset_bytes`) so Markdown images and tool-viewed
    /// image strips render natively inside Cloud Chat.
    pub fn set_media_source(
        &mut self,
        source: Option<WorkspaceMediaSource>,
        cx: &mut Context<Self>,
    ) {
        if self.media_source == source {
            return;
        }
        self.media_source = source;
        let (_, state, view) = self.read(cx);
        let mut transcript = TranscriptInput::of(&state, &view);
        transcript.media_source = self.media_source.clone();
        self.transcript
            .update(cx, |t, cx| t.set_input(transcript, cx));
        cx.notify();
    }

    /// The hosted chat.
    pub fn chat(&self) -> &CloudAgentController {
        &self.chat
    }

    /// Focuses the hosted chat composer's prompt input.
    pub fn focus_composer(&self, window: &mut Window, cx: &mut App) {
        self.composer.update(cx, |c, cx| c.focus(window, cx));
    }

    /// What the tab shows (`CloudAgentWorkbench.update(id)`).
    pub fn presentation(&self) -> Option<&AgentChatTabPresentation> {
        self.last_presentation.as_ref()
    }

    /// Whether the tab is shown.
    pub fn set_presentation(
        &mut self,
        presented: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.presented != presented {
            self.presented = presented;
            self.on_state_change(window, cx);
        }
    }

    /// Active BYO CLI for this conversation: pinned CLI once a BYO session has
    /// started/restored, `None` for a started Hosted session, or the project's
    /// currently selected BYO CLI on an unsent blank draft.
    fn active_byo_cli(&self, cx: &App) -> Option<CliAgentId> {
        if let Some(cli) = self.pinned_byo_cli() {
            return Some(cli);
        }
        if self.chat.snapshot().session_id.is_some() {
            return None;
        }
        let project_id = self.chat.hub().project();
        global_personal_agent_read_selected(cx, project_id)
    }

    /// The conversation as a chat's state and view model (combining Hosted
    /// runs and Personal BYO Agent VM runs).
    fn read(&self, cx: &App) -> (CloudAgentState, AgentControllerState, AgentChatViewModel) {
        let mut snapshot = self.chat.snapshot();
        if !self.byo_runs.is_empty() {
            snapshot.runs.extend(self.byo_runs.iter().cloned());
        }
        let mut state = hosted_controller_state(&snapshot);
        state.references = self.draft_references.clone();
        state.draft_mentions = self.draft_mentions.clone();
        if self.byo_active_run_id.is_some() {
            state.phase = AgentControllerPhase::Running;
            state.stopping = self.byo_stopping;
        }
        let mut view = default_chat_view_model(&state, self.presented);
        hosted_view(&mut view, &snapshot, self.loading_reveal_ready);
        if self.byo_active_run_id.is_some() {
            view.running = true;
            view.working = true;
            view.show_ready_empty_state = false;
        }
        if self.byo_error.is_some() {
            view.show_status = true;
        }
        if let Some(cli) = self.active_byo_cli(cx) {
            view.runtime.runtime_label = cli_label(cli).to_owned();
            view.runtime.runtime_icon_key = Some(cli_icon_key(cli).to_owned());
        }
        (snapshot, state, view)
    }

    /// Starts one Personal BYO Agent turn against the caller's own Personal
    /// Agent VM, updating this conversation's transcript and stop controls.
    pub fn submit_personal_byo(
        &mut self,
        cli: CliAgentId,
        model: Option<String>,
        reasoning_effort: Option<ReasoningEffort>,
        prompt: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = prompt.trim().to_owned();
        if prompt.is_empty() || self.byo_active_run_id.is_some() {
            return;
        }
        let Some(client) = personal_agent_client(cx) else {
            self.byo_error = Some("Sign in to PuppyOne Cloud first.".to_owned());
            self.on_state_change(window, cx);
            return;
        };
        let project_id = self.chat.hub().project().to_owned();
        let vm_known_running = global_personal_agent(cx)
            .read(cx)
            .is_vm_running(&project_id);
        let run_id = format!("byo-{}", uuid::Uuid::new_v4());
        let session_id = self
            .chat
            .snapshot()
            .session_id
            .clone()
            .unwrap_or_else(|| self.byo_session_id.clone());
        let seq = self.byo_next_seq;
        self.byo_next_seq += 1;
        let now_iso = crate::clock::now_iso();
        if self.byo_created_at.is_none() {
            self.byo_created_at = Some(now_iso.clone());
        }
        self.byo_cli = Some(cli);
        if model.is_some() {
            self.byo_model = model.clone();
        }
        if reasoning_effort.is_some() {
            self.byo_effort = reasoning_effort;
        }
        let pending_run = Run {
            id: run_id.clone(),
            project_id: project_id.clone(),
            workbench_id: None,
            agent_id: cli.as_str().to_owned(),
            session_id: session_id.clone(),
            user_id: self.chat.hub().current_user().map(str::to_owned),
            sender_name: None,
            sender_avatar_url: None,
            session_visibility: None,
            session_owner_user_id: None,
            session_owner_name: None,
            request_id: run_id.clone(),
            prompt: prompt.clone(),
            state: "running".to_owned(),
            sequence: seq,
            stop_requested: false,
            snapshot: RunSnapshot {
                text: Some(String::new()),
                code: None,
            },
            publication: None,
            tools: Some(Vec::new()),
            created_at: now_iso.clone(),
            updated_at: now_iso,
        };
        self.byo_runs.push(pending_run);
        self.byo_active_run_id = Some(run_id.clone());
        self.byo_stopping = false;
        self.byo_error = None;
        self.drop_notice = None;
        self.byo_picker_open = false;
        self.chat.register_open_session(&session_id);
        self.persist_byo_session(true);
        self.transcript.update(cx, |t, _| t.follow_latest());
        self.on_state_change(window, cx);

        let provider_session_id = self.byo_provider_sessions.get(&cli).cloned();
        let request = PersonalAgentRunRequest {
            agent_id: cli,
            prompt,
            model,
            reasoning_effort,
            cwd: None,
            session_id: Some(session_id),
            run_id: Some(run_id.clone()),
        };
        let broker_and_binding = account::broker_and_binding(cx);
        let handle = personal_agent::spawn_personal_byo_stream_turn(
            broker_and_binding,
            client,
            project_id,
            vm_known_running,
            request,
            provider_session_id,
        );
        let updates_rx = handle.updates.clone();
        self.byo_active_stream = Some(handle);

        cx.spawn_in(window, async move |this, cx| {
            let mut saw_terminal = false;
            while let Ok(update) = updates_rx.recv().await {
                let is_session_ready = matches!(update, RemoteByoUpdate::SessionReady { .. });
                let is_terminal = matches!(
                    update,
                    RemoteByoUpdate::Completed { .. }
                        | RemoteByoUpdate::Stopped { .. }
                        | RemoteByoUpdate::Failed { .. }
                );
                if is_terminal {
                    saw_terminal = true;
                }
                let updated = this.update_in(cx, |s, window, cx| {
                    if let Some(run) = s.byo_runs.iter_mut().find(|r| r.id == run_id) {
                        if let Some(sid) = apply_byo_stream_update(
                            run,
                            &mut s.byo_error,
                            update,
                        ) {
                            s.byo_provider_sessions.insert(cli, sid);
                        }
                        if is_terminal {
                            run.updated_at = crate::clock::now_iso();
                        }
                    }
                    if is_terminal && s.byo_active_run_id.as_deref() == Some(run_id.as_str()) {
                        s.byo_active_run_id = None;
                        s.byo_active_stream = None;
                        s.byo_stopping = false;
                    }
                    if is_session_ready || is_terminal {
                        s.persist_byo_session(is_terminal);
                    }
                    s.on_state_change(window, cx);
                });
                if updated.is_err() || is_terminal {
                    break;
                }
            }
            if !saw_terminal {
                let _ = this.update_in(cx, |s, window, cx| {
                    if let Some(run) = s.byo_runs.iter_mut().find(|r| r.id == run_id)
                        && run.state == "running"
                    {
                        run.state = "failed".to_owned();
                        run.updated_at = crate::clock::now_iso();
                        let msg = "Personal Agent stream disconnected unexpectedly.".to_owned();
                        if run
                            .snapshot
                            .text
                            .as_deref()
                            .is_none_or(|t| t.trim().is_empty())
                        {
                            run.snapshot.text = Some(msg.clone());
                        }
                        s.byo_error = Some(msg);
                    }
                    if s.byo_active_run_id.as_deref() == Some(run_id.as_str()) {
                        s.byo_active_run_id = None;
                        s.byo_active_stream = None;
                        s.byo_stopping = false;
                    }
                    s.persist_byo_session(true);
                    s.on_state_change(window, cx);
                });
            }
        })
        .detach();
    }

    fn stop_personal_byo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run_id) = self.byo_active_run_id.clone() else {
            return;
        };
        if self.byo_stopping {
            return;
        }
        self.byo_stopping = true;
        if let Some(run) = self.byo_runs.iter_mut().find(|r| r.id == run_id) {
            run.stop_requested = true;
        }
        let needs_legacy_http_stop = self
            .byo_active_stream
            .as_mut()
            .map(PersonalByoStreamHandle::request_stop)
            .unwrap_or(true);
        self.on_state_change(window, cx);

        if !needs_legacy_http_stop {
            return;
        }
        let Some(client) = personal_agent_client(cx) else {
            return;
        };
        let project_id = self.chat.hub().project().to_owned();
        let task = cx
            .background_executor()
            .spawn(async move { client.stop_run(&project_id, &run_id) });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |s, window, cx| {
                if let Err(err) = res {
                    s.byo_stopping = false;
                    s.byo_error = Some(format!("Failed to stop Personal Agent run: {err:?}"));
                    s.on_state_change(window, cx);
                }
            });
        })
        .detach();
    }

    /// Arms or cancels the 150ms delayed loading indicator when an uncached
    /// Control-Plane `/runs` load is in flight.
    fn sync_loading_reveal(
        &mut self,
        loading_empty: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !loading_empty {
            self.loading_reveal_task = None;
            self.loading_reveal_ready = false;
            return;
        }
        if self.loading_reveal_ready || self.loading_reveal_task.is_some() {
            return;
        }
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(LOADING_REVEAL_DELAY).await;
            let _ = this.update_in(cx, |s, window, cx| {
                s.loading_reveal_task = None;
                let snap = s.chat.snapshot();
                if snap.loading && snap.runs.is_empty() && s.byo_runs.is_empty() {
                    s.loading_reveal_ready = true;
                    s.on_state_change(window, cx);
                }
            });
        });
        self.loading_reveal_task = Some(task);
    }

    /// The hosted chat changed.
    fn on_state_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let initial_snap = self.chat.snapshot();
        let loading_empty =
            initial_snap.loading && initial_snap.runs.is_empty() && self.byo_runs.is_empty();
        self.sync_loading_reveal(loading_empty, window, cx);
        if initial_snap.draft.is_empty() && !self.draft_mentions.is_empty() {
            self.draft_references.retain(|r| {
                r.kind == ReferenceKind::StagedAttachment && self.draft_images.contains_key(&r.id)
            });
            self.draft_mentions.clear();
        }
        let (snapshot, state, view) = self.read(cx);
        let caps = MachineCapabilities::cloud_hosted();
        let mut composer =
            ComposerInput::of(&state, &view, |id| self.draft_previews.get(id).cloned());
        let can_choose_visibility =
            snapshot.session_id.is_none() && snapshot.runs.is_empty() && !snapshot.submitting;
        let is_team_context =
            snapshot.team_machine || snapshot.is_shared() || snapshot.is_teammate_task();
        composer.team_visibility =
            (can_choose_visibility && is_team_context && caps.collaboration.team_visibility)
                .then(|| snapshot.is_shared());
        composer.show_runtime_badge = !caps.supports_provider_picker();
        composer.accepts_files = caps.attachments.images && !snapshot.is_teammate_task();
        composer.accepts_resource_drop = !snapshot.is_teammate_task();
        composer.inline_only_references = false;
        if !self.draft_images.is_empty()
            && !view.composer_disabled
            && !view.running
            && !view.read_only
            && view.routing_ready
        {
            composer.submittable = true;
        }
        self.composer
            .update(cx, |c, cx| c.set_input(composer, window, cx));
        let mut presentation = hosted_presentation(&snapshot, &self.chat.hub().history());
        if self.is_personal_byo() {
            if presentation.session_id.is_none() {
                presentation.session_id = Some(self.byo_session_id.clone());
            }
            if snapshot.runs.is_empty()
                && let Some(seed) = self
                    .byo_seed_title
                    .as_deref()
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
            {
                presentation.title = seed.to_owned();
            }
        }
        if let Some(cli) = self.active_byo_cli(cx) {
            presentation.runtime_label = Some(cli_label(cli).to_owned());
            presentation.runtime_icon_key = Some(cli_icon_key(cli).to_owned());
        }
        if self.byo_active_run_id.is_some() {
            presentation.running = true;
            presentation.status_code = "running".into();
        } else if self.byo_error.is_some() {
            presentation.status_code = "error".into();
        }
        if self.last_presentation.as_ref() != Some(&presentation) {
            self.last_presentation = Some(presentation);
            cx.emit(ConversationEvent::Presentation);
        }
        let mut transcript = TranscriptInput::of(&state, &view);
        transcript.media_source = self.media_source.clone();
        self.transcript
            .update(cx, |t, cx| t.set_input(transcript, cx));
        let docks = DocksInput::of(&state, &view);
        self.docks.update(cx, |d, cx| d.set_input(docks, cx));
        let (icon, label) = (
            view.runtime.runtime_icon_key.clone(),
            view.runtime.runtime_label.clone(),
        );
        self.empty_state
            .update(cx, |e, cx| e.set_runtime(icon, label, cx));
        self.notices
            .update(cx, |n, cx| n.set_projection(&state.projection, cx));
        cx.notify();
    }

    /// `handleSubmit`: the draft (plus any staged multimodal image attachments)
    /// goes through the hosted durable admission path.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .composer
            .update(cx, |input, cx| input.composing(window, cx))
        {
            return;
        }
        let (_, state, view) = self.read(cx);
        let has_images = !self.draft_images.is_empty();
        let allowed = can_submit(&state, &view)
            || (has_images && !view.composer_disabled && !view.running && !view.read_only);
        if !allowed || !view.routing_ready {
            return;
        }
        let project_id = self.chat.hub().project().to_owned();
        if let Some(cli) = self.pinned_byo_cli() {
            let store = global_personal_agent(cx);
            let explicitly_logged_out = store
                .read(cx)
                .project(&project_id)
                .is_some_and(|p| p.discovered && !p.is_cli_logged_in(cli));
            if explicitly_logged_out {
                let notice = store.read(cx).readiness_notice(&project_id, cli);
                self.byo_picker_open = true;
                self.drop_notice = Some(notice.into());
                cx.notify();
                return;
            }
            // Use this conversation's pinned model/effort (falling back to the
            // project store if discovered) without ever falling through to Hosted.
            let (model, effort) = {
                let s = store.read(cx);
                let controls = s
                    .project(&project_id)
                    .map(|p| {
                        p.controls_for_with_selection(
                            cli,
                            self.byo_model.as_deref(),
                            self.byo_effort,
                        )
                    })
                    .unwrap_or_default();
                let model = self.byo_model.clone().or_else(|| {
                    controls
                        .iter()
                        .find(|c| c.id == AgentSessionControlId::Model)
                        .and_then(|c| c.value.clone())
                });
                let effort = self.byo_effort.or_else(|| {
                    controls
                        .iter()
                        .find(|c| c.id == AgentSessionControlId::Effort)
                        .and_then(|c| c.value.as_deref())
                        .and_then(reasoning_effort_from_str)
                });
                (model, effort)
            };
            let prompt = state.draft.clone();
            self.draft_references.clear();
            self.draft_mentions.clear();
            self.draft_images.clear();
            self.draft_previews.clear();
            self.chat.set_draft(String::new());
            self.submit_personal_byo(cli, model, effort, prompt, window, cx);
            cx.notify();
            return;
        }
        let byo_selection = if self.chat.snapshot().session_id.is_none() {
            global_personal_agent(cx)
                .read(cx)
                .active_selection(&project_id)
        } else {
            None
        };
        if let Some(selection) = byo_selection {
            let store = global_personal_agent(cx);
            let logged_in = store
                .read(cx)
                .is_cli_logged_in(&project_id, selection.agent_id);
            if !logged_in {
                let notice = store
                    .read(cx)
                    .readiness_notice(&project_id, selection.agent_id);
                self.byo_picker_open = true;
                self.drop_notice = Some(notice.into());
                cx.notify();
                return;
            }
            let prompt = state.draft.clone();
            self.draft_references.clear();
            self.draft_mentions.clear();
            self.draft_images.clear();
            self.draft_previews.clear();
            self.chat.set_draft(String::new());
            self.submit_personal_byo(
                selection.agent_id,
                selection.model,
                selection.reasoning_effort,
                prompt,
                window,
                cx,
            );
            cx.notify();
            return;
        }
        let attachments: Vec<CloudAttachment> = self
            .draft_references
            .iter()
            .filter_map(|r| self.draft_images.get(&r.id).cloned())
            .collect();
        self.drop_notice = None;
        self.typing_wake_task = None;
        if !self.chat.hub().has_workbench() {
            cx.emit(ConversationEvent::ComputeIntent { submit: true });
        }
        self.transcript.update(cx, |t, _| t.follow_latest());
        self.draft_references.clear();
        self.draft_mentions.clear();
        self.draft_images.clear();
        self.draft_previews.clear();
        self.chat
            .submit_with_attachments(state.draft.clone(), attachments);
        self.on_state_change(window, cx);
        cx.notify();
    }

    fn stage_pasted_images(
        &mut self,
        pasted: &crate::ui::form_input::PastedFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (snapshot, _, view) = self.read(cx);
        if snapshot.is_teammate_task() || view.composer_disabled {
            return;
        }
        let outcome = super::attachments::stage_pasted_files(
            pasted,
            &mut self.next_ref_id,
            &mut self.draft_references,
            &mut self.draft_images,
            &mut self.draft_previews,
        );
        self.drop_notice = outcome.notice.map(SharedString::from);
        if outcome.added {
            self.on_state_change(window, cx);
        } else {
            cx.notify();
        }
    }

    fn pick_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (snapshot, _, view) = self.read(cx);
        if snapshot.is_teammate_task() || view.composer_disabled {
            return;
        }
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t("agent.reference.addFromComputer").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let pasted = crate::ui::form_input::PastedFiles {
                images: Vec::new(),
                paths,
            };
            let _ = this.update_in(cx, |s, window, cx| {
                s.stage_pasted_images(&pasted, window, cx);
            });
        })
        .detach();
    }

    /// Workspace entries dragged from this Cloud Machine's file browser become
    /// atomic inline `@relative/path` mentions in the prompt; drags from other
    /// machines or local folders are refused with a subtle status notice.
    fn drop_resources(&mut self, drag: &ResourceDrag, window: &mut Window, cx: &mut Context<Self>) {
        let (snapshot, _, view) = self.read(cx);
        if snapshot.is_teammate_task() || view.composer_disabled {
            return;
        }
        let target_project = self.chat.hub().project();
        match drag.cloud_project_id() {
            Some(project_id) if project_id == target_project => {}
            None if drag.workspace.is_none() => {
                self.drop_notice = Some(t("agent.reference.resourceUnavailable").into());
                cx.notify();
                return;
            }
            _ => {
                self.drop_notice = Some(t("agent.reference.workspaceMismatch").into());
                cx.notify();
                return;
            }
        }
        let rel_paths = drag.relative_paths();
        if rel_paths.is_empty() {
            self.drop_notice = Some(t("agent.reference.resourceUnavailable").into());
            cx.notify();
            return;
        }
        let single_dir = rel_paths.len() == 1 && !drag.single_file;
        let mut added = false;
        for rel in rel_paths {
            let already = self
                .draft_references
                .iter()
                .any(|reference| reference.relative_path.as_deref() == Some(rel.as_str()));
            if already {
                continue;
            }
            let id = format!("cloud-ref-{}", self.next_ref_id);
            self.next_ref_id += 1;
            let display_name = rel
                .rsplit('/')
                .next()
                .filter(|name| !name.is_empty())
                .unwrap_or(&rel)
                .to_owned();
            self.draft_references.push(DraftReference {
                id,
                kind: ReferenceKind::WorkspaceEntry,
                entry_type: Some(if single_dir {
                    EntryType::Directory
                } else {
                    EntryType::File
                }),
                relative_path: Some(rel),
                display_name,
                status: ReferenceStatus::Ready,
                ..Default::default()
            });
            added = true;
        }
        self.drop_notice = None;
        if added {
            self.on_state_change(window, cx);
        } else {
            cx.notify();
        }
        self.focus_composer(window, cx);
    }

    /// The composer's requests the hosted Agent takes: its draft, visibility
    /// toggle (empty Team Cloud drafts), send, and stop.
    fn composer_event(
        &mut self,
        event: &ComposerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ComposerEvent::DraftChanged {
                text,
                mentions,
                removed,
            } => {
                self.draft_mentions = mentions.clone();
                if !removed.is_empty() {
                    self.draft_references
                        .retain(|reference| !removed.contains(&reference.id));
                    for id in removed {
                        self.draft_images.remove(id);
                        self.draft_previews.remove(id);
                    }
                }
                self.drop_notice = None;
                self.chat.set_draft(text.clone());
                self.schedule_typing_wake(text, window, cx);
            }
            ComposerEvent::RemoveReference(id) => {
                self.draft_references.retain(|r| r.id != *id);
                self.draft_images.remove(id);
                self.draft_previews.remove(id);
                self.drop_notice = None;
                self.on_state_change(window, cx);
            }
            ComposerEvent::Paste(pasted) => self.stage_pasted_images(pasted, window, cx),
            ComposerEvent::PickFiles => self.pick_images(window, cx),
            ComposerEvent::Submit => self.submit(window, cx),
            ComposerEvent::Stop => {
                if self.byo_active_run_id.is_some() {
                    self.stop_personal_byo(window, cx);
                } else {
                    self.chat.stop();
                }
            }
            ComposerEvent::SetShared(shared) => self.chat.set_shared(*shared),
            _ => {}
        }
        cx.notify();
    }

    /// Debounced Typing-Intent compute pre-warm (`src/app/ARCHITECTURE.md` §1):
    /// empty focus or backspacing to empty never wakes a sleeping sandbox, while
    /// typing real text quietly warms compute behind user typing latency.
    fn schedule_typing_wake(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Personal BYO conversations run inside the user's own Personal Agent
        // VM, never the Hosted Cloud sandbox — typing must not wake Hosted compute.
        if self.is_personal_byo() || self.active_byo_cli(cx).is_some() {
            self.typing_wake_task = None;
            return;
        }
        if self.chat.hub().has_workbench() {
            self.typing_wake_task = None;
            self.typing_wake_emitted = false;
            return;
        }
        if text.trim().is_empty() {
            self.typing_wake_task = None;
            return;
        }
        if self.typing_wake_emitted || self.typing_wake_task.is_some() {
            return;
        }
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(TYPING_WAKE_DEBOUNCE).await;
            let _ = this.update(cx, |s, cx| {
                s.typing_wake_task = None;
                let draft = s.chat.snapshot().draft;
                if !draft.trim().is_empty() && !s.chat.hub().has_workbench() {
                    s.typing_wake_emitted = true;
                    cx.emit(ConversationEvent::ComputeIntent { submit: false });
                }
            });
        });
        self.typing_wake_task = Some(task);
    }

    /// `controller.approve(approval.requestId, decision === "accept")`.
    fn dock_event(&mut self, event: &DockEvent, cx: &mut Context<Self>) {
        if let DockEvent::Approve {
            request_id,
            decision,
        } = event
        {
            self.chat.approve(request_id.clone(), *decision == "accept");
        }
        cx.notify();
    }

    /// Maps started Team Cloud task metadata into the shared [`TaskBar`].
    /// Empty Team Cloud drafts place their visibility toggle inside the shared
    /// composer toolbar (matching the New Chat Launcher), so no top bar shows
    /// until the first run begins.
    fn build_task_bar(&self, chat: &CloudAgentState) -> Option<AnyElement> {
        let is_empty_draft = chat.session_id.is_none() && chat.runs.is_empty() && !chat.submitting;
        let is_shared = chat.is_shared();
        let is_team_context = chat.team_machine || is_shared || chat.is_teammate_task();
        if !is_team_context || is_empty_draft {
            return None;
        }
        let status = match chat.task_status() {
            CloudTaskStatus::Draft => TaskBarStatus::Draft,
            CloudTaskStatus::Running => TaskBarStatus::Running,
            CloudTaskStatus::WaitingApproval => TaskBarStatus::WaitingApproval,
            CloudTaskStatus::Done => TaskBarStatus::Done,
            CloudTaskStatus::Failed => TaskBarStatus::Failed,
        };
        let visibility = if is_shared {
            TaskVisibility::TeamVisible
        } else {
            TaskVisibility::Private
        };
        let owner = chat.is_teammate_task().then(|| {
            let display_name = chat
                .owner_display_name()
                .unwrap_or_else(|| t("cloud.agent.sender.teammate").to_owned());
            let tone_key = chat
                .owner_user_id
                .clone()
                .unwrap_or_else(|| display_name.clone());
            TaskOwner {
                display_name,
                tone_key,
            }
        });
        Some(
            TaskBar::new(status, visibility)
                .owner(owner)
                .into_any_element(),
        )
    }

    /// Maps teammate read-only task actions onto the shared [`ReadOnlyTaskDock`].
    fn build_readonly_dock(&self, chat: &CloudAgentState, cx: &mut Context<Self>) -> AnyElement {
        let taking_over = chat.resolving.as_deref() == Some("takeover");
        let owner_name = chat.owner_display_name();
        let avatar_label = owner_name
            .as_deref()
            .unwrap_or_else(|| t("cloud.agent.sender.teammate"));
        let tone_key = chat
            .owner_user_id
            .as_deref()
            .unwrap_or(avatar_label)
            .to_owned();
        let task_title = self
            .last_presentation
            .as_ref()
            .map(|p| p.title.clone())
            .filter(|t| !t.trim().is_empty())
            .or_else(|| {
                chat.runs
                    .first()
                    .map(|r| r.prompt.chars().take(80).collect::<String>())
                    .filter(|t| !t.trim().is_empty())
            })
            .unwrap_or_else(|| t("agent.header.newChat").to_owned());
        let fork_owner = owner_name.clone();
        let weak_fork = cx.weak_entity();
        let weak_takeover = cx.weak_entity();

        ReadOnlyTaskDock::new(
            owner_name,
            tone_key,
            taking_over,
            move |_, cx| {
                let _ = weak_fork.update(cx, |_, cx| {
                    cx.emit(ConversationEvent::ForkTask {
                        title: task_title.clone(),
                        owner_name: fork_owner.clone(),
                    });
                });
            },
            move |_, cx| {
                let _ = weak_takeover.update(cx, |s, _| {
                    s.chat.takeover_task();
                });
            },
        )
        .into_any_element()
    }

    /// Maps hosted dock banners + footer (read-only dock or shared composer)
    /// for [`ChatSessionShell`].
    fn build_dock(
        &self,
        chat: &CloudAgentState,
        view: &AgentChatViewModel,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, AnyElement) {
        if chat.is_teammate_task() {
            return (Vec::new(), self.build_readonly_dock(chat, cx));
        }
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let m = theme::ty();
        let mut banners: Vec<AnyElement> = Vec::new();
        if let Some(name) = chat.taken_over_notice.as_deref() {
            let label = tf(
                "cloud.agent.task.tookOverNotice",
                &[("name", Arg::Text(bidi_isolate(name)))],
            );
            banners.push(
                div()
                    .debug_selector(|| "hosted-task-handoff-notice".into())
                    .w_full()
                    .pb(px(2.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .text_size(px(m.left.meta))
                            .line_height(px(m.right.meta_line_height))
                            .text_color(a.text_subtle)
                            .child(label),
                    )
                    .into_any_element(),
            );
        }
        if let Some(notice) = self.drop_notice.clone() {
            banners.push(
                div()
                    .debug_selector(|| "hosted-drop-notice".into())
                    .w_full()
                    .pb(px(2.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .text_size(px(m.left.meta))
                            .line_height(px(m.right.meta_line_height))
                            .text_color(a.text_subtle)
                            .child(notice),
                    )
                    .into_any_element(),
            );
        }
        if chat.waking_compute {
            banners.push(
                div()
                    .debug_selector(|| "hosted-waking-compute-notice".into())
                    .w_full()
                    .pb(px(2.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .text_size(px(m.left.meta))
                            .line_height(px(m.right.meta_line_height))
                            .text_color(a.text_subtle)
                            .child(t("cloud.loading.startingWorkspace")),
                    )
                    .into_any_element(),
            );
        }
        if view.approval.is_some() || view.question.is_some() {
            banners.push(self.docks.clone().into_any_element());
        }
        if !self.notices.read(cx).is_empty() {
            banners.push(self.notices.clone().into_any_element());
        }
        (banners, self.composer.clone().into_any_element())
    }

    /// Maps hosted reconnecting, error diagnostics, and exceptional run states
    /// onto the shared [`StatusCard`] and [`reconnecting_notice`].
    fn build_status_items(
        &mut self,
        chat: &CloudAgentState,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let mut items: Vec<AnyElement> = Vec::new();

        if chat.reconnecting {
            items.push(reconnecting_notice(cx));
        }
        if let Some(error) = chat.error.clone() {
            let diagnostics = error_diagnostic_lines(chat, error);
            let weak = cx.weak_entity();
            let retry = agent_button(
                "hosted-retry",
                t("common.action.retry").into(),
                ButtonTone::Secondary,
                false,
                &a,
            )
            .on_click(cx.listener(|s, _, _, _| s.chat.retry()));
            items.push(
                StatusCard::new(t(error_label_key(chat.error_status, chat.error_code)))
                    .tone(StatusTone::Blocking)
                    .diagnostics(Some(DiagnosticsBlock {
                        id: "hosted-diagnostics".into(),
                        selector: Some("hosted-diagnostics".into()),
                        open: self.diagnostics_open,
                        lines: diagnostics,
                        on_toggle: Rc::new(move |_, cx| {
                            let _ = weak.update(cx, |s, cx| {
                                s.diagnostics_open = !s.diagnostics_open;
                                cx.notify();
                            });
                        }),
                    }))
                    .actions(vec![retry.into_any_element()])
                    .into_any_element(),
            );
        }
        if let Some(error) = self.byo_error.clone() {
            let dismiss = agent_button(
                "byo-error-dismiss",
                t("cloud.personalAgent.cancelAuth").into(),
                ButtonTone::Secondary,
                false,
                &a,
            )
            .on_click(cx.listener(|s, _, _, cx| {
                s.byo_error = None;
                cx.notify();
            }));
            items.push(
                StatusCard::new(error)
                    .tone(StatusTone::Blocking)
                    .actions(vec![dismiss.into_any_element()])
                    .into_any_element(),
            );
        }
        if let Some(state) = exceptional_state(chat) {
            let mut card =
                StatusCard::new(t(&format!("cloud.agent.{state}"))).tone(StatusTone::Neutral);
            if let Some(code) = chat.runs.last().and_then(|run| run.snapshot.code.clone()) {
                card = card.description(format!("{}: {code}", t("agent.header.diagnostics")));
            }
            items.push(card.into_any_element());
        }
        items
    }
}

impl Render for CloudAgentConversation {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (snapshot, _, view) = self.read(cx);
        let header = self.build_task_bar(&snapshot);
        let status_items = if view.show_status {
            self.build_status_items(&snapshot, cx)
        } else {
            Vec::new()
        };
        let empty = view.show_ready_empty_state.then(|| {
            div()
                .debug_selector(|| "agent-empty-state".into())
                .absolute()
                .inset_0()
                .child(self.empty_state.clone())
                .into_any_element()
        });
        let (dock_banners, footer) = self.build_dock(&snapshot, &view, cx);

        ChatSessionShell::new(self.transcript.clone())
            .header(header)
            .status_items(status_items)
            .empty_state(empty)
            .dock_banners(dock_banners)
            .footer(Some(footer))
            .build(cx)
            .on_action(cx.listener(|s, _: &SubmitPrompt, window, cx| s.submit(window, cx)))
            .on_drop(
                cx.listener(|s, drag: &ResourceDrag, window, cx| {
                    s.drop_resources(drag, window, cx)
                }),
            )
    }
}

/// Projects one live [`RemoteByoUpdate`] into a synthetic Cloud [`Run`] so
/// streaming deltas, structured tool cards, errors, and provider session ids
/// render incrementally inside the shared Cloud transcript.
fn apply_byo_stream_update(
    run: &mut Run,
    byo_error: &mut Option<String>,
    update: RemoteByoUpdate,
) -> Option<String> {
    match update {
        RemoteByoUpdate::SessionReady {
            provider_session_id,
        } => Some(provider_session_id),
        RemoteByoUpdate::AssistantDelta(delta) => {
            let text = run.snapshot.text.get_or_insert_with(String::new);
            text.push_str(&delta);
            None
        }
        RemoteByoUpdate::AssistantCompleted(text) => {
            if !text.is_empty() {
                run.snapshot.text = Some(text);
            }
            None
        }
        RemoteByoUpdate::ToolStarted {
            call_id,
            name,
            input,
        } => {
            let tools = run.tools.get_or_insert_with(Vec::new);
            if let Some(existing) = tools.iter_mut().find(|t| t.call_id == call_id) {
                if !name.is_empty() {
                    existing.name = name;
                }
                if !input.is_null() {
                    existing.input = input;
                }
                if existing.state != "completed" {
                    existing.state = "executing".to_owned();
                }
            } else {
                tools.push(Tool {
                    call_id,
                    name,
                    input,
                    state: "executing".to_owned(),
                    result: None,
                });
            }
            None
        }
        RemoteByoUpdate::ToolCompleted {
            call_id,
            name,
            output,
            is_error,
        } => {
            let tools = run.tools.get_or_insert_with(Vec::new);
            let result = Some(ToolResult {
                content: output
                    .map(|text| vec![serde_json::json!({ "type": "text", "text": text })])
                    .unwrap_or_default(),
                is_error,
                details: None,
            });
            if let Some(existing) = tools.iter_mut().find(|t| t.call_id == call_id) {
                existing.state = "completed".to_owned();
                existing.result = result;
            } else {
                tools.push(Tool {
                    call_id,
                    name,
                    input: serde_json::Value::Null,
                    state: "completed".to_owned(),
                    result,
                });
            }
            None
        }
        RemoteByoUpdate::Completed {
            text,
            provider_session_id,
        } => {
            run.state = "succeeded".to_owned();
            if !text.is_empty() || run.snapshot.text.as_deref().is_none_or(str::is_empty) {
                run.snapshot.text = Some(text);
            }
            provider_session_id
        }
        RemoteByoUpdate::Stopped {
            text,
            provider_session_id,
        } => {
            run.state = "stopped".to_owned();
            if !text.is_empty() {
                run.snapshot.text = Some(text);
            }
            provider_session_id
        }
        RemoteByoUpdate::Failed {
            message,
            partial_text,
            provider_session_id,
        } => {
            run.state = "failed".to_owned();
            if !partial_text.trim().is_empty() {
                run.snapshot.text = Some(partial_text);
            } else {
                run.snapshot.text = Some(message.clone());
            }
            *byo_error = Some(message);
            provider_session_id
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::project_cloud_agent_runs;
    use super::*;
    use core::prelude::v1::test;
    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    #[test]
    fn error_label_only_reports_busy_for_agent_session_busy() {
        assert_eq!(
            error_label_key(Some(409), Some("agent_session_busy")),
            "cloud.agent.busy"
        );
        assert_eq!(
            error_label_key(Some(409), Some("agent_model_unconfigured")),
            "native.cloudAgent.modelUnconfigured"
        );
        assert_eq!(
            error_label_key(Some(409), Some("project_agent_not_ready")),
            "native.cloudAgent.projectNotReady"
        );
        assert_eq!(
            error_label_key(Some(409), Some("agent_unavailable")),
            "native.cloudAgent.unavailable"
        );
        assert_eq!(
            error_label_key(Some(409), Some("workbench_not_running")),
            "native.cloudAgent.workspaceChanged"
        );
        assert_eq!(
            error_label_key(Some(503), Some("managed_agent_inference_disabled")),
            "native.cloudAgent.serviceUnavailable"
        );
        // An unknown HTTP 409 must never falsely claim an active task.
        assert_eq!(
            error_label_key(Some(409), None),
            "native.cloudAgent.conflict"
        );
        assert_eq!(
            error_label_key(Some(409), Some("unknown_conflict")),
            "native.cloudAgent.conflict"
        );
    }

    #[test]
    fn diagnostics_surface_status_code_and_request_id() {
        let state = CloudAgentState {
            error_status: Some(409),
            error_code: Some("agent_model_unconfigured"),
            error_request_id: Some("req-xyz".into()),
            ..Default::default()
        };
        assert_eq!(
            error_diagnostic_lines(&state, "The service rejected this request.".into()),
            vec![
                "HTTP 409 · agent_model_unconfigured".to_owned(),
                "Request ID: req-xyz".to_owned(),
                "The service rejected this request.".to_owned(),
            ]
        );
    }

    // ----------------------------------------------------- approvals
    use crate::cloud::auth::Cancellation;
    use crate::cloud::auth::model::ApiRequest;
    use crate::features::cloud::agent::Hub;
    use crate::wake::Wake;
    use crate::workspace::cloud::agent::{Client, Error, Event, Transport};
    use serde_json::{Value, json};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    /// A Cloud whose run waits for approval of one `bash` call.
    #[derive(Default)]
    struct Waiting {
        /// The approval requests received: path and body.
        approvals: Mutex<Vec<(String, Value)>>,
        /// Refuse approvals with HTTP 403.
        refuse: AtomicBool,
        decided: AtomicBool,
    }
    impl Waiting {
        fn run(&self, request: &str) -> Value {
            let decided = self.decided.load(Ordering::SeqCst);
            json!({"id": "run-1", "project_id": "project-a", "workbench_id": "wb-1",
                "agent_id": "agent-1", "session_id": "session-1", "request_id": request,
                "prompt": "Clean the build folder",
                "state": if decided { "running" } else { "waiting_approval" },
                "sequence": if decided { 4 } else { 2 }, "snapshot": {"text": "Working"},
                "tools": [{"call_id": "call-1", "name": "bash",
                    "input": {"command": "rm -r build"},
                    "state": if decided { "approved" } else { "waiting" }}],
                "created_at": "2026-11-01T00:00:00Z", "updated_at": "2026-11-01T00:00:00Z"})
        }
    }
    impl Transport for Waiting {
        fn request(&self, request: ApiRequest) -> Result<Value, Error> {
            if request.path.contains("/approvals/") {
                self.approvals.lock().unwrap().push((
                    request.path.clone(),
                    request.body.clone().unwrap_or_default(),
                ));
                if self.refuse.load(Ordering::SeqCst) {
                    return Err(Error {
                        status: Some(403),
                        code: None,
                        request_id: Some("req-403".into()),
                        unknown: false,
                        message: "Only the person who asked can approve.".into(),
                    });
                }
                self.decided.store(true, Ordering::SeqCst);
            }
            let id = request
                .body
                .as_ref()
                .and_then(|b| b["request_id"].as_str().map(str::to_owned))
                .unwrap_or_else(|| "req".into());
            Ok(self.run(&id))
        }
        fn events(&self, _: &str, _: u64, _: &Cancellation) -> Result<Vec<Event>, Error> {
            std::thread::sleep(std::time::Duration::from_millis(20));
            Ok(vec![])
        }
    }

    type Fixture<'a> = (
        Entity<CloudAgentConversation>,
        Arc<Waiting>,
        tempfile::TempDir,
        &'a mut VisualTestContext,
    );
    fn settle(
        cx: &mut VisualTestContext,
        what: &str,
        ready: &dyn Fn(&mut VisualTestContext) -> bool,
    ) {
        // Generous: coverage instrumentation on shared CI runners is slow.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !ready(cx) {
            cx.run_until_parked();
            assert!(
                std::time::Instant::now() < deadline,
                "{what} did not settle"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    /// A hosted conversation whose submitted prompt is waiting for approval.
    fn waiting(cx: &mut TestAppContext, refuse: bool) -> Fixture<'_> {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        crate::localization::set_current("en");
        let cloud = Arc::new(Waiting::default());
        cloud.refuse.store(refuse, Ordering::SeqCst);
        let dir = tempfile::tempdir().unwrap();
        let hub = Hub::new(
            Client::new(cloud.clone(), "project-a".into(), "wb-1".into()),
            "puppyone-cloud://test/approvals".into(),
            dir.path().to_path_buf(),
            Box::new(|| {}),
        );
        let (wake, changes) = Wake::channel();
        let controller = CloudAgentController::new(hub, "tab:0", None, wake).unwrap();
        let (conversation, cx) = cx.add_window_view(|window, cx| {
            CloudAgentConversation::new(controller, changes, window, cx)
        });
        conversation.update(cx, |c, _| c.chat().submit("Clean the build folder".into()));
        let watched = conversation.clone();
        // Ready means drawn: the state can hold the approval a frame before
        // the dock that offers it is laid out.
        settle(cx, "the approval", &move |cx| {
            let state = watched.read_with(cx, |c, _| c.chat().snapshot());
            if project_cloud_agent_runs(&state.runs).approvals.is_empty() {
                return false;
            }
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.debug_bounds("agent-approval:accept").is_some()
                && cx.debug_bounds("agent-approval:decline").is_some()
        });
        (conversation, cloud, dir, cx)
    }
    fn press(cx: &mut VisualTestContext, decision: &'static str) {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let at = cx
            .debug_bounds(decision)
            .unwrap_or_else(|| panic!("{decision} is offered"))
            .center();
        cx.simulate_click(at, Modifiers::default());
    }

    /// A run waiting for approval shows the waiting call in the shared
    /// approval dock; Allow sends the person's decision for that exact run
    /// and call, once, and the run goes on.
    #[gpui::test]
    fn a_waiting_run_shows_its_call_and_allow_sends_the_decision(cx: &mut TestAppContext) {
        let (conversation, cloud, _dir, cx) = waiting(cx, false);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("agent-approval-title:bash").is_some());
        assert!(cx.debug_bounds("agent-approval:decline").is_some());
        assert!(cx.debug_bounds("agent-approval:accept").is_some());
        assert!(
            cx.debug_bounds("agent-approval-status:Needs your approval")
                .is_some()
        );
        assert!(
            cloud.approvals.lock().unwrap().is_empty(),
            "nothing before the click"
        );
        press(cx, "agent-approval:accept");
        settle(cx, "the decision", &|_| {
            !cloud.approvals.lock().unwrap().is_empty()
        });
        let sent = cloud.approvals.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, "/agents/runs/run-1/approvals/call-1");
        assert_eq!(sent[0].1["allow"], true);
        assert!(
            sent[0].1["decision_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty())
        );
        // The run moved on: the dock is gone and nothing was asked twice.
        settle(cx, "the dock leaving", &|cx| {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.debug_bounds("agent-approval:accept").is_none()
        });
        assert_eq!(cloud.approvals.lock().unwrap().len(), 1);
        assert_eq!(
            conversation.read_with(cx, |c, _| c.chat().snapshot().error),
            None
        );
    }

    /// Deny sends `allow: false` for the same call.
    #[gpui::test]
    fn deny_sends_the_refusal_for_the_waiting_call(cx: &mut TestAppContext) {
        let (_conversation, cloud, _dir, cx) = waiting(cx, false);
        press(cx, "agent-approval:decline");
        settle(cx, "the decision", &|_| {
            !cloud.approvals.lock().unwrap().is_empty()
        });
        let sent = cloud.approvals.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, "/agents/runs/run-1/approvals/call-1");
        assert_eq!(sent[0].1["allow"], false);
    }

    /// A refused decision (only the submitter may decide) is reported and
    /// the call keeps waiting: the dock stays so the person can try again.
    #[gpui::test]
    fn a_refused_decision_is_reported_and_the_call_keeps_waiting(cx: &mut TestAppContext) {
        let (conversation, cloud, _dir, cx) = waiting(cx, true);
        press(cx, "agent-approval:accept");
        settle(cx, "the refusal", &|cx| {
            conversation.read_with(cx, |c, _| {
                let state = c.chat().snapshot();
                state.error_status == Some(403) && state.resolving.is_none()
            })
        });
        let state = conversation.read_with(cx, |c, _| c.chat().snapshot());
        assert_eq!(state.error_request_id.as_deref(), Some("req-403"));
        assert_eq!(cloud.approvals.lock().unwrap().len(), 1);
        assert_eq!(
            project_cloud_agent_runs(&state.runs).approvals.len(),
            1,
            "the call is still waiting"
        );
        assert_eq!(
            error_label_key(state.error_status, state.error_code),
            "cloud.agent.permissionDenied"
        );
        assert!(cx.debug_bounds("agent-approval:accept").is_some());
        // Trying again sends the same decision again.
        press(cx, "agent-approval:accept");
        settle(cx, "the retry", &|_| {
            cloud.approvals.lock().unwrap().len() == 2
        });
        let sent = cloud.approvals.lock().unwrap().clone();
        assert_eq!(sent[0].1["decision_id"], sent[1].1["decision_id"]);
    }

    #[gpui::test]
    fn empty_hosted_chat_toggles_between_private_and_team_channel(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        crate::localization::set_current("en");
        let dir = tempfile::tempdir().unwrap();
        let cloud = Arc::new(Waiting::default());
        let hub = Hub::new_with_user(
            Client::new(cloud, "project-a".into(), "wb-1".into()),
            "puppyone-cloud://api/user-bob/project-a/root/".into(),
            dir.path().to_path_buf(),
            Some("user-bob".into()),
            Box::new(|| {}),
        );
        hub.set_team_machine(true);
        let (wake, changes) = Wake::channel();
        let chat =
            CloudAgentController::new_with_shared(hub, "empty-tab", None, true, wake).unwrap();
        let (conversation, cx) =
            cx.add_window_view(|window, cx| CloudAgentConversation::new(chat, changes, window, cx));
        settle(cx, "empty hosted chat ready", &|cx| {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.debug_bounds("hosted-channel-private").is_some()
                && cx.debug_bounds("hosted-channel-team").is_some()
        });
        assert!(conversation.read_with(cx, |c, _| c.chat().snapshot().is_shared()));

        press(cx, "hosted-channel-private");
        settle(cx, "private toggled on", &|cx| {
            !conversation.read_with(cx, |c, _| c.chat().snapshot().is_shared())
        });
        press(cx, "hosted-channel-team");
        settle(cx, "team visible toggled back on", &|cx| {
            conversation.read_with(cx, |c, _| c.chat().snapshot().is_shared())
        });
    }

    #[gpui::test]
    fn personal_cloud_empty_chat_hides_visibility_toggle(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        crate::localization::set_current("en");
        let dir = tempfile::tempdir().unwrap();
        let cloud = Arc::new(Waiting::default());
        let hub = Hub::new_with_user(
            Client::new(cloud, "project-personal".into(), "wb-1".into()),
            "puppyone-cloud://api/user-bob/project-personal/root/".into(),
            dir.path().to_path_buf(),
            Some("user-bob".into()),
            Box::new(|| {}),
        );
        // Personal Cloud Computer: team_machine stays false.
        let (wake, changes) = Wake::channel();
        let chat = CloudAgentController::new(hub, "personal-tab", None, wake).unwrap();
        let (_conversation, cx) =
            cx.add_window_view(|window, cx| CloudAgentConversation::new(chat, changes, window, cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("hosted-channel-team").is_none());
        assert!(cx.debug_bounds("hosted-channel-private").is_none());
    }

    #[derive(Default)]
    struct TeammateTaskCloud {
        takeover_calls: Mutex<Vec<String>>,
        taken_over: AtomicBool,
    }
    impl Transport for TeammateTaskCloud {
        fn request(&self, request: ApiRequest) -> Result<Value, Error> {
            if request.path.ends_with("/takeover") {
                self.takeover_calls.lock().unwrap().push(request.path);
                self.taken_over.store(true, Ordering::SeqCst);
                return Ok(json!({
                    "id": "session-team-1",
                    "agent_id": "agent-1",
                    "title": "Q2 report",
                    "mode": "cloud_pi",
                    "visibility": "project",
                    "owner_user_id": "user-bob",
                    "owner_name": "Bob",
                    "updated_at": "2026-12-04T01:05:00Z"
                }));
            }
            if request.path.ends_with("/runs") {
                let owner_id = if self.taken_over.load(Ordering::SeqCst) {
                    "user-bob"
                } else {
                    "user-alice"
                };
                let owner_name = if self.taken_over.load(Ordering::SeqCst) {
                    "Bob"
                } else {
                    "Alice"
                };
                return Ok(json!({
                    "data": [{
                        "id": "run-1",
                        "project_id": "project-team",
                        "workbench_id": "wb-1",
                        "agent_id": "agent-1",
                        "session_id": "session-team-1",
                        "request_id": "req-1",
                        "user_id": "user-alice",
                        "sender_name": "Alice",
                        "session_visibility": "project",
                        "session_owner_user_id": owner_id,
                        "session_owner_name": owner_name,
                        "prompt": "Draft the Q2 report",
                        "state": "completed",
                        "sequence": 2,
                        "snapshot": {"text": "Here is the Q2 summary."},
                        "tools": [],
                        "created_at": "2026-12-04T01:00:00Z",
                        "updated_at": "2026-12-04T01:01:00Z"
                    }]
                }));
            }
            Ok(json!({}))
        }
        fn events(&self, _: &str, _: u64, _: &Cancellation) -> Result<Vec<Event>, Error> {
            std::thread::sleep(std::time::Duration::from_millis(20));
            Ok(vec![])
        }
    }

    #[gpui::test]
    fn teammate_task_shows_readonly_dock_and_takeover_unlocks_composer(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        crate::localization::set_current("en");
        let dir = tempfile::tempdir().unwrap();
        let cloud = Arc::new(TeammateTaskCloud::default());
        let hub = Hub::new_with_user(
            Client::new(cloud.clone(), "project-team".into(), "wb-1".into()),
            "puppyone-cloud://api/user-bob/project-team/root/".into(),
            dir.path().to_path_buf(),
            Some("user-bob".into()),
            Box::new(|| {}),
        );
        hub.set_team_machine(true);
        let session = crate::workspace::cloud::agent::Session {
            id: "session-team-1".into(),
            agent_id: "agent-1".into(),
            title: Some("Q2 report".into()),
            mode: "cloud_pi".into(),
            visibility: Some("project".into()),
            owner_user_id: Some("user-alice".into()),
            owner_name: Some("Alice".into()),
            updated_at: "2026-12-04T01:01:00Z".into(),
        };
        let (wake, changes) = Wake::channel();
        let chat =
            CloudAgentController::new_with_shared(hub, "team-tab", Some(session), true, wake)
                .unwrap();
        let (conversation, cx) =
            cx.add_window_view(|window, cx| CloudAgentConversation::new(chat, changes, window, cx));
        settle(cx, "teammate read-only dock ready", &|cx| {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.debug_bounds("hosted-readonly-dock").is_some()
                && cx.debug_bounds("hosted-task-owner").is_some()
                && cx.debug_bounds("hosted-task-fork").is_some()
                && cx.debug_bounds("hosted-task-takeover").is_some()
        });
        assert!(conversation.read_with(cx, |c, _| c.chat().snapshot().is_teammate_task()));

        press(cx, "hosted-task-takeover");
        settle(cx, "takeover unlocks composer", &|cx| {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            !conversation.read_with(cx, |c, _| c.chat().snapshot().is_teammate_task())
                && cx.debug_bounds("hosted-readonly-dock").is_none()
                && cx.debug_bounds("hosted-task-handoff-notice").is_some()
        });
        assert_eq!(
            cloud.takeover_calls.lock().unwrap().as_slice(),
            &["/agents/sessions/session-team-1/takeover"]
        );
    }

    #[gpui::test]
    fn cloud_session_shares_chat_shell_geometry_and_capability_composer_slots(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        crate::localization::set_current("en");
        let dir = tempfile::tempdir().unwrap();
        let cloud = Arc::new(Waiting::default());
        let hub = Hub::new_with_user(
            Client::new(cloud, "project-team".into(), "wb-1".into()),
            "puppyone-cloud://api/user-bob/project-team/root/".into(),
            dir.path().to_path_buf(),
            Some("user-bob".into()),
            Box::new(|| {}),
        );
        hub.set_team_machine(true);
        let (wake, changes) = Wake::channel();
        let chat =
            CloudAgentController::new_with_shared(hub, "parity-tab", None, true, wake).unwrap();
        let (_conversation, cx) =
            cx.add_window_view(|window, cx| CloudAgentConversation::new(chat, changes, window, cx));
        cx.simulate_resize(gpui::size(px(640.), px(720.)));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let panel = cx
            .debug_bounds("agent-chat-panel")
            .expect("Cloud renders inside shared ChatSessionShell");
        let dock = cx
            .debug_bounds("agent-dock")
            .expect("Cloud renders inside shared ChatSessionShell dock");
        let composer = cx
            .debug_bounds("agent-composer-input")
            .expect("Cloud renders shared ComposerView");
        // Narrow viewport (< 680 + 48): composer sits strictly inside the shared 24px gutter
        // and 20px bottom dock padding (identical to Local AgentChatTabPanel).
        assert!(
            f32::from(composer.origin.x - dock.origin.x)
                >= crate::features::chat_session::CHAT_GUTTER - 1.,
            "Cloud composer must use shared CHAT_GUTTER ({}px), got composer={composer:?} dock={dock:?}",
            crate::features::chat_session::CHAT_GUTTER
        );
        assert!(
            f32::from(panel.bottom() - composer.bottom())
                >= crate::features::chat_session::DOCK_BOTTOM_PADDING,
            "Cloud composer must use shared DOCK_BOTTOM_PADDING ({}px), got panel={panel:?} composer={composer:?}",
            crate::features::chat_session::DOCK_BOTTOM_PADDING
        );
        // Capability-driven composer: interactive Cloud Agent picker (Hosted + Personal BYO)
        // sits beside Send, and Team Cloud draft toggle sits inside toolbar.
        assert!(
            cx.debug_bounds("cloud-chat-agent-picker:Puppyone Agent")
                .is_some(),
            "Cloud composer renders interactive Cloud Agent picker beside Send"
        );
        assert!(
            cx.debug_bounds("hosted-channel-team").is_some()
                && cx.debug_bounds("hosted-channel-private").is_some(),
            "Empty Team Cloud draft renders VisibilityToggle inside composer toolbar"
        );
    }

    #[gpui::test]
    fn cloud_conversation_stages_pasted_png_images_and_enforces_limit(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let cloud = Arc::new(Waiting::default());
        let hub = Hub::new_with_user(
            Client::new(cloud, "project-img".into(), "wb-1".into()),
            "puppyone-cloud://api/user-bob/project-img/root/".into(),
            dir.path().to_path_buf(),
            Some("user-bob".into()),
            Box::new(|| {}),
        );
        let (wake, changes) = Wake::channel();
        let chat =
            CloudAgentController::new_with_shared(hub, "img-tab", None, false, wake).unwrap();
        let (conversation, cx) =
            cx.add_window_view(|window, cx| CloudAgentConversation::new(chat, changes, window, cx));
        cx.run_until_parked();

        let mut png = Vec::new();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([0x10, 0x80, 0xF0, 0xFF]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encode png");

        // Paste 5 images -> first 4 stage cleanly, 5th surfaces limit notice.
        let pasted = crate::ui::form_input::PastedFiles {
            images: (0..5)
                .map(|_| Image::from_bytes(ImageFormat::Png, png.clone()))
                .collect(),
            paths: Vec::new(),
        };
        conversation.update_in(cx, |s, window, cx| {
            s.stage_pasted_images(&pasted, window, cx);
            assert_eq!(s.draft_images.len(), 4);
            assert_eq!(s.draft_previews.len(), 4);
            assert!(s.drop_notice.is_some());
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            cx.debug_bounds("agent-attachment:pasted-image-1.png:ready")
                .is_some(),
            "staged Cloud image renders on shared 40px visual attachment shelf"
        );
    }

    #[test]
    fn apply_byo_stream_update_streams_deltas_tool_cards_and_terminal_states() {
        let mut run = Run {
            id: "byo-1".into(),
            project_id: "proj-1".into(),
            workbench_id: None,
            agent_id: "codex".into(),
            session_id: "sess-1".into(),
            user_id: Some("user-1".into()),
            sender_name: None,
            sender_avatar_url: None,
            session_visibility: None,
            session_owner_user_id: None,
            session_owner_name: None,
            request_id: "byo-1".into(),
            prompt: "Inspect repo".into(),
            state: "running".into(),
            sequence: 1,
            stop_requested: false,
            snapshot: RunSnapshot {
                text: Some(String::new()),
                code: None,
            },
            publication: None,
            tools: Some(Vec::new()),
            created_at: String::new(),
            updated_at: String::new(),
        };
        let mut byo_error = None;

        let sid = apply_byo_stream_update(
            &mut run,
            &mut byo_error,
            RemoteByoUpdate::SessionReady {
                provider_session_id: "thr-123".into(),
            },
        );
        assert_eq!(sid.as_deref(), Some("thr-123"));

        apply_byo_stream_update(
            &mut run,
            &mut byo_error,
            RemoteByoUpdate::ToolStarted {
                call_id: "c1".into(),
                name: "command".into(),
                input: serde_json::json!({"command": "ls"}),
            },
        );
        assert_eq!(run.tools.as_ref().unwrap().len(), 1);
        assert_eq!(run.tools.as_ref().unwrap()[0].state, "executing");

        apply_byo_stream_update(
            &mut run,
            &mut byo_error,
            RemoteByoUpdate::ToolCompleted {
                call_id: "c1".into(),
                name: "command".into(),
                output: Some("README.md".into()),
                is_error: false,
            },
        );
        assert_eq!(run.tools.as_ref().unwrap()[0].state, "completed");
        assert!(run.tools.as_ref().unwrap()[0].result.is_some());

        apply_byo_stream_update(
            &mut run,
            &mut byo_error,
            RemoteByoUpdate::AssistantDelta("Found ".into()),
        );
        apply_byo_stream_update(
            &mut run,
            &mut byo_error,
            RemoteByoUpdate::AssistantDelta("README.md".into()),
        );
        assert_eq!(run.snapshot.text.as_deref(), Some("Found README.md"));

        let final_sid = apply_byo_stream_update(
            &mut run,
            &mut byo_error,
            RemoteByoUpdate::Completed {
                text: "Found README.md".into(),
                provider_session_id: Some("thr-123".into()),
            },
        );
        assert_eq!(final_sid.as_deref(), Some("thr-123"));
        assert_eq!(run.state, "succeeded");
        assert!(byo_error.is_none());
    }

    #[test]
    fn hosted_view_delays_loading_flash_and_keeps_composer_interactive_while_fetching_runs() {
        let chat = CloudAgentState {
            loading: true,
            ..Default::default()
        };
        let state = hosted_controller_state(&chat);

        // Before 150ms reveal threshold: zero loading flash, zero false empty-state, composer enabled!
        let mut early = default_chat_view_model(&state, true);
        hosted_view(&mut early, &chat, false);
        assert!(!early.startup_loading);
        assert!(!early.show_ready_empty_state);
        assert!(!early.composer_disabled);

        // After 150ms reveal threshold: quiet loading shows, composer still allows drafting!
        let mut revealed = default_chat_view_model(&state, true);
        hosted_view(&mut revealed, &chat, true);
        assert!(revealed.startup_loading);
        assert!(!revealed.show_ready_empty_state);
        assert!(!revealed.composer_disabled);

        // Once actively submitting, composer disables until accepted.
        let submitting_chat = CloudAgentState {
            submitting: true,
            ..Default::default()
        };
        let mut submitting_view = default_chat_view_model(&state, true);
        hosted_view(&mut submitting_view, &submitting_chat, false);
        assert!(submitting_view.composer_disabled);
    }

    #[gpui::test]
    fn personal_byo_reopen_restores_transcript_runtime_icon_and_resume_id_without_hosted_calls(
        cx: &mut TestAppContext,
    ) {
        use super::super::byo_store::{self, ByoSessionRecord};
        use super::super::{HostedChats, HostedHistory};
        use crate::features::agent_bench::{AgentBenchItem, RetainedItem};
        use crate::features::desktop_agent::ConversationHistorySource;
        use std::sync::atomic::AtomicUsize;

        struct CountingTransport {
            calls: AtomicUsize,
        }
        impl Transport for CountingTransport {
            fn request(&self, _request: ApiRequest) -> Result<Value, Error> {
                self.calls.fetch_add(1, Ordering::SeqCst);
                Err(Error {
                    status: Some(404),
                    code: Some("not_found"),
                    request_id: None,
                    unknown: false,
                    message: "Hosted Control Plane must not be called for Personal BYO sessions"
                        .into(),
                })
            }
            fn events(&self, _: &str, _: u64, _: &Cancellation) -> Result<Vec<Event>, Error> {
                self.calls.fetch_add(1, Ordering::SeqCst);
                Ok(Vec::new())
            }
        }

        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let dir = tempfile::tempdir().unwrap();
        let storage = "puppyone-cloud://api/u1/proj-bondi/root/";
        let transport = Arc::new(CountingTransport {
            calls: AtomicUsize::new(0),
        });
        let hub = Hub::new(
            Client::new_optional(transport.clone(), "proj-bondi".into(), None),
            storage.into(),
            dir.path().to_path_buf(),
            Box::new(|| {}),
        );

        let mut provider_sessions = HashMap::new();
        provider_sessions.insert(CliAgentId::Codex, "codex-thread-999".to_owned());
        let record = ByoSessionRecord {
            version: 1,
            session_id: "byo-session-restart-1".into(),
            project_id: "proj-bondi".into(),
            cli: CliAgentId::Codex,
            runtime_id: "cloud-byo-codex".into(),
            model: Some("gpt-5.4".into()),
            reasoning_effort: Some(ReasoningEffort::High),
            title: "你能操纵电脑吗?".into(),
            created_at: "2026-12-07T01:00:00Z".into(),
            updated_at: "2026-12-07T01:00:10Z".into(),
            updated_at_ms: 1_765_000_010_000,
            next_seq: 2,
            provider_sessions,
            runs: vec![Run {
                id: "byo-run-1".into(),
                project_id: "proj-bondi".into(),
                workbench_id: None,
                agent_id: "codex".into(),
                session_id: "byo-session-restart-1".into(),
                user_id: Some("u1".into()),
                sender_name: None,
                sender_avatar_url: None,
                session_visibility: None,
                session_owner_user_id: None,
                session_owner_name: None,
                request_id: "byo-run-1".into(),
                prompt: "你能操纵电脑吗?".into(),
                state: "succeeded".into(),
                sequence: 1,
                stop_requested: false,
                snapshot: RunSnapshot {
                    text: Some("我可以执行终端命令。".into()),
                    code: None,
                },
                publication: None,
                tools: Some(Vec::new()),
                created_at: "2026-12-07T01:00:00Z".into(),
                updated_at: "2026-12-07T01:00:10Z".into(),
            }],
        };
        byo_store::save(dir.path(), storage, &record);
        // Simulate full app restart by clearing the in-memory LRU cache.
        byo_store::clear_memory();

        // History browser surfaces the persisted BYO session with its real Codex metadata.
        let history_snap = HostedHistory(hub.clone()).snapshot();
        assert_eq!(history_snap.sessions.len(), 1);
        assert_eq!(history_snap.sessions[0].id, "byo-session-restart-1");
        assert_eq!(
            history_snap.sessions[0].runtime_id.as_deref(),
            Some("cloud-byo-codex")
        );
        assert_eq!(
            history_snap.sessions[0]
                .runtime
                .as_ref()
                .and_then(|r| r.icon_key.as_deref()),
            Some("codex")
        );

        let mut chats = HostedChats::default();
        chats.open_hub(hub);
        let cx = cx.add_empty_window();
        let wrapper = cx.update(|window, cx| {
            chats
                .personal_byo_chat_for_project(
                    "proj-bondi",
                    std::path::Path::new("puppyone-cloud://proj-bondi"),
                    Some("byo-session-restart-1"),
                    Some(CliAgentId::Codex),
                    Some("你能操纵电脑吗?"),
                    false,
                    window,
                    cx,
                )
                .expect("restores BYO session at 0ms")
        });
        let item = wrapper.conversation().clone();
        cx.run_until_parked();

        // Zero Hosted Control Plane requests fired during cold reopen.
        assert_eq!(transport.calls.load(Ordering::SeqCst), 0);

        let retained = cx.update(|_, cx| wrapper.retained(cx));
        assert_eq!(
            retained,
            RetainedItem::Chat {
                runtime_id: Some("cloud-byo-codex".into()),
                runtime: Runtime::Codex,
                thread: Some("byo-session-restart-1".into()),
                title: "你能操纵电脑吗?".into(),
            }
        );

        item.read_with(cx, |conv, cx| {
            assert!(conv.is_personal_byo());
            assert!(!conv.is_byo_running());
            assert_eq!(conv.byo_runs.len(), 1);
            assert_eq!(
                conv.byo_runs[0].snapshot.text.as_deref(),
                Some("我可以执行终端命令。")
            );
            assert_eq!(
                conv.byo_provider_sessions
                    .get(&CliAgentId::Codex)
                    .map(String::as_str),
                Some("codex-thread-999")
            );
            // Stays pinned to Codex even when the global picker is unset (after restart).
            assert_eq!(conv.active_byo_cli(cx), Some(CliAgentId::Codex));
            let pres = conv.presentation().expect("presentation");
            assert_eq!(pres.session_id.as_deref(), Some("byo-session-restart-1"));
            assert_eq!(pres.runtime_icon_key.as_deref(), Some("codex"));
            assert_eq!(pres.runtime_label.as_deref(), Some("Codex"));
            assert!(!pres.running);
        });

        // Changing model/effort inside the pinned conversation persists to disk.
        item.update_in(cx, |conv, window, cx| {
            conv.set_byo_control(AgentSessionControlId::Model, "o3".into(), window, cx);
            conv.set_byo_control(AgentSessionControlId::Effort, "medium".into(), window, cx);
        });
        byo_store::clear_memory();
        let reloaded = byo_store::load(dir.path(), storage, "byo-session-restart-1")
            .expect("updated record persisted");
        assert_eq!(reloaded.model.as_deref(), Some("o3"));
        assert_eq!(reloaded.reasoning_effort, Some(ReasoningEffort::Medium));
    }
}
