//! Two-step Cloud CLI setup card (Step 1: install, Step 2: sign in) rendered
//! above the ADE composer whenever the selected Cloud CLI is not ready.

use super::cli_label;
use super::store::{
    GlobalPersonalAgent, PersonalAgentStore, PersonalVmState, global_personal_agent,
};
use crate::features::chat_session::AgentTheme;
use crate::localization::{Arg, t, tf};
use crate::theme;
use crate::ui::{appearance::ActiveAppearance, components::Icon};
use crate::workspace::cloud::agent_compute_api::{
    CliAgentId, CloudCliAuthMethod, DiscoveredCloudCliAgent,
};
use gpui::{prelude::*, *};
use gpui_kit::base::{Button, h_flex, v_flex};
use gpui_kit::component::Sizable as _;

// ---------------------------------------------------------------------------
// Cloud CLI Two-Step Setup Card (Step 3)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupInstallStep {
    Done,
    InProgress { elapsed_secs: Option<u64> },
    Failed { message: String },
    Pending,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupAuthStep {
    WaitingForInstall,
    ReadyToSignIn {
        prefers_device_code: bool,
        expired: bool,
        error: Option<String>,
    },
    DeviceCode {
        code: String,
        verify_url: Option<String>,
    },
    WaitingBrowser,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloudSetupCardModel {
    CheckingStatus {
        cli: CliAgentId,
        agent_name: String,
        unknown_status: bool,
    },
    TwoStep {
        cli: CliAgentId,
        agent_name: String,
        version_hint: Option<String>,
        install: SetupInstallStep,
        auth: SetupAuthStep,
    },
}

/// Returns `true` when the selected Cloud CLI is still being prepared (not
/// installed, installing, checking, unknown, or not signed in) and should lock
/// the chat composer until ready.
pub fn is_cloud_setup_blocking_input(project_id: &str, cx: &App) -> bool {
    cx.try_global::<GlobalPersonalAgent>()
        .is_some_and(|g| cloud_setup_card_model(g.0.read(cx), project_id).is_some())
}

/// Projects the active Cloud CLI's setup state into a pure two-step (or
/// checking-status) view model. Returns `None` once the CLI is signed in or
/// when Hosted `Puppyone Agent` is active.
pub fn cloud_setup_card_model(
    store: &PersonalAgentStore,
    project_id: &str,
) -> Option<CloudSetupCardModel> {
    let cli = store.selected_agent(project_id)?;
    let project = store.project(project_id)?;
    if matches!(project.vm_state, PersonalVmState::Unsupported) {
        return None;
    }
    if project.is_cli_logged_in(cli) {
        return None;
    }
    let agent_name = cli_label(cli).to_owned();
    let discovered = project.discovered_cli(cli);
    let version_hint = discovered
        .and_then(|d| {
            d.wanted_version
                .as_deref()
                .or(d.installed_version.as_deref())
        })
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned);

    // 1. Unknown auth status -> "正在检查…" + Retry (NEVER prompts login).
    if discovered.is_some_and(DiscoveredCloudCliAgent::is_auth_unknown) {
        return Some(CloudSetupCardModel::CheckingStatus {
            cli,
            agent_name,
            unknown_status: true,
        });
    }

    // 2. VM waking / checking / discovering before CLI state is known.
    if project.is_busy_loading()
        && project.installing != Some(cli)
        && project.auth_in_flight.is_none()
    {
        return Some(CloudSetupCardModel::CheckingStatus {
            cli,
            agent_name,
            unknown_status: false,
        });
    }

    let prefers_device_code = cli == CliAgentId::Codex
        || discovered.is_some_and(DiscoveredCloudCliAgent::supports_device_code);

    // 3. Step 1: install state.
    let installed = discovered.is_some_and(|d| d.installed);
    let install = if project.installing == Some(cli) {
        let elapsed_secs = project
            .install_started_at
            .map(|s| s.elapsed().as_secs())
            .filter(|&secs| secs > 0);
        SetupInstallStep::InProgress { elapsed_secs }
    } else if installed {
        SetupInstallStep::Done
    } else if let Some(err) = project
        .last_error
        .as_deref()
        .or_else(|| match &project.vm_state {
            PersonalVmState::Error(msg) => Some(msg.as_str()),
            _ => None,
        })
    {
        SetupInstallStep::Failed {
            message: err.to_owned(),
        }
    } else {
        SetupInstallStep::Pending
    };

    // 4. Step 2: auth state (automatically activates once Step 1 is Done).
    let auth = if !matches!(install, SetupInstallStep::Done) {
        SetupAuthStep::WaitingForInstall
    } else if let Some(active) = project
        .auth_in_flight
        .as_ref()
        .filter(|active| active.cli == cli)
    {
        if let Some(code) = active
            .user_code
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty())
        {
            SetupAuthStep::DeviceCode {
                code: code.to_owned(),
                verify_url: active.auth_url.clone(),
            }
        } else {
            SetupAuthStep::WaitingBrowser
        }
    } else {
        let error = project
            .last_error
            .as_deref()
            .or_else(|| match &project.vm_state {
                PersonalVmState::Error(msg) => Some(msg.as_str()),
                _ => None,
            })
            .map(str::to_owned);
        SetupAuthStep::ReadyToSignIn {
            prefers_device_code,
            expired: discovered.is_some_and(DiscoveredCloudCliAgent::is_expired),
            error,
        }
    };

    Some(CloudSetupCardModel::TwoStep {
        cli,
        agent_name,
        version_hint,
        install,
        auth,
    })
}

fn setup_card_button(
    id: ElementId,
    selector: &'static str,
    label: String,
    primary: bool,
    cx: &App,
) -> Button {
    let pal = cx.palette();
    let a = AgentTheme::new(&pal);
    let bg = if primary { a.text } else { a.control_surface };
    let fg = if primary { pal.text_inverse } else { a.text };
    let hover_bg = if primary {
        theme::alpha(a.text, 0.88)
    } else {
        pal.control_hover
    };
    Button::new(id)
        .debug_selector(move || selector.into())
        .accessibility_label(label.clone())
        .h(px(26.))
        .px(px(10.))
        .rounded(px(7.))
        .bg(bg)
        .when(!primary, |b| b.border_1().border_color(a.border_subtle))
        .text_size(px(12.))
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .cursor(theme::clickable_cursor())
        .hover(move |s| s.bg(hover_bg))
        .child(label)
}

/// Renders the calm two-step setup card directly above the Cloud chat composer
/// when an unready cloud CLI is selected. Uses only existing theme tokens and
/// two font sizes (`13px` primary, `12px` secondary), with zero decorative badges.
pub fn render_cloud_setup_card(project_id: &str, cx: &mut App) -> Option<AnyElement> {
    let store_entity = global_personal_agent(cx);
    let model = cloud_setup_card_model(store_entity.read(cx), project_id)?;
    let pal = cx.palette();
    let a = AgentTheme::new(&pal);

    let card = div()
        .debug_selector(|| "cloud-setup-card".into())
        .w_full()
        .mb(px(12.))
        .px(px(14.))
        .py(px(12.))
        .rounded(px(12.))
        .bg(a.composer_surface)
        .border_1()
        .border_color(a.composer_border);

    match model {
        CloudSetupCardModel::CheckingStatus {
            agent_name,
            unknown_status,
            ..
        } => {
            let text = if unknown_status {
                tf(
                    "cloud.agentCompute.setup.checkingAuth",
                    &[("agent", Arg::Text(agent_name))],
                )
            } else {
                tf(
                    "cloud.agentCompute.setup.preparing",
                    &[("agent", Arg::Text(agent_name))],
                )
            };
            let store = store_entity.clone();
            let pid = project_id.to_owned();
            let retry_btn = unknown_status.then(|| {
                setup_card_button(
                    ElementId::Name("cloud-setup-retry".into()),
                    "cloud-setup-retry",
                    t("cloud.personalAgent.retry").to_owned(),
                    false,
                    cx,
                )
                .on_click(move |_, _, cx| {
                    store.update(cx, |s, cx| s.refresh_agents(&pid, cx));
                })
            });
            Some(
                card.child(
                    h_flex()
                        .debug_selector(|| "cloud-setup-checking".into())
                        .w_full()
                        .min_h(px(28.))
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.))
                                .line_height(px(18.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(a.text)
                                .child(text),
                        )
                        .children(retry_btn),
                )
                .into_any_element(),
            )
        }
        CloudSetupCardModel::TwoStep {
            cli,
            agent_name,
            version_hint,
            install,
            auth,
        } => {
            let install_agent_label = match version_hint {
                Some(ver) => format!("{agent_name} {ver}"),
                None => agent_name.clone(),
            };
            let step1_title = tf(
                "cloud.agentCompute.setup.installTitle",
                &[("agent", Arg::Text(install_agent_label))],
            );
            let step2_title = tf(
                "cloud.agentCompute.setup.loginTitle",
                &[("agent", Arg::Text(agent_name))],
            );

            let mut step1_error: Option<String> = None;
            let step1_right: AnyElement = match install {
                SetupInstallStep::Done => h_flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(pal.success)
                    .child(
                        Icon::new("check")
                            .with_size(px(13.))
                            .stroke(2.0)
                            .color(pal.success),
                    )
                    .child(t("cloud.agentCompute.setup.installedDone"))
                    .into_any_element(),
                SetupInstallStep::InProgress { elapsed_secs } => {
                    let status_text = match elapsed_secs {
                        Some(secs) => {
                            format!("{} ({secs}s)", t("cloud.agentCompute.setup.installing"))
                        }
                        None => t("cloud.agentCompute.setup.installing").to_owned(),
                    };
                    h_flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .w(px(64.))
                                .h(px(5.))
                                .rounded(px(3.))
                                .bg(a.control_surface)
                                .overflow_hidden()
                                .child(div().w(px(40.)).h_full().rounded(px(3.)).bg(a.text_muted)),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(a.text_muted)
                                .child(status_text),
                        )
                        .into_any_element()
                }
                SetupInstallStep::Failed { message } => {
                    step1_error = Some(message);
                    let store = store_entity.clone();
                    let pid = project_id.to_owned();
                    h_flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(pal.danger)
                                .child(t("cloud.agentCompute.setup.installFailed")),
                        )
                        .child(
                            setup_card_button(
                                ElementId::Name("cloud-setup-retry-install".into()),
                                "cloud-setup-retry",
                                t("cloud.personalAgent.retry").to_owned(),
                                false,
                                cx,
                            )
                            .on_click(move |_, _, cx| {
                                store.update(cx, |s, cx| s.install_cli(&pid, cli, cx));
                            }),
                        )
                        .into_any_element()
                }
                SetupInstallStep::Pending => {
                    let store = store_entity.clone();
                    let pid = project_id.to_owned();
                    setup_card_button(
                        ElementId::Name("cloud-setup-install".into()),
                        "cloud-setup-install",
                        t("cloud.agentCompute.setup.installButton").to_owned(),
                        true,
                        cx,
                    )
                    .on_click(move |_, _, cx| {
                        store.update(cx, |s, cx| s.install_cli(&pid, cli, cx));
                    })
                    .into_any_element()
                }
            };

            let step2_muted = matches!(auth, SetupAuthStep::WaitingForInstall);
            let mut step2_error: Option<String> = None;
            let step2_right: AnyElement = match auth {
                SetupAuthStep::WaitingForInstall => div()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(a.text_subtle)
                    .child(t("cloud.agentCompute.setup.waitingInstall"))
                    .into_any_element(),
                SetupAuthStep::ReadyToSignIn {
                    prefers_device_code,
                    error,
                    ..
                } => {
                    step2_error = error;
                    let store = store_entity.clone();
                    let pid = project_id.to_owned();
                    let method = if prefers_device_code {
                        CloudCliAuthMethod::DeviceCode
                    } else {
                        CloudCliAuthMethod::Loopback
                    };
                    let label = if prefers_device_code {
                        t("cloud.agentCompute.setup.loginDevice").to_owned()
                    } else {
                        t("cloud.agentCompute.setup.loginBrowser").to_owned()
                    };
                    setup_card_button(
                        ElementId::Name("cloud-setup-login".into()),
                        "cloud-setup-login",
                        label,
                        true,
                        cx,
                    )
                    .on_click(move |_, _, cx| {
                        store.update(cx, |s, cx| {
                            s.start_oauth_login_with_method(&pid, cli, method, cx);
                        });
                    })
                    .into_any_element()
                }
                SetupAuthStep::DeviceCode { code, verify_url } => {
                    let code_for_copy = code.clone();
                    let store_cancel = store_entity.clone();
                    let pid_cancel = project_id.to_owned();
                    let open_btn = verify_url.map(|url| {
                        setup_card_button(
                            ElementId::Name("cloud-setup-open-verify".into()),
                            "cloud-setup-open-verify",
                            t("cloud.personalAgent.openVerifyPage").to_owned(),
                            true,
                            cx,
                        )
                        .on_click(move |_, _, _| {
                            let _ = crate::platform::desktop::open_url(&url);
                        })
                    });
                    h_flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .debug_selector(|| "cloud-setup-device-code".into())
                                .px(px(8.))
                                .py(px(3.))
                                .rounded(px(6.))
                                .bg(a.control_surface)
                                .border_1()
                                .border_color(a.border_subtle)
                                .text_size(px(13.))
                                .line_height(px(18.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(a.text)
                                .child(code),
                        )
                        .child(
                            setup_card_button(
                                ElementId::Name("cloud-setup-copy-code".into()),
                                "cloud-setup-copy-code",
                                t("cloud.personalAgent.copyCode").to_owned(),
                                false,
                                cx,
                            )
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    code_for_copy.clone(),
                                ));
                            }),
                        )
                        .children(open_btn)
                        .child(
                            setup_card_button(
                                ElementId::Name("cloud-setup-cancel-device".into()),
                                "cloud-setup-cancel",
                                t("cloud.personalAgent.cancelAuth").to_owned(),
                                false,
                                cx,
                            )
                            .on_click(move |_, _, cx| {
                                store_cancel
                                    .update(cx, |s, cx| s.cancel_oauth_login(&pid_cancel, cx));
                            }),
                        )
                        .into_any_element()
                }
                SetupAuthStep::WaitingBrowser => {
                    let store_cancel = store_entity.clone();
                    let pid_cancel = project_id.to_owned();
                    h_flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(a.text_muted)
                                .child(t("cloud.agentCompute.setup.waitingBrowser")),
                        )
                        .child(
                            setup_card_button(
                                ElementId::Name("cloud-setup-cancel-browser".into()),
                                "cloud-setup-cancel",
                                t("cloud.personalAgent.cancelAuth").to_owned(),
                                false,
                                cx,
                            )
                            .on_click(move |_, _, cx| {
                                store_cancel
                                    .update(cx, |s, cx| s.cancel_oauth_login(&pid_cancel, cx));
                            }),
                        )
                        .into_any_element()
                }
            };

            let step1_block = v_flex()
                .debug_selector(|| "cloud-setup-step-1".into())
                .w_full()
                .gap(px(6.))
                .child(
                    h_flex()
                        .w_full()
                        .min_h(px(28.))
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap(px(10.))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(12.))
                                        .line_height(px(16.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(a.text_subtle)
                                        .child(t("cloud.agentCompute.setup.step1")),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.))
                                        .line_height(px(18.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(a.text)
                                        .child(step1_title),
                                ),
                        )
                        .child(div().flex_shrink_0().child(step1_right)),
                )
                .children(step1_error.map(|msg| {
                    div()
                        .pl(px(52.))
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(pal.danger)
                        .whitespace_normal()
                        .child(msg)
                }));

            let step2_block = v_flex()
                .debug_selector(|| "cloud-setup-step-2".into())
                .w_full()
                .pt(px(10.))
                .border_t_1()
                .border_color(a.border_subtle)
                .gap(px(6.))
                .child(
                    h_flex()
                        .w_full()
                        .min_h(px(28.))
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap(px(10.))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(12.))
                                        .line_height(px(16.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(a.text_subtle)
                                        .child(t("cloud.agentCompute.setup.step2")),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.))
                                        .line_height(px(18.))
                                        .font_weight(if step2_muted {
                                            FontWeight::NORMAL
                                        } else {
                                            FontWeight::MEDIUM
                                        })
                                        .text_color(if step2_muted { a.text_muted } else { a.text })
                                        .child(step2_title),
                                ),
                        )
                        .child(div().flex_shrink_0().child(step2_right)),
                )
                .children(step2_error.map(|msg| {
                    div()
                        .pl(px(52.))
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(pal.danger)
                        .whitespace_normal()
                        .child(msg)
                }));

            Some(
                card.child(
                    v_flex()
                        .w_full()
                        .gap(px(10.))
                        .child(step1_block)
                        .child(step2_block),
                )
                .into_any_element(),
            )
        }
    }
}
