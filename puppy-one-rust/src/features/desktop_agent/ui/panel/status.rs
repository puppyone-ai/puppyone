//! Local runtime readiness, error, and display-recovery status items adapted
//! onto [`crate::features::chat_session::StatusCard`] and [`reconnecting_notice`].
use super::super::agent_chat_view_model::AgentChatViewModel;
use super::super::agent_error_presentation::present_agent_error;
use super::super::agent_panel_presentation::present_runtime_readiness;
use super::super::agent_theme::AgentTheme;
use super::super::elements::{ButtonTone, agent_button};
use super::AgentChatTabPanel;
use crate::features::chat_session::{
    DiagnosticsBlock, StatusCard, StatusTone, reconnecting_notice,
};
use crate::features::desktop_agent::application::agent_controller_state::{
    AgentControllerPhase, AgentControllerState, AgentDisplayRecoveryPolicy,
    AgentDisplayRecoveryStage,
};
use crate::localization::{Arg, bidi_isolate, t, tf};
use crate::ui::appearance::ActiveAppearance;
use gpui::{prelude::*, *};
use std::rc::Rc;

impl AgentChatTabPanel {
    /// Builds status cards & notices for [`crate::features::chat_session::ChatSessionShell`].
    pub(super) fn render_status_items(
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
                drop(s.controller.retry_or_refresh(true));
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
                        drop(s.controller.retry_display_recovery());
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
                            s.controller.pause_display_recovery();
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
                    drop(s.controller.manage_executions());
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
}
