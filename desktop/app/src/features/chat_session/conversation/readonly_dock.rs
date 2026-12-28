//! Read-only footer dock (`ReadOnlyTaskDock`) rendered inside
//! [`super::ChatSessionShell`] when viewing a teammate's task on a shared Team
//! Cloud Computer, offering two explicit actions: fork into a new task or take
//! over ownership.
use crate::features::chat_session::{AgentTheme, ButtonTone, agent_button};
use crate::localization::{Arg, bidi_isolate, t, tf};
use crate::theme::{self, metric};
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::PersonMark;
use po_client::cloud_access::organizations::{mark_initial, mark_tone};
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use std::rc::Rc;

type Handler = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;

/// Pure presentation footer card for read-only teammate sessions.
#[derive(IntoElement)]
pub struct ReadOnlyTaskDock {
    owner_name: Option<String>,
    owner_tone_key: String,
    taking_over: bool,
    on_fork: Handler,
    on_takeover: Handler,
}

impl ReadOnlyTaskDock {
    pub fn new(
        owner_name: Option<String>,
        owner_tone_key: impl Into<String>,
        taking_over: bool,
        on_fork: impl Fn(&mut Window, &mut App) + 'static,
        on_takeover: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            owner_name,
            owner_tone_key: owner_tone_key.into(),
            taking_over,
            on_fork: Rc::new(on_fork),
            on_takeover: Rc::new(on_takeover),
        }
    }
}

impl RenderOnce for ReadOnlyTaskDock {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let m = theme::ty();

        let notice = match &self.owner_name {
            Some(name) => tf(
                "cloud.agent.task.readOnlyNotice",
                &[("name", Arg::Text(bidi_isolate(name)))],
            ),
            None => t("cloud.agent.task.readOnlySomeone").to_owned(),
        };
        let avatar_label = self
            .owner_name
            .as_deref()
            .unwrap_or_else(|| t("cloud.agent.sender.teammate"));
        let takeover_label = if self.taking_over {
            t("cloud.agent.task.takingOver")
        } else {
            t("cloud.agent.task.takeOver")
        };
        let on_fork = self.on_fork;
        let on_takeover = self.on_takeover;
        let taking_over = self.taking_over;

        v_flex()
            .debug_selector(|| "hosted-readonly-dock".into())
            .w_full()
            .gap(px(10.))
            .px(px(14.))
            .py(px(12.))
            .rounded(px(metric::CARD_RADIUS))
            .border_1()
            .border_color(a.border_subtle)
            .bg(a.control_surface)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        PersonMark::new(
                            mark_tone(&self.owner_tone_key) as usize,
                            mark_initial(avatar_label),
                        )
                        .side(18.),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .text_size(px(m.right.caption))
                            .line_height(px(m.right.caption_line_height))
                            .text_color(a.text_muted)
                            .child(notice),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        div()
                            .debug_selector(|| "hosted-task-fork".into())
                            .child(
                                agent_button(
                                    "hosted-task-fork",
                                    t("cloud.agent.task.forkNew").into(),
                                    ButtonTone::Secondary,
                                    taking_over,
                                    &a,
                                )
                                .on_click(move |_, window, cx| on_fork(window, cx)),
                            ),
                    )
                    .child(
                        div()
                            .debug_selector(|| "hosted-task-takeover".into())
                            .child(
                                agent_button(
                                    "hosted-task-takeover",
                                    takeover_label.into(),
                                    ButtonTone::Primary,
                                    taking_over,
                                    &a,
                                )
                                .on_click(move |_, window, cx| {
                                    if !taking_over {
                                        on_takeover(window, cx);
                                    }
                                }),
                            ),
                    ),
            )
    }
}
