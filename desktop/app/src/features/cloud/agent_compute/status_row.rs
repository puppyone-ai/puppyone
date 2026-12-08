//! The one line under the cloud composer that says what the chosen CLI is
//! waiting on: getting ready, the sign-in code, or why it failed.
//!
//! It is the only place this status appears (the session menu only offers the
//! sign-in), it never locks the composer, and it disappears once the CLI is
//! signed in on this computer.

use super::cli_label;
use super::readiness::{CloudCliReadiness, cli_account_name, cloud_cli_readiness};
use super::store::{PersonalAgentStore, global_personal_agent};
use crate::features::chat_session::AgentTheme;
use crate::localization::{Arg, cjk_spaced, t, tf};
use crate::theme::{self, metric};
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Spinner;
use crate::workspace::cloud::agent_compute_api::CliAgentId;
use gpui::{prelude::*, *};
use gpui_kit::base::{Button, h_flex};

/// How the row's leading mark reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusTone {
    /// Something is running: a spinner.
    Busy,
    /// Waiting on the person: no mark.
    Waiting,
    /// It failed: a red dot.
    Failed,
}

/// A button at the row's end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatusAction {
    /// Wake, install and sign in (`登录 ChatGPT`).
    SignIn {
        label: String,
    },
    Copy,
    /// Open the waiting sign-in page again.
    Reopen,
    Retry,
}

/// What the status row shows for the selected Cloud CLI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudStatusRow {
    pub cli: CliAgentId,
    pub tone: StatusTone,
    pub text: String,
    /// Quiet trailing note (`好了会自动打开登录页`).
    pub hint: Option<String>,
    /// One-time device code to paste on the sign-in page.
    pub code: Option<String>,
    pub actions: Vec<StatusAction>,
}

/// The row for `project_id`'s selected CLI, or `None` for the hosted Agent,
/// an unsupported server, or a signed-in CLI. `computer` names the cloud
/// computer; `auto_send` says a sent message is waiting for readiness.
pub fn cloud_status_row_model(
    store: &PersonalAgentStore,
    project_id: &str,
    computer: &str,
    auto_send: bool,
) -> Option<CloudStatusRow> {
    let cli = store.selected_agent(project_id)?;
    cloud_status_row_for(store, project_id, cli, computer, auto_send)
}

/// The row for a given `cli` (a conversation pinned to one CLI asks for its
/// own, whichever CLI the computer's picker has selected).
pub fn cloud_status_row_for(
    store: &PersonalAgentStore,
    project_id: &str,
    cli: CliAgentId,
    computer: &str,
    auto_send: bool,
) -> Option<CloudStatusRow> {
    let default_project = Default::default();
    let project = store.project(project_id).unwrap_or(&default_project);
    if matches!(project.vm_state, super::store::PersonalVmState::Unsupported) {
        return None;
    }
    let agent = cli_label(cli).to_owned();
    let account = cli_account_name(cli).to_owned();
    let args = |extra: &[(&'static str, String)]| -> Vec<(&'static str, Arg)> {
        let mut args = vec![
            ("agent", Arg::Text(agent.clone())),
            ("computer", Arg::Text(computer.to_owned())),
            ("account", Arg::Text(account.clone())),
        ];
        args.extend(extra.iter().map(|(k, v)| (*k, Arg::Text(v.clone()))));
        args
    };
    let say = |key: &str| tf(key, &args(&[]));
    let row = |tone, text: String, actions| CloudStatusRow {
        cli,
        tone,
        text,
        hint: None,
        code: None,
        actions,
    };
    Some(match cloud_cli_readiness(project, cli) {
        CloudCliReadiness::Ready => return None,
        CloudCliReadiness::Preparing => CloudStatusRow {
            hint: if project.sign_in_requested == Some(cli) {
                Some(t("cloud.agentCompute.status.thenSignIn").to_owned())
            } else if auto_send {
                Some(t("cloud.agentCompute.status.thenSend").to_owned())
            } else {
                None
            },
            ..row(
                StatusTone::Busy,
                say("cloud.agentCompute.status.preparing"),
                vec![],
            )
        },
        CloudCliReadiness::NeedsSignIn { expired } => row(
            StatusTone::Waiting,
            say(if expired {
                "cloud.agentCompute.status.signedOut"
            } else {
                "cloud.agentCompute.status.needsSignIn"
            }),
            vec![StatusAction::SignIn {
                label: say(if expired {
                    "cloud.agentCompute.signInAgain"
                } else {
                    "cloud.agentCompute.signIn"
                }),
            }],
        ),
        CloudCliReadiness::SigningIn {
            code: Some(code),
            url,
        } => CloudStatusRow {
            code: Some(code),
            ..row(
                StatusTone::Busy,
                t("cloud.agentCompute.status.pasteCode").to_owned(),
                std::iter::once(StatusAction::Copy)
                    .chain(url.map(|_| StatusAction::Reopen))
                    .collect(),
            )
        },
        CloudCliReadiness::SigningIn {
            code: None,
            url: Some(_),
        } => row(
            StatusTone::Busy,
            t("cloud.agentCompute.status.authorize").to_owned(),
            vec![StatusAction::Reopen],
        ),
        CloudCliReadiness::SigningIn {
            code: None,
            url: None,
        } => row(
            StatusTone::Busy,
            say("cloud.agentCompute.status.openingSignIn"),
            vec![],
        ),
        CloudCliReadiness::CheckingSignIn => row(
            StatusTone::Busy,
            say("cloud.agentCompute.status.checkingSignIn"),
            vec![StatusAction::Retry],
        ),
        CloudCliReadiness::SigningOut => row(
            StatusTone::Busy,
            say("cloud.agentCompute.status.signingOut"),
            vec![],
        ),
        CloudCliReadiness::NoModels => row(
            StatusTone::Failed,
            say("cloud.agentCompute.status.noModels"),
            vec![StatusAction::Retry],
        ),
        CloudCliReadiness::Failed { message } => row(
            StatusTone::Failed,
            tf(
                "cloud.agentCompute.status.failed",
                &args(&[("reason", message)]),
            ),
            vec![StatusAction::Retry],
        ),
        CloudCliReadiness::NotOffered => row(
            StatusTone::Failed,
            say("cloud.agentCompute.status.notOffered"),
            vec![],
        ),
    })
}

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
