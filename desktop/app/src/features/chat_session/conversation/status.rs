//! The status cards above the conversation, for every machine: the
//! runtime's readiness or failure, an error, reconnecting, the machine's
//! diagnostic, an exceptional end, and a display or stop that needs the
//! person. Each card shows when its state does.
use super::{
    ChatRead, DiagnosticsBlock, StatusCard, StatusTone, UnifiedChatConversation,
    reconnecting_notice,
};
use crate::agent::contract::session_port::{
    AgentControllerPhase, AgentDisplayRecoveryPolicy, AgentDisplayRecoveryStage, SessionCommand,
};
use crate::features::chat_session::{
    AgentTheme, ButtonTone, agent_button, present_agent_error, present_runtime_readiness,
};
use crate::localization::{Arg, bidi_isolate, t, tf};
use crate::ui::appearance::ActiveAppearance;
use gpui::{prelude::*, *};
use std::rc::Rc;

impl UnifiedChatConversation {
    pub(in crate::features::chat_session) fn build_status_items(
        &mut self,
        chat: &ChatRead,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let ChatRead {
            session: snapshot,
            agent: state,
            view,
        } = chat;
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

        // The runtime is not ready, or the session failed.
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
            let diag_block = (!failed || detail.is_some())
                .then(|| self.diagnostics_block("agent-diagnostics", diagnostics, cx));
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
                s.send_command(SessionCommand::Discover { refresh: true });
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

        // The Agent's own error.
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

        if (reconnecting && state.stop_request.is_none()) || snapshot.reconnecting {
            items.push(reconnecting_notice(cx));
        }

        // What the machine says went wrong, or what reaching it did.
        if let Some(diag) = snapshot.diagnostic.clone() {
            let heading = diag
                .label_key
                .as_deref()
                .map(|key| t(key).to_owned())
                .unwrap_or_else(|| diag.summary.clone());
            let tone = if diag.blocking {
                StatusTone::Blocking
            } else {
                StatusTone::Danger
            };
            let diag_block = (!diag.lines.is_empty())
                .then(|| self.diagnostics_block("hosted-diagnostics", diag.lines, cx));
            let action = if diag.retryable {
                agent_button(
                    "hosted-retry",
                    t("common.action.retry").into(),
                    ButtonTone::Secondary,
                    false,
                    &a,
                )
                .on_click(cx.listener(|s, _, _, _| s.session.retry()))
            } else {
                agent_button(
                    "byo-error-dismiss",
                    t("cloud.personalAgent.cancelAuth").into(),
                    ButtonTone::Secondary,
                    false,
                    &a,
                )
                .on_click(cx.listener(|s, _, _, cx| {
                    s.session.dismiss_error();
                    cx.notify();
                }))
            };
            items.push(
                StatusCard::new(heading)
                    .tone(tone)
                    .diagnostics(diag_block)
                    .actions(vec![action.into_any_element()])
                    .into_any_element(),
            );
        } else if let Some(err) = &snapshot.error {
            let mut card = StatusCard::new(err.message.clone()).tone(StatusTone::Danger);
            if err.retryable {
                let retry = agent_button(
                    "unified-retry",
                    t("common.action.retry").into(),
                    ButtonTone::Secondary,
                    false,
                    &a,
                )
                .on_click(cx.listener(|s, _, _, _| s.session.retry()));
                card = card.actions(vec![retry.into_any_element()]);
            }
            items.push(card.into_any_element());
        }

        // The last turn ended in a state the person should know about.
        if let Some(exceptional) = snapshot.exceptional_state.as_deref() {
            items.push(self.exceptional_card(exceptional, snapshot, cx));
        }

        // The display fell behind, or a stop is not confirmed yet.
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
                        s.send_command(SessionCommand::RetryDisplay);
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
                            s.send_command(SessionCommand::PauseDisplay);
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
                    s.send_command(SessionCommand::ManageExecutions);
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

    /// The expandable diagnostics under a status card.
    /// The card for a last turn that ended `exceptional`
    /// ([`exceptional_words`]).
    fn exceptional_card(
        &self,
        exceptional: &str,
        snapshot: &crate::features::chat_session::UnifiedSessionState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let words = exceptional_words(
            exceptional,
            snapshot.exceptional_message.as_deref(),
            snapshot.exceptional_code.as_deref(),
        );
        let mut card = StatusCard::new(words.heading).tone(StatusTone::Neutral);
        if let Some(description) = words.description {
            card = card.description(description);
        }
        if !words.diagnostics.is_empty() {
            card = card.diagnostics(Some(self.diagnostics_block(
                "turn-failure-diagnostics",
                words.diagnostics,
                cx,
            )));
        }
        card.into_any_element()
    }

    fn diagnostics_block(
        &self,
        selector: &'static str,
        lines: Vec<String>,
        cx: &mut Context<Self>,
    ) -> DiagnosticsBlock {
        let weak = cx.weak_entity();
        DiagnosticsBlock {
            id: selector.into(),
            selector: Some(selector.into()),
            open: self.diagnostics_open,
            lines,
            on_toggle: Rc::new(move |_, cx| {
                let _ = weak.update(cx, |s, cx| {
                    s.diagnostics_open = !s.diagnostics_open;
                    cx.notify();
                });
            }),
        }
    }
}

/// What the card for a last turn that ended `exceptional` says.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::features::chat_session) struct ExceptionalWords {
    pub heading: String,
    pub description: Option<String>,
    /// Lines behind the diagnostics toggle.
    pub diagnostics: Vec<String>,
}

/// A failed turn says so in words true on any computer and gives its
/// `reason` (the Agent's own sentence, or the Host's when the turn never
/// reached the Agent); its `code` stays behind the diagnostics toggle, for
/// whoever looks into it. Other endings keep their own sentence and code.
pub(in crate::features::chat_session) fn exceptional_words(
    exceptional: &str,
    reason: Option<&str>,
    code: Option<&str>,
) -> ExceptionalWords {
    let code_line = code.map(|code| format!("{}: {code}", t("agent.header.diagnostics")));
    if exceptional != "failed" {
        return ExceptionalWords {
            heading: t(&format!("cloud.agent.{exceptional}")).to_owned(),
            description: code_line,
            diagnostics: Vec::new(),
        };
    }
    let reason = reason.map(str::trim).filter(|reason| !reason.is_empty());
    ExceptionalWords {
        heading: t("agent.turn.failed").to_owned(),
        description: Some(
            reason
                .map(str::to_owned)
                .unwrap_or_else(|| t("agent.turn.failedNoReason").to_owned()),
        ),
        diagnostics: code_line.into_iter().collect(),
    }
}
