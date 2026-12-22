//! `AgentApprovalDock` and `AgentQuestionDock` (`styles/blocking.css`):
//! pending interactions sit above the composer and cannot scroll away. The
//! container hands them a [`DocksInput`] and hears the person's decision as
//! a [`DockEvent`]; the docks keep the answers being written.
use super::theme::AgentTheme;
use crate::agent::contract::dto::{Approval, Question};
use crate::agent::contract::session_port::AgentControllerState;
use crate::features::chat_session::domain::session_controls::QuestionResolution;
use crate::features::chat_session::domain::view_model::AgentChatViewModel;
use crate::theme::visuals;
use std::collections::HashMap;
use std::sync::Arc;

mod approval;
mod question;
use crate::theme;
use crate::ui::form_input::TextInput;
use gpui::{prelude::*, *};
use gpui_kit::base::v_flex;

/// Pending approvals for the visible turn, the current question and delivery state.
#[derive(Clone, Default)]
pub struct DocksInput {
    pub approvals: Vec<Arc<Approval>>,
    pub approval_resolving: bool,
    pub question: Option<Question>,
    pub questions: usize,
    pub question_resolving: bool,
    pub runtime_label: String,
    /// True when the pending approval belongs to a Slack-linked conversation
    /// where the signed-in user can also approve directly inside Slack.
    pub can_approve_in_slack: bool,
}
impl DocksInput {
    pub fn of(state: &AgentControllerState, view: &AgentChatViewModel) -> Self {
        Self {
            // Respect the view's read-only / terminal gate, even when the
            // projection still contains requests from a previous snapshot.
            approvals: state
                .projection
                .approvals
                .iter()
                .filter(|request| {
                    view.approval
                        .as_ref()
                        .is_some_and(|top| top.turn_id == request.turn_id)
                })
                .cloned()
                .collect(),
            approval_resolving: view.approval_resolving,
            question: view.question.clone(),
            questions: state.projection.questions.len(),
            question_resolving: view.question_resolving,
            runtime_label: view.runtime.runtime_label.clone(),
            can_approve_in_slack: false,
        }
    }
}

/// The person's decision.
pub enum DockEvent {
    /// `decision` (`accept`, `acceptForSession`, `decline`, …) on `request_id`.
    Approve {
        request_id: String,
        decision: &'static str,
    },
    Answer {
        request_id: String,
        resolution: QuestionResolution,
    },
}
impl EventEmitter<DockEvent> for DocksView {}

pub struct DocksView {
    column: f32,
    data: DocksInput,
    approval_index: usize,
    approval_expanded: bool,
    approval_scroll: ScrollHandle,
    approval_scope_scroll: ScrollHandle,
    question_scroll: ScrollHandle,
    /// `AgentQuestionDock`'s answers per question index, per request.
    question_answers: HashMap<String, HashMap<usize, Vec<String>>>,
    question_inputs: HashMap<String, Entity<TextInput>>,
}

impl DocksView {
    pub(crate) fn new(column: f32) -> Self {
        Self {
            column,
            data: DocksInput::default(),
            approval_index: 0,
            approval_expanded: false,
            approval_scroll: ScrollHandle::new(),
            approval_scope_scroll: ScrollHandle::new(),
            question_scroll: ScrollHandle::new(),
            question_answers: HashMap::new(),
            question_inputs: HashMap::new(),
        }
    }

    pub(crate) fn set_column(&mut self, width: f32, cx: &mut Context<Self>) {
        self.column = width;
        cx.notify();
    }

    fn select_approval(&mut self, index: usize) {
        self.approval_index = index;
        self.approval_expanded = false;
        self.approval_scroll = ScrollHandle::new();
        self.approval_scope_scroll = ScrollHandle::new();
    }

    pub fn set_input(&mut self, data: DocksInput, cx: &mut Context<Self>) {
        // Keep the selected request through queue reordering and busy updates.
        // A different request or a revised command starts collapsed at the top.
        let current = self.data.approvals.get(self.approval_index);
        let index = current.and_then(|old| {
            data.approvals
                .iter()
                .position(|new| old.turn_id == new.turn_id && old.request_id == new.request_id)
        });
        match (current, index) {
            (Some(old), Some(i))
                if old.command == data.approvals[i].command
                    && old.title == data.approvals[i].title
                    && old.reason == data.approvals[i].reason =>
            {
                self.approval_index = i;
            }
            (None, None) if data.approvals.is_empty() => {}
            _ => self.select_approval(index.unwrap_or_default()),
        }
        // A busy/retrying interaction keeps its draft. A replacement must not
        // inherit answers or keep native editors from finished turns alive.
        let same_request = self
            .data
            .question
            .as_ref()
            .zip(data.question.as_ref())
            .is_some_and(|(old, new)| {
                old.request_id == new.request_id
                    && old.turn_id == new.turn_id
                    && old.questions == new.questions
            });
        if !same_request && (self.data.question.is_some() || data.question.is_some()) {
            self.question_scroll = ScrollHandle::new();
            self.question_answers.clear();
            self.question_inputs.clear();
        }
        self.data = data;
        cx.notify();
    }
    fn dock_card(&self, a: &AgentTheme, id: &'static str, scroll: &ScrollHandle) -> Stateful<Div> {
        self.dock_frame(a, id)
            .max_h(px(360.))
            .overflow_y_scroll()
            .track_scroll(scroll)
    }

    fn dock_frame(&self, a: &AgentTheme, id: &'static str) -> Stateful<Div> {
        let m = theme::ty();
        v_flex()
            .id(id)
            .debug_selector(move || id.into())
            .relative()
            .w_full()
            .max_w(px(self.column))
            .mx_auto()
            .flex_shrink_0()
            .px(px(visuals::components().composer.prompt_padding))
            .py(px(visuals::spacing().section))
            .rounded(px(visuals::corners().dialog))
            .border_1()
            .border_color(a.blocking_border)
            .bg(a.blocking_surface)
            .text_size(px(m.left.content))
            .text_color(a.text)
    }
}

impl Render for DocksView {
    /// The approval dock, then the question dock, 8px apart in the dock
    /// region (`desktop-agent-dock-region`).
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let approval = self
            .data
            .approvals
            .get(self.approval_index)
            .map(|approval| self.render_approval_dock(approval, cx));
        let question =
            self.data.question.clone().map(|question| {
                self.render_question_dock(&question, self.data.questions, window, cx)
            });
        v_flex()
            .w_full()
            .gap(px(visuals::spacing().normal))
            .children(approval)
            .children(question)
    }
}
#[cfg(test)]
#[path = "../../../../../../../tests/regression/chat/component/po_app/ui/docks/tests.rs"]
mod component_tests;
