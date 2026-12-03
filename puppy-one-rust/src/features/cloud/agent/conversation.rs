//! `CloudAgentConversation.tsx`: the hosted Agent's conversation through
//! the shared chat views (transcript, approval dock, composer, empty state
//! and notices). Its runs are projected by `cloudAgentProjection`; it has no
//! configuration, attachments or session preparation, and shows
//! `CloudAgentStatus` instead of the readiness card. Every request goes to
//! its [`CloudAgentController`].
use super::{
    CloudAgentController, CloudAgentState, CloudHistory, LABEL, project_cloud_agent_runs,
    project_cloud_agent_runs_with_context,
};
use crate::agent::contract::dto::{
    Capabilities, RuntimeCatalogEntry, RuntimeDescriptor, RuntimeInspection, RuntimeReadiness,
    SessionMetadata,
};
use crate::features::desktop_agent::{
    AgentChatTabPresentation, AgentChatViewModel, AgentControllerPhase, AgentControllerState,
    AgentTheme, ButtonTone, ComposerEvent, ComposerInput, ComposerView, DockEvent, DocksInput,
    DocksView, EmptyStateView, ProviderNoticesView, ReplicaStatus, SessionPickers, SubmitPrompt,
    TranscriptEvent, TranscriptInput, TranscriptView, agent_button, can_submit,
    default_chat_view_model,
};
use crate::localization::{Arg, bidi_isolate, t, tf};
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Icon;
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;
use std::rc::Rc;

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
            chat.is_shared(),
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
fn hosted_view(view: &mut AgentChatViewModel, chat: &CloudAgentState) {
    let running = chat.running();
    let exceptional = exceptional_state(chat).is_some();
    view.show_runtime_launcher = false;
    view.show_status = chat.reconnecting || chat.error.is_some() || exceptional;
    view.startup_loading = chat.loading && chat.runs.is_empty();
    view.working = running;
    view.running = running;
    view.submission_pending = chat.submitting;
    view.composer_disabled = (chat.loading && chat.runs.is_empty()) || chat.submitting;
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
    view.read_only = false;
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

/// What the conversation asks of its tab.
pub enum ConversationEvent {
    /// The tab's title or status changed.
    Presentation,
    /// `onOpenFile(path)`.
    OpenFile(String),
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
        };
        conversation.on_state_change(window, cx);
        conversation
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

    /// The conversation as a chat's state and view model.
    fn read(&self) -> (CloudAgentState, AgentControllerState, AgentChatViewModel) {
        let snapshot = self.chat.snapshot();
        let state = hosted_controller_state(&snapshot);
        let mut view = default_chat_view_model(&state, self.presented);
        hosted_view(&mut view, &snapshot);
        (snapshot, state, view)
    }

    /// The hosted chat changed.
    fn on_state_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (snapshot, state, view) = self.read();
        let composer = ComposerInput::of(&state, &view, |_| None);
        self.composer
            .update(cx, |c, cx| c.set_input(composer, window, cx));
        let presentation = hosted_presentation(&snapshot, &self.chat.hub().history());
        if self.last_presentation.as_ref() != Some(&presentation) {
            self.last_presentation = Some(presentation);
            cx.emit(ConversationEvent::Presentation);
        }
        let transcript = TranscriptInput::of(&state, &view);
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

    /// `handleSubmit`: the draft goes through the hosted admission.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .composer
            .update(cx, |input, cx| input.composing(window, cx))
        {
            return;
        }
        let (_, state, view) = self.read();
        if !can_submit(&state, &view) || !view.routing_ready {
            return;
        }
        self.transcript.update(cx, |t, _| t.follow_latest());
        self.chat.submit(state.draft.clone());
        cx.notify();
    }

    /// The composer's requests the hosted Agent takes: its draft, send and
    /// stop. It has no references, attachments or commands.
    fn composer_event(
        &mut self,
        event: &ComposerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ComposerEvent::DraftChanged { text, .. } => self.chat.set_draft(text.clone()),
            ComposerEvent::Submit => self.submit(window, cx),
            ComposerEvent::Stop => self.chat.stop(),
            _ => {}
        }
        cx.notify();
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

    /// Compact channel header bar for shared team channels and pre-send
    /// visibility selection (Private vs Team channel).
    fn render_channel_bar(
        &self,
        chat: &CloudAgentState,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let can_choose = chat.session_id.is_none() && chat.runs.is_empty() && !chat.submitting;
        let is_shared = chat.is_shared();
        if !can_choose && !is_shared {
            return None;
        }
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let m = theme::ty();
        let pill = |id: &'static str,
                    selector: &'static str,
                    icon_name: &'static str,
                    label: &'static str,
                    active: bool| {
            let fg = if active { a.text } else { a.text_muted };
            let bg = if active {
                a.user_message_surface
            } else {
                theme::fade(palette.hover, 0.)
            };
            h_flex()
                .id(id)
                .debug_selector(move || selector.into())
                .h(px(24.))
                .px(px(8.))
                .gap(px(5.))
                .items_center()
                .rounded(px(6.))
                .bg(bg)
                .text_size(px(m.left.meta))
                .line_height(px(m.right.meta_line_height))
                .text_color(fg)
                .when(active, |d| d.font_weight(FontWeight::MEDIUM))
                .child(Icon::new(icon_name).with_size(px(12.)).color(fg))
                .child(t(label))
        };
        let row = if can_choose {
            h_flex()
                .w_full()
                .max_w(px(crate::features::desktop_agent::CHAT_COLUMN_MAX))
                .mx_auto()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    h_flex()
                        .gap(px(4.))
                        .p(px(2.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(a.border_subtle)
                        .bg(a.control_surface)
                        .child(
                            pill(
                                "hosted-channel-private",
                                "hosted-channel-private",
                                "lock-keyhole",
                                "cloud.agent.channel.private",
                                !is_shared,
                            )
                            .cursor(theme::clickable_cursor())
                            .on_click(cx.listener(|s, _, _, _| s.chat.set_shared(false))),
                        )
                        .child(
                            pill(
                                "hosted-channel-team",
                                "hosted-channel-team",
                                "users",
                                "cloud.agent.channel.team",
                                is_shared,
                            )
                            .cursor(theme::clickable_cursor())
                            .on_click(cx.listener(|s, _, _, _| s.chat.set_shared(true))),
                        ),
                )
                .when(is_shared, |d| {
                    d.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(m.left.meta))
                            .text_color(a.text_muted)
                            .child(t("cloud.agent.channel.teamHint")),
                    )
                })
        } else {
            h_flex()
                .w_full()
                .max_w(px(crate::features::desktop_agent::CHAT_COLUMN_MAX))
                .mx_auto()
                .items_center()
                .gap(px(8.))
                .child(
                    h_flex()
                        .debug_selector(|| "hosted-team-badge".into())
                        .h(px(22.))
                        .px(px(8.))
                        .gap(px(5.))
                        .items_center()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(a.border_subtle)
                        .bg(a.control_surface)
                        .text_size(px(m.left.meta))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(a.text_muted)
                        .child(Icon::new("users").with_size(px(12.)).color(a.text_muted))
                        .child(t("cloud.agent.channel.team")),
                )
        };
        Some(
            div()
                .w_full()
                .flex_shrink_0()
                .px(px(12.))
                .pt(px(8.))
                .pb(px(4.))
                .child(row)
                .into_any_element(),
        )
    }

    /// Teammate-active banner above the composer allowing any project editor to
    /// stop the running turn and take over (or stop & immediately send their
    /// typed draft).
    fn render_takeover_bar(
        &self,
        chat: &CloudAgentState,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !chat.running() {
            return None;
        }
        let teammate_active = chat.active_run_is_teammate();
        let has_draft = !chat.draft.trim().is_empty();
        if !teammate_active && !(chat.is_shared() && has_draft) {
            return None;
        }
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let m = theme::ty();
        let taking_over = chat.resolving.as_deref() == Some("takeover")
            || chat.runs.last().is_some_and(|r| r.stop_requested);
        let status_text = if taking_over {
            t("cloud.agent.channel.takingOver").to_owned()
        } else if let Some(name) = chat.active_sender_name() {
            tf(
                "cloud.agent.channel.activeTeammate",
                &[
                    ("name", Arg::Text(bidi_isolate(&name))),
                    ("agent", Arg::Text(bidi_isolate(LABEL))),
                ],
            )
        } else {
            tf(
                "cloud.agent.channel.activeSomeone",
                &[("agent", Arg::Text(bidi_isolate(LABEL)))],
            )
        };
        let action_label = if has_draft {
            t("cloud.agent.channel.stopAndSend")
        } else {
            t("cloud.agent.channel.stopAndTakeOver")
        };
        let selector = if has_draft {
            "hosted-takeover-send"
        } else {
            "hosted-takeover-stop"
        };
        let draft_to_send = has_draft.then(|| chat.draft.clone());
        Some(
            h_flex()
                .debug_selector(|| "hosted-takeover-bar".into())
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(8.))
                .border_1()
                .border_color(a.border_subtle)
                .bg(a.control_surface)
                .child(
                    h_flex()
                        .min_w_0()
                        .flex_1()
                        .items_center()
                        .gap(px(6.))
                        .child(Icon::new("users").with_size(px(13.)).color(a.text_muted))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(m.right.caption))
                                .text_color(a.text_muted)
                                .child(status_text),
                        ),
                )
                .child(
                    div()
                        .debug_selector(move || selector.into())
                        .child(
                            agent_button(
                                selector,
                                action_label.into(),
                                ButtonTone::Secondary,
                                taking_over,
                                &a,
                            )
                            .on_click(cx.listener(move |s, _, _, _| {
                                if !taking_over {
                                    s.chat.take_over(draft_to_send.clone());
                                }
                            })),
                        ),
                )
                .into_any_element(),
        )
    }

    /// `desktop-agent-dock-region`: the pending approval, the provider's
    /// notices and the composer, which stays while the conversation loads.
    fn render_dock(
        &self,
        chat: &CloudAgentState,
        view: &AgentChatViewModel,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut column = v_flex()
            .w_full()
            .min_w_0()
            .max_w(px(crate::features::desktop_agent::CHAT_COLUMN_MAX))
            .mx_auto()
            .gap(px(8.));
        if view.approval.is_some() || view.question.is_some() {
            column = column.child(self.docks.clone());
        }
        if !self.notices.read(cx).is_empty() {
            column = column.child(self.notices.clone());
        }
        if let Some(takeover) = self.render_takeover_bar(chat, cx) {
            column = column.child(takeover);
        }
        v_flex()
            .w_full()
            .flex_shrink_0()
            .pt(px(8.))
            .px(px(8.))
            .pb(px(10.))
            .child(column.child(self.composer.clone()))
    }

    /// `CloudAgentStatus`.
    fn render_status(&mut self, chat: &CloudAgentState, cx: &mut Context<Self>) -> AnyElement {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let m = theme::ty();
        let mut status = v_flex()
            .w_full()
            .min_w_0()
            .max_w(px(crate::features::desktop_agent::CHAT_COLUMN_MAX))
            .mx_auto()
            .gap(px(8.));
        if chat.reconnecting {
            status = status.child(
                div()
                    .text_size(px(m.right.caption))
                    .text_color(a.text_subtle)
                    .child(t("agent.lifecycle.reconnecting")),
            );
        }
        if let Some(error) = chat.error.clone() {
            let open = self.diagnostics_open;
            let diagnostics = error_diagnostic_lines(chat, error);
            status = status.child(
                v_flex()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(a.blocking_border)
                    .bg(a.blocking_surface)
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(a.text)
                            .child(t(error_label_key(chat.error_status, chat.error_code))),
                    )
                    .child(
                        div()
                            .id("hosted-diagnostics")
                            .text_size(px(m.right.caption))
                            .text_color(a.text_subtle)
                            .cursor(theme::clickable_cursor())
                            .child(format!(
                                "{} {}",
                                if open { "▾" } else { "▸" },
                                t("agent.header.diagnostics")
                            ))
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.diagnostics_open = !s.diagnostics_open;
                                cx.notify();
                            })),
                    )
                    .when(open, |d| {
                        d.child(v_flex().gap(px(4.)).children(diagnostics.into_iter().map(
                            |line| {
                                div()
                                    .whitespace_normal()
                                    .text_size(px(m.right.caption))
                                    .text_color(a.text_muted)
                                    .child(line)
                            },
                        )))
                    })
                    .child(
                        h_flex().child(
                            agent_button(
                                "hosted-retry",
                                t("common.action.retry").into(),
                                ButtonTone::Secondary,
                                false,
                                &a,
                            )
                            .on_click(cx.listener(|s, _, _, _| s.chat.retry())),
                        ),
                    ),
            );
        }
        if let Some(state) = exceptional_state(chat) {
            let code = chat.runs.last().and_then(|run| run.snapshot.code.clone());
            status = status.child(
                v_flex()
                    .gap(px(4.))
                    .text_size(px(m.right.caption))
                    .text_color(a.text_muted)
                    .child(t(&format!("cloud.agent.{state}")))
                    .children(code.map(|code| {
                        div()
                            .text_color(a.text_subtle)
                            .child(format!("{}: {code}", t("agent.header.diagnostics")))
                    })),
            );
        }
        v_flex()
            .w_full()
            .flex_shrink_0()
            .px(px(12.))
            .pt(px(10.))
            .child(status)
            .into_any_element()
    }
}

impl Render for CloudAgentConversation {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.palette();
        let (snapshot, _, view) = self.read();
        let channel_bar = self.render_channel_bar(&snapshot, cx);
        let status = view.show_status.then(|| self.render_status(&snapshot, cx));
        let empty = view
            .show_ready_empty_state
            .then(|| div().absolute().inset_0().child(self.empty_state.clone()));
        let conversation = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(self.transcript.clone())
            .children(empty);
        v_flex()
            .id("agent-chat-panel")
            .key_context("AgentChatPanel")
            .size_full()
            .min_h_0()
            .bg(t.agent())
            .text_size(px(theme::ty().left.content))
            .text_color(t.text)
            .on_action(cx.listener(|s, _: &SubmitPrompt, window, cx| s.submit(window, cx)))
            .children(channel_bar)
            .children(status)
            .child(conversation)
            .child(self.render_dock(&snapshot, &view, cx))
    }
}

#[cfg(test)]
mod tests {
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
        let (wake, changes) = Wake::channel();
        let chat = CloudAgentController::new(hub, "empty-tab", None, wake).unwrap();
        let (conversation, cx) = cx.add_window_view(|window, cx| {
            CloudAgentConversation::new(chat, changes, window, cx)
        });
        settle(cx, "empty hosted chat ready", &|cx| {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.debug_bounds("hosted-channel-private").is_some()
                && cx.debug_bounds("hosted-channel-team").is_some()
        });
        assert!(!conversation.read_with(cx, |c, _| c.chat().snapshot().is_shared()));

        press(cx, "hosted-channel-team");
        settle(cx, "team channel toggled on", &|cx| {
            conversation.read_with(cx, |c, _| c.chat().snapshot().is_shared())
        });
        press(cx, "hosted-channel-private");
        settle(cx, "private toggled back on", &|cx| {
            !conversation.read_with(cx, |c, _| c.chat().snapshot().is_shared())
        });
    }
}
