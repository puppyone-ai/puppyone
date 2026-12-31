//! `AgentQuestionDock`: the runtime's questions, their options and free
//! answers, Skip and Continue.
use super::super::elements::{ButtonTone, agent_button};
use super::super::theme::AgentTheme;
use super::{DockEvent, DocksView, ReplyTarget};
use crate::agent::contract::dto::Question;
use crate::features::chat_session::domain::session_controls::QuestionResolution;
use crate::localization::{Arg, t, tf};
use crate::theme;
use crate::theme::visuals;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Icon;
use crate::ui::form_input::{InputEvent, TextInput};
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;

impl DocksView {
    fn accepting_answer(&self, seen: &ReplyTarget) -> bool {
        !self.data.question_resolving
            && self
                .data
                .question
                .as_ref()
                .is_some_and(|current| seen.matches_question(current))
    }

    // Presets and free text are different input sources. In particular the
    // first letter of a typed answer may itself be an option label.
    fn answer_values(&self, request: &str, index: usize, cx: &App) -> Vec<String> {
        let mut values = self
            .question_answers
            .get(request)
            .and_then(|answers| answers.get(&index))
            .cloned()
            .unwrap_or_default();
        if let Some(input) = self.question_inputs.get(&format!("{request}:{index}")) {
            let text = input.read(cx).text();
            if !text.trim().is_empty() && !values.iter().any(|v| v == text) {
                values.push(text.to_owned());
            }
        }
        values
    }

    /// `AgentQuestionDock`.
    pub(super) fn render_question_dock(
        &mut self,
        request: &Question,
        queue_length: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t_ = cx.palette();
        let a = AgentTheme::new(&t_);
        let m = theme::ty();
        let resolving = self.data.question_resolving;
        let seen = ReplyTarget::from(request);
        let request_id = request.request_id.clone();
        let questions = request.questions.clone();
        let answers = self
            .question_answers
            .get(&request_id)
            .cloned()
            .unwrap_or_default();
        let complete = !questions.is_empty()
            && (0..questions.len()).all(|index| {
                self.answer_values(&request_id, index, cx)
                    .iter()
                    .any(|v| !v.trim().is_empty())
            });
        let mut card = self
            .dock_card(&a, "agent-question-dock", &self.question_scroll)
            .child(
                h_flex()
                    .gap(px(visuals::spacing().normal))
                    .child(
                        Icon::new("circle-help")
                            .with_size(px(15.))
                            .color(a.blocking_icon),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(t("agent.question.inputNeeded")),
                    )
                    .when(resolving, |d| {
                        d.child(
                            div()
                                .debug_selector(|| "agent-question:submitting".into())
                                .text_size(px(m.left.meta))
                                .text_color(a.text_subtle)
                                .child(t("agent.approval.resolving")),
                        )
                    })
                    .when(!resolving && queue_length > 1, |d| {
                        d.child(
                            div()
                                .text_size(px(m.left.meta))
                                .text_color(a.text_subtle)
                                .child(tf(
                                    "agent.question.pending",
                                    &[("count", Arg::Number(queue_length as i64))],
                                )),
                        )
                    }),
            );
        for (index, question) in questions.iter().enumerate() {
            let header = Some(question.header.clone())
                .filter(|h| !h.is_empty())
                .unwrap_or_else(|| {
                    tf(
                        "agent.question.number",
                        &[("number", Arg::Number(index as i64 + 1))],
                    )
                });
            let options = question.options.clone();
            let multiple = question.multiple;
            let custom = question.custom;
            let selected = answers.get(&index).cloned().unwrap_or_default();
            let mut fieldset = v_flex()
                .mt(px(visuals::spacing().content))
                .gap(px(visuals::spacing().tight))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(m.left.content))
                        .child(header),
                )
                .child(
                    div()
                        .text_size(px(m.left.content))
                        .text_color(a.text_muted)
                        .whitespace_normal()
                        .child(question.question.clone()),
                );
            for (option_index, option) in options.iter().enumerate() {
                let label = option.label.clone();
                let checked = selected.contains(&label);
                let description = Some(option.description.clone()).filter(|d| !d.is_empty());
                let option_target = seen.clone();
                let (request, value) = (request_id.clone(), label.clone());
                fieldset = fieldset.child(
                    h_flex()
                        .id(SharedString::from(format!(
                            "question-{request_id}-{index}-{label}"
                        )))
                        .debug_selector(move || format!("agent-question:{index}:{option_index}"))
                        .items_start()
                        .gap(px(visuals::spacing().field))
                        .px(px(visuals::spacing().field))
                        .py(px(visuals::spacing().control))
                        .rounded(px(visuals::corners().card))
                        .when(checked, |d| d.bg(a.user_message_surface))
                        .when(!resolving, |d| {
                            d.cursor(theme::clickable_cursor())
                                .hover(move |s| s.bg(a.row_hover))
                        })
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if resolving || !s.accepting_answer(&option_target) {
                                return;
                            }
                            let answers = s.question_answers.entry(request.clone()).or_default();
                            let current = answers.entry(index).or_default();
                            if multiple {
                                if current.contains(&value) {
                                    current.retain(|answer| answer != &value);
                                } else {
                                    current.push(value.clone());
                                }
                            } else {
                                *current = vec![value.clone()];
                                if let Some(input) =
                                    s.question_inputs.get(&format!("{request}:{index}"))
                                {
                                    input.update(cx, |i, cx| i.clear(cx));
                                }
                            }
                            cx.notify();
                        }))
                        .child(
                            Icon::new(match (multiple, checked) {
                                (true, true) => "square-check",
                                (true, false) => "square",
                                (false, true) => "circle-dot",
                                (false, false) => "circle",
                            })
                            .with_size(px(14.))
                            .color(if checked {
                                a.text
                            } else {
                                a.text_subtle
                            }),
                        )
                        .child(
                            v_flex()
                                .min_w_0()
                                .child(div().font_weight(FontWeight::MEDIUM).child(label))
                                .children(description.map(|d| {
                                    div()
                                        .text_size(px(m.left.meta))
                                        .text_color(a.text_subtle)
                                        .whitespace_normal()
                                        .child(d)
                                })),
                        ),
                );
            }
            if options.is_empty() || custom {
                let key = format!("{request_id}:{index}");
                let placeholder: SharedString = if options.is_empty() {
                    t("agent.question.typeAnswer").into()
                } else {
                    t("agent.question.other").into()
                };
                let input = self
                    .question_inputs
                    .entry(key)
                    .or_insert_with(|| {
                        let entity =
                            cx.new(|cx| TextInput::new(placeholder, false, 8_000, window, cx));
                        let request = request_id.clone();
                        cx.subscribe(
                            &entity,
                            move |s: &mut Self, input, event: &InputEvent, cx| {
                                if !matches!(event, InputEvent::Changed)
                                    || s.data.question_resolving
                                    || s.question_inputs.get(&format!("{request}:{index}"))
                                        != Some(&input)
                                {
                                    return;
                                }
                                if !multiple
                                    && !input.read(cx).text().is_empty()
                                    && let Some(answers) = s.question_answers.get_mut(&request)
                                {
                                    answers.remove(&index);
                                }
                                cx.notify();
                            },
                        )
                        .detach();
                        entity
                    })
                    .clone();
                if input.read(cx).disabled != resolving {
                    if resolving && input.focus_handle(cx).contains_focused(window, cx) {
                        window.blur(cx);
                    }
                    input.update(cx, |field, cx| {
                        field.disabled = resolving;
                        cx.notify();
                    });
                }
                fieldset = fieldset.child(
                    div()
                        .debug_selector(move || format!("agent-question:input:{index}"))
                        .mt(px(visuals::spacing().tight))
                        .child(input),
                );
            }
            card = card.child(fieldset);
        }
        let skip_target = seen.clone();
        let count = questions.len();
        card.child(
            h_flex()
                .justify_end()
                .gap(px(visuals::spacing().tight))
                .mt(px(visuals::spacing().content))
                .child(
                    agent_button(
                        "question-skip",
                        t("agent.question.skip").into(),
                        ButtonTone::Quiet,
                        resolving,
                        &a,
                    )
                    .debug_selector(|| "agent-question:skip".into())
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if !s.accepting_answer(&skip_target) {
                            return;
                        }
                        cx.emit(DockEvent::Answer {
                            seen: skip_target.clone(),
                            resolution: QuestionResolution {
                                rejected: Some(true),
                                ..QuestionResolution::default()
                            },
                        });
                    })),
                )
                .child(
                    agent_button(
                        "question-continue",
                        t("agent.question.continue").into(),
                        ButtonTone::Primary,
                        resolving || !complete,
                        &a,
                    )
                    .debug_selector(|| "agent-question:continue".into())
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if !s.accepting_answer(&seen) {
                            return;
                        }
                        let values: Vec<Vec<String>> = (0..count)
                            .map(|index| s.answer_values(&request_id, index, cx))
                            .collect();
                        cx.emit(DockEvent::Answer {
                            seen: seen.clone(),
                            resolution: QuestionResolution {
                                answers: Some(values),
                                ..QuestionResolution::default()
                            },
                        });
                    })),
                ),
        )
        .child(crate::ui::scrollbar::vertical(
            "agent-interaction-dock-scrollbar",
            &self.question_scroll,
        ))
        .into_any_element()
    }
}
