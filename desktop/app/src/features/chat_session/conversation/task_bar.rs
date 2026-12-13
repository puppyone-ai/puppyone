//! Started collaborative task header bar (`TaskBar`): renders task execution
//! status on the left and optional teammate owner + visibility badge on the
//! right, aligned with the active conversation column.
use super::super::{CHAT_COLUMN_MAX, CHAT_GUTTER};
use crate::features::chat_session::AgentTheme;
use crate::localization::{Arg, bidi_isolate, t, tf};
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::{Icon, PersonMark, Spinner};
use crate::workspace::cloud::machines::{mark_initial, mark_tone};
use gpui::{prelude::*, *};
use gpui_kit::base::h_flex;
use gpui_kit::component::Sizable as _;

/// Execution status chip shown on the left of [`TaskBar`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskBarStatus {
    Draft,
    Running,
    WaitingApproval,
    Done,
    Failed,
}

/// Visibility pill shown on the right of [`TaskBar`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskVisibility {
    TeamVisible,
    Private,
}

/// Optional teammate attribution shown beside the visibility pill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskOwner {
    pub display_name: String,
    pub tone_key: String,
}

/// Pure presentation header bar for started collaborative tasks.
#[derive(IntoElement)]
pub struct TaskBar {
    width: f32,
    gutter: f32,
    status: TaskBarStatus,
    owner: Option<TaskOwner>,
    visibility: TaskVisibility,
}

impl TaskBar {
    pub fn new(status: TaskBarStatus, visibility: TaskVisibility) -> Self {
        Self {
            width: CHAT_COLUMN_MAX,
            gutter: CHAT_GUTTER,
            status,
            owner: None,
            visibility,
        }
    }

    pub fn column(mut self, width: f32, gutter: f32) -> Self {
        self.width = width;
        self.gutter = gutter;
        self
    }

    pub fn owner(mut self, owner: Option<TaskOwner>) -> Self {
        self.owner = owner;
        self
    }
}

impl RenderOnce for TaskBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let m = theme::ty();

        let status_chip: Option<AnyElement> = match self.status {
            TaskBarStatus::Draft => None,
            TaskBarStatus::Running => Some(
                h_flex()
                    .debug_selector(|| "hosted-task-status-running".into())
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(m.left.meta))
                    .text_color(a.text_muted)
                    .child(Spinner::new(
                        "hosted-task-status-spinner",
                        theme::alpha(palette.muted, 0.35),
                        palette.text,
                    ))
                    .child(t("cloud.agent.task.statusWorking"))
                    .into_any_element(),
            ),
            TaskBarStatus::WaitingApproval => Some(
                h_flex()
                    .debug_selector(|| "hosted-task-status-waiting".into())
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(m.left.meta))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(a.accent)
                    .child(div().size(px(6.)).rounded_full().bg(a.accent))
                    .child(t("cloud.agent.task.statusWaiting"))
                    .into_any_element(),
            ),
            TaskBarStatus::Done => Some(
                h_flex()
                    .debug_selector(|| "hosted-task-status-done".into())
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(m.left.meta))
                    .text_color(a.text_subtle)
                    .child(Icon::new("check").with_size(px(12.)).color(a.text_subtle))
                    .child(t("cloud.agent.task.statusDone"))
                    .into_any_element(),
            ),
            TaskBarStatus::Failed => Some(
                h_flex()
                    .debug_selector(|| "hosted-task-status-failed".into())
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(m.left.meta))
                    .text_color(palette.danger)
                    .child(
                        Icon::new("circle-alert")
                            .with_size(px(12.))
                            .color(palette.danger),
                    )
                    .child(t("cloud.agent.failed"))
                    .into_any_element(),
            ),
        };

        let owner_chip = self.owner.map(|owner| {
            let label = tf(
                "cloud.agent.task.ownerTag",
                &[("name", Arg::Text(bidi_isolate(&owner.display_name)))],
            );
            h_flex()
                .debug_selector(|| "hosted-task-owner".into())
                .items_center()
                .gap(px(6.))
                .text_size(px(m.left.meta))
                .text_color(a.text_muted)
                .child(
                    PersonMark::new(
                        mark_tone(&owner.tone_key) as usize,
                        mark_initial(&owner.display_name),
                    )
                    .side(16.),
                )
                .child(label)
        });

        let visibility_chip = {
            let (selector, icon, label) = match self.visibility {
                TaskVisibility::TeamVisible => {
                    ("hosted-team-badge", "users", "cloud.agent.task.teamVisible")
                }
                TaskVisibility::Private => (
                    "hosted-private-badge",
                    "lock-keyhole",
                    "cloud.agent.task.onlyYou",
                ),
            };
            h_flex()
                .debug_selector(move || selector.into())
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
                .child(Icon::new(icon).with_size(px(12.)).color(a.text_muted))
                .child(t(label))
        };

        let row = h_flex()
            .w_full()
            .max_w(px(self.width))
            .mx_auto()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .child(h_flex().items_center().gap(px(8.)).children(status_chip))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(10.))
                    .children(owner_chip)
                    .child(visibility_chip),
            );

        div()
            .w_full()
            .flex_shrink_0()
            .px(px(self.gutter))
            .py(px(7.))
            .border_b_1()
            .border_color(a.border_subtle)
            .child(row)
    }
}
