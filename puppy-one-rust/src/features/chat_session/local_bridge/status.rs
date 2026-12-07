//! Local runtime readiness, error, display-recovery status items, and dock
//! banners (compute, model-connection switch confirmation, blocking docks,
//! degraded-completion recovery surface, and provider notices) rendered inside
//! [`UnifiedChatConversation`] via the shared [`StatusCard`] / [`ChatSessionShell`].
use super::super::conversation::{
    DiagnosticsBlock, StatusCard, StatusTone, UnifiedChatConversation, reconnecting_notice,
};
use crate::agent::contract::dto::TurnRecovery;
use crate::features::chat_session::{AgentChatViewModel, AgentTheme, ButtonTone, agent_button, present_agent_error, present_runtime_readiness};
use crate::features::desktop_agent::{AgentControllerPhase, AgentControllerState, AgentDisplayRecoveryPolicy, AgentDisplayRecoveryStage};
use crate::localization::{Arg, bidi_isolate, t, tf};
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Icon;
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;
use std::rc::Rc;

impl UnifiedChatConversation {
    pub(in crate::features::chat_session) fn build_local_status_items(
        &mut self,
        state: &AgentControllerState,
        view: &AgentChatViewModel,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let runtime_label = view.runtime.runtime_label.clone();
        let error = present_agent_error(view.panel_error.as_ref());
        let readiness = present_runtime_readiness(view.readiness.as_ref(), &runtime_label);
        let failed = view.failed;
        let runtime_exited = state.phase == AgentControllerPhase::RuntimeExited;
        let detail = if failed {
            error.as_ref().and_then(|e| e.detail.clone())
        } else {
            Some(readiness.detail.clone())
        };
        let recovery = state.display_recovery;
        let reconnecting = recovery.is_some_and(|r| {
            r.policy == AgentDisplayRecoveryPolicy::Automatic
                && r.stage == AgentDisplayRecoveryStage::Reconnecting
        });
        let display_failure = (recovery.is_none()
            && view
                .panel_error
                .as_ref()
                .is_some_and(|e| e.code == "event-gap"))
            || recovery.is_some_and(|r| {
                matches!(
                    r.policy,
                    AgentDisplayRecoveryPolicy::Paused | AgentDisplayRecoveryPolicy::Exhausted
                ) || matches!(
                    r.stage,
                    AgentDisplayRecoveryStage::Degraded | AgentDisplayRecoveryStage::ActionRequired
                )
            });

        let mut items: Vec<AnyElement> = Vec::new();

        if view.unavailable || (failed && !display_failure) {
            let heading = if failed {
                tf(
                    if runtime_exited {
                        "agent.readiness.sessionAttention"
                    } else {
                        "agent.readiness.sessionFailed"
                    },
                    &[("agent", Arg::Text(bidi_isolate(&runtime_label)))],
                )
            } else {
                readiness.heading.clone()
            };
            let description = if failed {
                error
                    .as_ref()
                    .map(|e| e.summary.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| t("agent.readiness.sessionRecovery").into())
            } else {
                detail.clone().unwrap_or_default()
            };
            let mut diagnostics: Vec<String> = Vec::new();
            if !failed {
                diagnostics.push(tf(
                    "agent.readiness.statusCode",
                    &[("code", Arg::Text(readiness.code.clone()))],
                ));
                if let Some(diagnostic) = readiness.diagnostic.as_ref() {
                    diagnostics.push(tf(
                        "agent.readiness.diagnostic",
                        &[("detail", Arg::Text(bidi_isolate(diagnostic)))],
                    ));
                }
            } else if let Some(detail) = detail.clone() {
                diagnostics.push(detail);
            }
            let weak = cx.weak_entity();
            let diag_block = (!failed || detail.is_some()).then(|| DiagnosticsBlock {
                id: "agent-diagnostics".into(),
                selector: Some("agent-diagnostics".into()),
                open: self.diagnostics_open,
                lines: diagnostics,
                on_toggle: Rc::new(move |_, cx| {
                    let _ = weak.update(cx, |s, cx| {
                        s.diagnostics_open = !s.diagnostics_open;
                        cx.notify();
                    });
                }),
            });
            let retry_label = t(if runtime_exited {
                "agent.readiness.reconnect"
            } else {
                "common.action.retry"
            });
            let retry_selector = format!("agent-readiness-retry:{retry_label}");
            let retry = agent_button(
                "agent-readiness-retry",
                retry_label.into(),
                ButtonTone::Secondary,
                false,
                &a,
            )
            .debug_selector(move || retry_selector)
            .on_click(cx.listener(|s, _, _, cx| {
                if let Some(local) = s.local() {
                    drop(local.controller.retry_or_refresh(true));
                }
                cx.notify();
            }));
            items.push(
                StatusCard::new(heading)
                    .tone(StatusTone::Neutral)
                    .description(description)
                    .diagnostics(diag_block)
                    .actions(vec![retry.into_any_element()])
                    .into_any_element(),
            );
        }

        if let Some(error) = error.as_ref()
            && !view.unavailable
            && !failed
            && !display_failure
            && recovery.is_none()
        {
            let mut card = StatusCard::new(error.summary.clone()).tone(StatusTone::Danger);
            if let Some(detail) = error.detail.clone() {
                card = card.description(detail);
            }
            items.push(card.into_any_element());
        }

        if reconnecting && state.stop_request.is_none() {
            items.push(reconnecting_notice(cx));
        }

        if display_failure || state.stop_request.is_some() {
            let description_key = match recovery.map(|r| r.policy) {
                Some(AgentDisplayRecoveryPolicy::Paused) => "agent.lifecycle.paused",
                Some(AgentDisplayRecoveryPolicy::Exhausted) => "agent.lifecycle.exhausted",
                _ if display_failure => "agent.lifecycle.retryProgress",
                _ => "agent.lifecycle.stopUnconfirmed",
            };
            let description = tf(
                description_key,
                &[
                    (
                        "attempt",
                        Arg::Number(recovery.map_or(0, |r| r.attempt as i64)),
                    ),
                    (
                        "maximum",
                        Arg::Number(recovery.map_or(5, |r| r.max_attempts as i64)),
                    ),
                ],
            );
            let mut actions: Vec<AnyElement> = Vec::new();
            if display_failure {
                actions.push(
                    agent_button(
                        "agent-retry-display",
                        t("agent.lifecycle.retryDisplay").into(),
                        ButtonTone::Primary,
                        false,
                        &a,
                    )
                    .debug_selector(|| "agent-retry-display".into())
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(local) = s.local() {
                            drop(local.controller.retry_display_recovery());
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
                );
                if recovery.is_none_or(|r| r.policy == AgentDisplayRecoveryPolicy::Automatic) {
                    actions.push(
                        agent_button(
                            "agent-pause-display",
                            t("agent.lifecycle.pauseDisplay").into(),
                            ButtonTone::Quiet,
                            false,
                            &a,
                        )
                        .debug_selector(|| "agent-pause-display".into())
                        .on_click(cx.listener(|s, _, _, cx| {
                            if let Some(local) = s.local() {
                                local.controller.pause_display_recovery();
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                    );
                }
            }
            actions.push(
                agent_button(
                    "agent-manage-executions",
                    t("agent.lifecycle.manageExecutions").into(),
                    ButtonTone::Secondary,
                    false,
                    &a,
                )
                .debug_selector(|| "agent-manage-executions".into())
                .on_click(cx.listener(|s, _, _, _| {
                    if let Some(local) = s.local() {
                        drop(local.controller.manage_executions());
                    }
                }))
                .into_any_element(),
            );
            items.push(
                StatusCard::new(t(if display_failure {
                    "agent.lifecycle.displayStale"
                } else {
                    "agent.lifecycle.stopPending"
                }))
                .tone(StatusTone::Neutral)
                .description(description)
                .actions(actions)
                .into_any_element(),
            );
        }

        items
    }

    pub(in crate::features::chat_session) fn build_local_dock_banners(
        &mut self,
        state: &AgentControllerState,
        view: &AgentChatViewModel,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let m = theme::ty();
        let mut banners: Vec<AnyElement> = Vec::new();
        if view.model_connections {
            let compute = self.local_compute_view(
                &view.runtime.runtime_models,
                state.selected_model.as_deref(),
            );
            banners.push(self.render_local_compute(
                &compute,
                state.selected_model.as_deref(),
                view.compute_disabled,
                cx,
            ));
        }
        if view.read_only {
            banners.push(
                div()
                    .px(px(8.))
                    .text_size(px(m.right.caption))
                    .text_color(a.text_subtle)
                    .child(t("settings.modelConnections.readOnly"))
                    .into_any_element(),
            );
        }
        if let Some(model) = self
            .local()
            .and_then(|l| l.pending_connection_model.clone())
        {
            banners.push(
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
                                    &a,
                                )
                                .on_click(cx.listener(|s, _, _, cx| {
                                    if let Some(local) = s.local_mut() {
                                        local.pending_connection_model = None;
                                    }
                                    s.refresh_local_views();
                                    cx.notify();
                                })),
                            )
                            .child(
                                agent_button(
                                    "agent-connection-new",
                                    t("settings.modelConnections.newConversation").into(),
                                    ButtonTone::Primary,
                                    false,
                                    &a,
                                )
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    if let Some(local) = s.local_mut() {
                                        local.pending_connection_model = None;
                                    }
                                    s.refresh_local_views();
                                    if let Some(local) = s.local() {
                                        drop(local.controller.start_new_model_connection(&model));
                                    }
                                    cx.notify();
                                })),
                            ),
                    )
                    .into_any_element(),
            );
        }
        if view.approval.is_some() || view.question.is_some() {
            banners.push(self.docks.clone().into_any_element());
        }
        if let Some(recovery) = view.degraded_recovery.clone() {
            banners.push(self.render_local_recovery_surface(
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

    fn render_local_recovery_surface(
        &mut self,
        turn_id: &str,
        recovery: &TurnRecovery,
        view: &AgentChatViewModel,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let m = theme::ty();
        let open = self.local().is_some_and(|l| l.recovery_details_open);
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
                            if let Some(local) = s.local_mut() {
                                local.recovery_details_open = !local.recovery_details_open;
                            }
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
                            if let Some(local) = s.local() {
                                drop(local.controller.continue_from_recovery(
                                    &turn,
                                    t("agent.recovery.degraded.prompt"),
                                ));
                            }
                            cx.notify();
                        })),
                    ),
            )
            .into_any_element()
    }
}
