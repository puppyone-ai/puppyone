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

mod approval;
mod question;
use crate::theme;
use crate::ui::form_input::TextInput;
use gpui::{prelude::*, *};
use gpui_kit::base::v_flex;

/// What the docks show: the request on top of each queue, and whether its
/// answer is on its way.
#[derive(Clone, Default)]
pub struct DocksInput {
    pub approval: Option<Approval>,
    pub approvals: usize,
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
            approval: view.approval.clone(),
            approvals: state.projection.approvals.len(),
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
    approval_scroll: ScrollHandle,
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
            approval_scroll: ScrollHandle::new(),
            question_scroll: ScrollHandle::new(),
            question_answers: HashMap::new(),
            question_inputs: HashMap::new(),
        }
    }

    pub(crate) fn set_column(&mut self, width: f32, cx: &mut Context<Self>) {
        self.column = width;
        cx.notify();
    }
    pub fn set_input(&mut self, data: DocksInput, cx: &mut Context<Self>) {
        // New requests must show their own scope from the top. Do not reset
        // the reader's position on a busy or streaming update of the same one.
        fn approval_key(a: &Approval) -> (&str, &str) {
            (&a.turn_id, &a.request_id)
        }
        if self.data.approval.as_ref().map(approval_key) != data.approval.as_ref().map(approval_key)
        {
            self.approval_scroll = ScrollHandle::new();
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
        let m = theme::ty();
        v_flex()
            .id(id)
            .debug_selector(move || id.into())
            .relative()
            .w_full()
            .max_w(px(self.column))
            .mx_auto()
            .max_h(px(360.))
            .overflow_y_scroll()
            .track_scroll(scroll)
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
        let data = self.data.clone();
        let approval = data
            .approval
            .as_ref()
            .map(|approval| self.render_approval_dock(approval, data.approvals, cx));
        let question = data
            .question
            .as_ref()
            .map(|question| self.render_question_dock(question, data.questions, window, cx));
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
