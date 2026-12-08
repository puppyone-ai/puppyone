//! Status cards, expandable diagnostics, reconnecting notice, and dock banners
//! rendered inside [`super::UnifiedChatConversation`].
use super::super::session::UnifiedSessionState;
use super::{
    DiagnosticsBlock, ReadOnlyTaskDock, StatusCard, StatusTone, UnifiedChatConversation,
    UnifiedChatEvent, reconnecting_notice,
};
use crate::agent::contract::session_port::{ComputeWakeState, QuestionAnswerEntry};
use crate::features::chat_session::{AgentChatViewModel, AgentTheme, ButtonTone, ComposerEvent, DockEvent, agent_button};
use crate::localization::{Arg, bidi_isolate, t, tf};
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use gpui::{prelude::*, *};
use std::rc::Rc;
use std::time::Duration;

/// Debounce before non-empty composer typing triggers silent Compute-Plane pre-warm.
const TYPING_WAKE_DEBOUNCE: Duration = Duration::from_millis(400);

impl UnifiedChatConversation {
    pub(super) fn schedule_typing_wake(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ctrl) = self.port_controller().cloned() else {
            return;
        };
        let snap = ctrl.snapshot();
        if !snap.capabilities.supports_compute_wake {
            self.typing_wake_task = None;
            return;
        }
        if let Some(override_fn) = self.draft_runtime_override.as_ref()
            && override_fn(&snap, cx).is_some_and(|(_, _, suppress)| suppress)
        {
            self.typing_wake_task = None;
            return;
        }
        if ctrl.has_live_compute() {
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
                let Some(ctrl) = s.port_controller() else {
                    return;
                };
                let draft = ctrl.snapshot().draft;
                if !draft.trim().is_empty()
                    && ctrl.capabilities().supports_compute_wake
                    && !ctrl.has_live_compute()
                {
                    s.typing_wake_emitted = true;
                    cx.emit(UnifiedChatEvent::ComputeIntent { submit: false });
                }
            });
        });
        self.typing_wake_task = Some(task);
    }

    pub(super) fn composer_event(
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
                    self.draft_references.retain(|r| !removed.contains(&r.id));
                    for id in removed {
                        self.draft_images.remove(id);
                        self.draft_previews.remove(id);
                    }
                }
                self.drop_notice = None;
                self.controller().set_draft(text.clone());
                self.schedule_typing_wake(text, window, cx);
            }
            ComposerEvent::RemoveReference(id) => {
                self.draft_references.retain(|r| r.id != *id);
                self.draft_images.remove(id);
                self.draft_previews.remove(id);
                self.drop_notice = None;
                self.on_state_change(window, cx);
            }
            ComposerEvent::Submit => self.submit(window, cx),
            ComposerEvent::Stop => self.controller().stop(),
            ComposerEvent::Paste(pasted) => self.stage_pasted_files(pasted, window, cx),
            ComposerEvent::PickFiles => self.pick_images(window, cx),
            ComposerEvent::SetShared(shared) => self.controller().set_shared(*shared),
            ComposerEvent::SetChatSync(synced) => {
                if let (Some(toggle), Some(sid)) = (
                    self.chat_sync_toggle.clone(),
                    self.controller().snapshot().session_id,
                ) {
                    toggle(&sid, *synced, window, cx);
                }
            }
            ComposerEvent::Command(name) => self.controller().set_draft(format!("/{name} ")),
            ComposerEvent::RetryReference(_) => {}
        }
    }

    pub(super) fn dock_event(&mut self, event: &DockEvent, cx: &mut Context<Self>) {
        match event {
            DockEvent::Approve {
                request_id,
                decision,
            } => {
                self.controller().resolve_approval(
                    request_id.clone(),
                    uuid::Uuid::new_v4().to_string(),
                    *decision == "accept",
                    Some(decision.to_string()),
                );
            }
            DockEvent::Answer(resolution) => {
                let entries = resolution
                    .answers
                    .iter()
                    .flatten()
                    .enumerate()
                    .map(|(idx, answers)| QuestionAnswerEntry {
                        question_id: idx.to_string(),
                        answers: answers.clone(),
                    })
                    .collect();
                let request_id = self
                    .controller()
                    .projection()
                    .questions
                    .first()
                    .map(|q| q.request_id.clone())
                    .unwrap_or_default();
                let rejected = resolution.rejected == Some(true);
                self.controller().resolve_question(request_id, entries, rejected);
            }
        }
        cx.notify();
    }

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
                    .runs
                    .first()
                    .map(|r| r.prompt.chars().take(80).collect::<String>())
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
    pub(super) fn build_status_items(
        &mut self,
        snapshot: &UnifiedSessionState,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let mut items: Vec<AnyElement> = Vec::new();

        if snapshot.reconnecting {
            items.push(reconnecting_notice(cx));
        }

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
            let weak = cx.weak_entity();
            let diag_block = (!diag.lines.is_empty()).then(|| DiagnosticsBlock {
                id: "hosted-diagnostics".into(),
                selector: Some("hosted-diagnostics".into()),
                open: self.diagnostics_open,
                lines: diag.lines,
                on_toggle: Rc::new(move |_, cx| {
                    let _ = weak.update(cx, |s, cx| {
                        s.diagnostics_open = !s.diagnostics_open;
                        cx.notify();
                    });
                }),
            });
            let mut actions: Vec<AnyElement> = Vec::new();
            if diag.retryable {
                let retry = agent_button(
                    "hosted-retry",
                    t("common.action.retry").into(),
                    ButtonTone::Secondary,
                    false,
                    &a,
                )
                .on_click(cx.listener(|s, _, _, _| {
                    if let Some(ctrl) = s.port_controller() {
                        ctrl.retry();
                    }
                }));
                actions.push(retry.into_any_element());
            } else {
                let dismiss = agent_button(
                    "byo-error-dismiss",
                    t("cloud.personalAgent.cancelAuth").into(),
                    ButtonTone::Secondary,
                    false,
                    &a,
                )
                .on_click(cx.listener(|s, _, _, cx| {
                    if let Some(ctrl) = s.port_controller() {
                        ctrl.dismiss_error();
                    }
                    cx.notify();
                }));
                actions.push(dismiss.into_any_element());
            }
            items.push(
                StatusCard::new(heading)
                    .tone(tone)
                    .diagnostics(diag_block)
                    .actions(actions)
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
                .on_click(cx.listener(|s, _, _, _| {
                    if let Some(ctrl) = s.port_controller() {
                        ctrl.retry();
                    }
                }));
                card = card.actions(vec![retry.into_any_element()]);
            }
            items.push(card.into_any_element());
        }

        if let Some(state) = snapshot.exceptional_state.as_deref() {
            let mut card =
                StatusCard::new(t(&format!("cloud.agent.{state}"))).tone(StatusTone::Neutral);
            if let Some(code) = snapshot.exceptional_code.as_deref() {
                card = card.description(format!("{}: {code}", t("agent.header.diagnostics")));
            }
            items.push(card.into_any_element());
        }

        items
    }

    pub(super) fn build_dock_banners(
        &self,
        snapshot: &UnifiedSessionState,
        view: &AgentChatViewModel,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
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

        if view.approval.is_some() || view.question.is_some() {
            banners.push(self.docks.clone().into_any_element());
        }

        if !self.notices.read(cx).is_empty() {
            banners.push(self.notices.clone().into_any_element());
        }

        banners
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
