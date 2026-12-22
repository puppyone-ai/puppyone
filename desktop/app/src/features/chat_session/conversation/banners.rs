//! What sits above the composer, for every machine: a takeover or drop
//! notice, the compute waking, PuppyOne compute and model connections, a
//! model switch waiting for confirmation, approvals and questions, what a
//! quiet turn waits on, a turn that ended degraded, and provider notices. A teammate's session shows
//! its read-only dock in the composer's place.
use super::{ChatRead, ReadOnlyTaskDock, UnifiedChatConversation, UnifiedChatEvent};
use crate::agent::contract::dto::TurnRecovery;
use crate::agent::contract::session_port::{ComputeWakeState, SessionCommand};
use crate::features::chat_session::domain::turn_wait::TurnWait;
use crate::features::chat_session::session::UnifiedSessionState;
use crate::features::chat_session::{AgentChatViewModel, AgentTheme, ButtonTone, agent_button};
use crate::localization::{Arg, bidi_isolate, t, tf};
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Icon;
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;

impl UnifiedChatConversation {
    pub(in crate::features::chat_session) fn build_dock_banners(
        &mut self,
        chat: &ChatRead,
        wait: Option<&TurnWait>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let ChatRead {
            session: snapshot,
            agent: state,
            view,
        } = chat;
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let m = theme::ty();
        let mut banners: Vec<AnyElement> = Vec::new();

        if let Some(name) = snapshot.team.taken_over_notice.as_deref() {
            let label = tf(
                "cloud.agent.task.tookOverNotice",
                &[("name", Arg::Text(bidi_isolate(name)))],
            );
            banners.push(subtle_dock_banner(
                "hosted-task-handoff-notice",
                label,
                m.left.meta,
                m.right.meta_line_height,
                a.text_subtle,
            ));
        }

        if let Some(picker) = self.computer_picker(snapshot, &a, cx) {
            banners.push(picker);
        }
        if let Some(notice) = self.drop_notice.clone() {
            banners.push(subtle_dock_banner(
                "hosted-drop-notice",
                notice.to_string(),
                m.left.meta,
                m.right.meta_line_height,
                a.text_subtle,
            ));
        }

        if snapshot.wake_state == ComputeWakeState::Waking {
            banners.push(subtle_dock_banner(
                "hosted-waking-compute-notice",
                t("cloud.loading.startingWorkspace").to_owned(),
                m.left.meta,
                m.right.meta_line_height,
                a.text_subtle,
            ));
        }

        // A live turn gone quiet says what it waits on.
        if let Some(wait) = wait {
            let (selector, text) = match wait {
                TurnWait::Hook { step } => (
                    "agent-turn-wait:hook",
                    tf(
                        "agent.wait.hook",
                        &[("step", Arg::Text(bidi_isolate(step)))],
                    ),
                ),
                TurnWait::Model => ("agent-turn-wait:model", t("agent.wait.model").to_owned()),
                TurnWait::Unresponsive => (
                    "agent-turn-wait:unresponsive",
                    t("agent.wait.unresponsive").to_owned(),
                ),
            };
            banners.push(subtle_dock_banner(
                selector,
                text,
                m.left.meta,
                m.right.meta_line_height,
                a.text_subtle,
            ));
        }

        #[cfg(feature = "dev-capture")]
        if crate::lab::billing_frame("gate") {
            banners.push(self.credit_gate("$0.00".to_owned(), false, cx));
        }
        if view.model_connections {
            let compute = self.compute_view(
                &view.runtime.runtime_models,
                state.selected_model.as_deref(),
            );
            banners.push(self.render_compute(
                &compute,
                state.selected_model.as_deref(),
                view.compute_disabled,
                cx,
            ));
        }

        // The runtime's model connections are read-only here (a teammate's
        // session says so in its own dock).
        if view.read_only && !snapshot.is_teammate_readonly() {
            banners.push(
                div()
                    .px(px(8.))
                    .text_size(px(m.right.caption))
                    .text_color(a.text_subtle)
                    .child(t("settings.modelConnections.readOnly"))
                    .into_any_element(),
            );
        }

        if let Some(model) = self.setup.pending_connection_model.clone() {
            banners.push(self.render_connection_switch(model, &a, cx));
        }

        if view.approval.is_some() || view.question.is_some() {
            banners.push(self.docks.clone().into_any_element());
        }

        if let Some(recovery) = view.degraded_recovery.clone() {
            banners.push(self.render_recovery_surface(
                &recovery.turn_id,
                &recovery.recovery,
                view,
                cx,
            ));
        }

        if !self.notices.read(cx).is_empty() {
            banners.push(self.notices.clone().into_any_element());
        }

        banners
    }

    /// A model on another connection needs a new conversation; the person
    /// confirms it.
    fn render_connection_switch(
        &mut self,
        model: String,
        a: &AgentTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
                    .whitespace_normal()
                    .child(t("settings.modelConnections.switchWarning")),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap(px(4.))
                    .child(
                        agent_button(
                            "agent-connection-cancel",
                            t("common.action.cancel").into(),
                            ButtonTone::Quiet,
                            false,
                            a,
                        )
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.setup.pending_connection_model = None;
                            s.refresh_views();
                            cx.notify();
                        })),
                    )
                    .child(
                        agent_button(
                            "agent-connection-new",
                            t("settings.modelConnections.newConversation").into(),
                            ButtonTone::Primary,
                            false,
                            a,
                        )
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.setup.pending_connection_model = None;
                            s.refresh_views();
                            s.send_command(SessionCommand::StartModelConnection {
                                model: model.clone(),
                            });
                            cx.notify();
                        })),
                    ),
            )
            .into_any_element()
    }

    fn render_recovery_surface(
        &mut self,
        turn_id: &str,
        recovery: &TurnRecovery,
        view: &AgentChatViewModel,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let m = theme::ty();
        let open = self.setup.recovery_details_open;
        let submitting = view.submission_pending;
        let runtime_label = view.runtime.runtime_label.clone();
        let turn = turn_id.to_string();
        let detail = |label: &str, value: String| {
            let selector = format!("agent-recovery-detail:{value}");
            h_flex()
                .debug_selector(move || selector)
                .gap(px(8.))
                .text_size(px(m.right.caption))
                .child(
                    div()
                        .w(px(110.))
                        .flex_shrink_0()
                        .text_color(a.text_subtle)
                        .child(t(label)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(a.text_muted)
                        .child(value),
                )
        };
        v_flex()
            .gap(px(8.))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(8.))
            .border_1()
            .border_color(a.blocking_border)
            .bg(a.blocking_surface)
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        Icon::new("circle-alert")
                            .with_size(px(15.))
                            .color(palette.warning),
                    )
                    .child(
                        div()
                            .debug_selector(|| "agent-recovery-degraded".into())
                            .font_weight(FontWeight::MEDIUM)
                            .child(t("agent.recovery.degraded.title")),
                    ),
            )
            .child(
                div()
                    .text_size(px(m.right.caption))
                    .text_color(a.text_muted)
                    .whitespace_normal()
                    .child(tf(
                        "agent.recovery.degraded.description",
                        &[("agent", Arg::Text(bidi_isolate(&runtime_label)))],
                    )),
            )
            .when(open, |d| {
                d.child(
                    v_flex()
                        .gap(px(4.))
                        .child(detail(
                            "agent.recovery.degraded.code",
                            recovery.code.clone(),
                        ))
                        .child(detail(
                            "agent.recovery.degraded.scope",
                            t(&format!(
                                "agent.recovery.degraded.scope.{}",
                                recovery.failure_scope
                            ))
                            .into(),
                        ))
                        .child(detail(
                            "agent.recovery.degraded.transport",
                            t(&format!(
                                "agent.recovery.degraded.transport.{}",
                                recovery.transport_health
                            ))
                            .into(),
                        ))
                        .child(detail(
                            "agent.recovery.degraded.sideEffects",
                            t(&format!(
                                "agent.recovery.degraded.sideEffects.{}",
                                recovery.side_effects
                            ))
                            .into(),
                        )),
                )
            })
            .child(
                h_flex()
                    .justify_end()
                    .gap(px(4.))
                    .child(
                        agent_button(
                            "agent-recovery-details",
                            t(if open {
                                "agent.recovery.degraded.hideDetails"
                            } else {
                                "agent.recovery.degraded.details"
                            })
                            .into(),
                            ButtonTone::Secondary,
                            false,
                            &a,
                        )
                        .debug_selector(|| "agent-recovery-details".into())
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.setup.recovery_details_open = !s.setup.recovery_details_open;
                            cx.notify();
                        })),
                    )
                    .child(
                        agent_button(
                            "agent-recovery-continue",
                            t(if submitting {
                                "agent.recovery.degraded.continuing"
                            } else {
                                "agent.recovery.degraded.continue"
                            })
                            .into(),
                            ButtonTone::Primary,
                            submitting,
                            &a,
                        )
                        .debug_selector(|| "agent-recovery-continue".into())
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.send_command(SessionCommand::ContinueFromRecovery {
                                turn_id: turn.clone(),
                                prompt: t("agent.recovery.degraded.prompt").to_owned(),
                            });
                            cx.notify();
                        })),
                    ),
            )
            .into_any_element()
    }

    /// A teammate's session: who owns it, with Fork and Take over.
    pub(super) fn build_readonly_dock(
        &self,
        snapshot: &UnifiedSessionState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner_name = snapshot.effective_owner_name();
        let avatar_label = owner_name
            .as_deref()
            .unwrap_or_else(|| t("cloud.agent.sender.teammate"));
        let tone_key = snapshot
            .effective_owner_id()
            .unwrap_or_else(|| avatar_label.to_owned());
        let task_title = self
            .last_presentation
            .as_ref()
            .map(|p| p.title.clone())
            .filter(|t| !t.trim().is_empty())
            .or_else(|| {
                snapshot
                    .record_title
                    .clone()
                    .filter(|t| !t.trim().is_empty())
            })
            .unwrap_or_else(|| t("agent.header.newChat").to_owned());
        let fork_owner = owner_name.clone();
        let weak_fork = cx.weak_entity();
        let ctrl = self.controller().clone();
        ReadOnlyTaskDock::new(
            owner_name,
            tone_key,
            snapshot.taking_over,
            move |_, cx| {
                let _ = weak_fork.update(cx, |_, cx| {
                    cx.emit(UnifiedChatEvent::ForkTask {
                        title: task_title.clone(),
                        owner_name: fork_owner.clone(),
                    });
                });
            },
            move |_, _| ctrl.takeover(),
        )
        .into_any_element()
    }
}

fn subtle_dock_banner(
    selector: &'static str,
    text: String,
    font_size: f32,
    line_height: f32,
    color: impl Into<Hsla>,
) -> AnyElement {
    div()
        .debug_selector(move || selector.into())
        .w_full()
        .pb(px(2.))
        .flex()
        .justify_center()
        .child(
            div()
                .text_size(px(font_size))
                .line_height(px(line_height))
                .text_color(color)
                .child(text),
        )
        .into_any_element()
}
