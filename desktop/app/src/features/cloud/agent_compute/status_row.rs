//! Draws the one line under the cloud composer that says what the chosen CLI
//! is waiting on (core's `CloudStatusRow`: getting ready, the sign-in code,
//! or why it failed).
//!
//! It is the only place this status appears (the session menu only offers the
//! sign-in), it never locks the composer, and it disappears once the CLI is
//! signed in on this computer.

use super::store::global_personal_agent;
use super::{StatusAction, StatusTone, cloud_status_row_model};
use crate::features::chat_session::AgentTheme;
use crate::localization::{cjk_spaced, t};
use crate::theme::{self, metric};
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Spinner;
use gpui::{prelude::*, *};
use gpui_kit::base::{Button, h_flex};

/// The cloud computer's name as the person knows it, or "this cloud computer",
/// spaced for the current locale's sentences ([`cjk_spaced`]).
pub fn cloud_computer_name(project_id: &str, cx: &App) -> String {
    let name = crate::features::cloud::catalog::name_of(project_id, cx)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| t("cloud.agentCompute.thisComputer").to_owned());
    cjk_spaced(&name)
}

fn row_button(
    id: SharedString,
    label: SharedString,
    primary: bool,
    a: &AgentTheme,
    pal: &theme::Theme,
) -> Button {
    let (bg, fg, hover) = if primary {
        (a.text, pal.text_inverse, theme::alpha(a.text, 0.88))
    } else {
        (a.control_surface, a.text, pal.control_hover)
    };
    let selector = id.clone();
    Button::new(id)
        .debug_selector(move || selector.to_string())
        .accessibility_label(label.clone())
        .h(px(24.))
        .px(px(9.))
        .rounded(px(metric::CONTROL_RADIUS))
        .bg(bg)
        .when(!primary, |b| b.border_1().border_color(a.border_subtle))
        .text_size(px(12.))
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .cursor(theme::clickable_cursor())
        .hover(move |s| s.bg(hover))
        .child(label)
}

/// Renders the status row for `project_id`, or `None` when there is nothing
/// to say. `auto_send` says the composer holds a sent message that goes out
/// on its own once the CLI is ready.
pub fn render_cloud_status_row(
    project_id: &str,
    auto_send: bool,
    cx: &mut App,
) -> Option<AnyElement> {
    let store_entity = global_personal_agent(cx);
    let computer = cloud_computer_name(project_id, cx);
    let model = cloud_status_row_model(store_entity.read(cx), project_id, &computer, auto_send)?;
    let pal = cx.palette();
    let a = AgentTheme::new(&pal);
    let cli = model.cli;

    let leading = match model.tone {
        StatusTone::Busy => Some(
            div()
                .flex_shrink_0()
                .child(Spinner::new(
                    "cloud-status-spinner",
                    a.border_subtle,
                    a.text_subtle,
                ))
                .into_any_element(),
        ),
        StatusTone::Failed => Some(
            div()
                .flex_shrink_0()
                .size(px(6.))
                .rounded_full()
                .bg(pal.danger)
                .into_any_element(),
        ),
        StatusTone::Waiting => None,
    };

    let code_chip = model.code.clone().map(|code| {
        div()
            .debug_selector(|| "cloud-status-code".into())
            .flex_shrink_0()
            .px(px(8.))
            .py(px(2.))
            .rounded(px(metric::CONTROL_RADIUS))
            .bg(a.control_surface)
            .border_1()
            .border_color(a.border_subtle)
            .font_family(theme::mono())
            .text_size(px(13.))
            .line_height(px(18.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(a.text)
            .child(code)
    });

    let buttons = model.actions.iter().map(|action| {
        let store = store_entity.clone();
        let pid = project_id.to_owned();
        match action {
            StatusAction::SignIn { label } => row_button(
                "cloud-status-sign-in".into(),
                label.clone().into(),
                true,
                &a,
                &pal,
            )
            .on_click(move |_, _, cx| {
                store.update(cx, |s, cx| s.request_sign_in(&pid, cli, cx));
            }),
            StatusAction::Copy => {
                let code = model.code.clone().unwrap_or_default();
                row_button(
                    "cloud-status-copy".into(),
                    t("cloud.personalAgent.copyCode").into(),
                    false,
                    &a,
                    &pal,
                )
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                })
            }
            StatusAction::Reopen => row_button(
                "cloud-status-reopen".into(),
                t("cloud.agentCompute.status.reopen").into(),
                false,
                &a,
                &pal,
            )
            .on_click(move |_, _, cx| {
                store.update(cx, |s, cx| s.reopen_sign_in_page(&pid, cx));
            }),
            StatusAction::Retry => row_button(
                "cloud-status-retry".into(),
                t("cloud.personalAgent.retry").into(),
                false,
                &a,
                &pal,
            )
            .on_click(move |_, _, cx| {
                store.update(cx, |s, cx| s.retry_setup(&pid, cli, cx));
            }),
        }
    });

    let text_color = if model.tone == StatusTone::Failed {
        pal.danger
    } else {
        a.text
    };
    Some(
        h_flex()
            .debug_selector(|| "cloud-status-row".into())
            .w_full()
            .min_h(px(40.))
            .px(px(12.))
            .py(px(8.))
            .gap(px(8.))
            .items_center()
            .rounded(px(metric::CARD_RADIUS))
            .bg(theme::mix(
                a.text,
                a.canvas,
                if pal.dark { 0.03 } else { 0.025 },
            ))
            .border_1()
            .border_color(theme::alpha(a.border_subtle, 0.75))
            .children(leading)
            .child(
                div()
                    .min_w_0()
                    .flex_shrink(1.)
                    .truncate()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(text_color)
                    .child(model.text),
            )
            .child(div().flex_1().min_w(px(8.)))
            .children(model.hint.map(|hint| {
                div()
                    .flex_shrink_0()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(a.text_subtle)
                    .child(hint)
            }))
            .children(code_chip)
            .children(buttons)
            .into_any_element(),
    )
}
