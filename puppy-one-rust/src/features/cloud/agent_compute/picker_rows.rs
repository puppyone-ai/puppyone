//! Model picker installation rows, trigger chip summaries, and Cloud session
//! menu notices for Cloud Agent Compute.

use super::store::{PersonalAgentStore, PersonalVmState, ProjectPersonalAgent};
use super::{
    DEFAULT_CLOUD_BYO_AGENTS, cli_icon_key, cli_label, cloud_byo_agent_from_installation_id,
    cloud_byo_installation, cloud_byo_installation_id, reasoning_effort_as_str,
};
use crate::agent::connections::legacy_local_agent_inventory::Installation;
use crate::features::chat_session::session_menu::{
    self, AgentChoice, SessionMenu, SessionMenuNotice,
};
use crate::features::cloud::agent::hosted_installation;
use crate::localization::{Arg, t, tf};
use crate::ui::form_input::TextInput;
use crate::workspace::cloud::agent_compute_api::{
    CliAgentId, CloudCliAuthMethod, DiscoveredCloudCliAgent, ReasoningEffort,
};
use gpui::*;
use std::collections::HashSet;
use std::rc::Rc;

// ---------------------------------------------------------------------------
// Shared Cloud Computer Model Picker Builders (Launcher + Active Cloud Chat)
// ---------------------------------------------------------------------------

/// Visible agent installations for a Cloud Computer's model picker:
/// Hosted `Puppyone Agent` first, followed by Personal BYO CLIs unless the
/// server explicitly reported `Unsupported` (404/405).
pub fn cloud_visible_installations(
    store: &PersonalAgentStore,
    project_id: &str,
) -> Vec<Installation> {
    let mut list = vec![hosted_installation()];
    let project = store.project(project_id);
    if matches!(
        project.map(|p| &p.vm_state),
        Some(PersonalVmState::Unsupported)
    ) {
        return list;
    }
    let mut seen: HashSet<CliAgentId> = HashSet::new();
    for &cli in DEFAULT_CLOUD_BYO_AGENTS {
        seen.insert(cli);
        list.push(cloud_byo_installation(cli));
    }
    if let Some(project) = project {
        for agent in &project.agents {
            if let Some(cli) = cloud_byo_agent_from_installation_id(&agent.id)
                && (agent.installed || agent.installable)
                && seen.insert(cli)
            {
                list.push(cloud_byo_installation(cli));
            }
        }
    }
    list
}

/// Active installation for a Cloud Computer's composer (`Puppyone Agent` by
/// default, or the chosen Personal BYO CLI).
pub fn cloud_active_installation(store: &PersonalAgentStore, project_id: &str) -> Installation {
    match store.selected_agent(project_id) {
        Some(cli) => cloud_byo_installation(cli),
        None => hosted_installation(),
    }
}

/// Composer trigger summary `(icon_key, label, secondary_effort_or_hint)` for
/// a Cloud Computer.
pub fn cloud_trigger_summary(
    store: &PersonalAgentStore,
    project_id: &str,
) -> (Option<&'static str>, String, Option<String>) {
    let Some(cli) = store.selected_agent(project_id) else {
        let hosted = hosted_installation();
        return (Some(hosted.runtime.icon_key()), hosted.label, None);
    };
    let icon = Some(cli_icon_key(cli));
    let fallback = cli_label(cli);
    let Some(project) = store.project(project_id) else {
        return (icon, fallback.to_owned(), None);
    };
    let controls = project.controls_for(cli);
    if !controls.is_empty() {
        let (label, effort) = session_menu::trigger_summary(&controls, fallback);
        return (icon, label, effort);
    }
    let hint = if project.installing == Some(cli) {
        Some(t("cloud.personalAgent.installingChip").to_owned())
    } else if matches!(project.vm_state, PersonalVmState::Waking) {
        Some(t("cloud.personalAgent.startingVmChip").to_owned())
    } else if matches!(project.vm_state, PersonalVmState::Checking) || project.discovering {
        Some(t("cloud.personalAgent.checkingChip").to_owned())
    } else if project.discovered_cli(cli).is_some_and(|a| !a.installed) {
        Some(t("cloud.personalAgent.notInstalledChip").to_owned())
    } else if project
        .discovered_cli(cli)
        .is_some_and(DiscoveredCloudCliAgent::is_auth_unknown)
    {
        Some(t("cloud.personalAgent.checkingChip").to_owned())
    } else if project
        .discovered_cli(cli)
        .is_some_and(|a| a.installed && !a.is_logged_in())
    {
        Some(t("cloud.personalAgent.signInChip").to_owned())
    } else {
        None
    };
    (icon, fallback.to_owned(), hint)
}

/// Composer trigger summary `(icon_key, label, secondary_effort_or_hint)` for
/// a pinned Personal BYO conversation (reflecting its own saved `cli`/`model`/
/// `effort` at `0ms` even after restart before the VM is probed).
pub fn cloud_pinned_byo_trigger_summary(
    store: &PersonalAgentStore,
    project_id: &str,
    cli: CliAgentId,
    saved_model: Option<&str>,
    saved_effort: Option<ReasoningEffort>,
) -> (Option<&'static str>, String, Option<String>) {
    let icon = Some(cli_icon_key(cli));
    let fallback = cli_label(cli);
    if let Some(project) = store.project(project_id) {
        let controls = project.controls_for_with_selection(cli, saved_model, saved_effort);
        if !controls.is_empty() {
            let (label, effort) = session_menu::trigger_summary(&controls, fallback);
            return (icon, label, effort);
        }
        let hint = if project.installing == Some(cli) {
            Some(t("cloud.personalAgent.installingChip").to_owned())
        } else if matches!(project.vm_state, PersonalVmState::Waking) {
            Some(t("cloud.personalAgent.startingVmChip").to_owned())
        } else if matches!(project.vm_state, PersonalVmState::Checking) || project.discovering {
            Some(t("cloud.personalAgent.checkingChip").to_owned())
        } else if project.discovered_cli(cli).is_some_and(|a| !a.installed) {
            Some(t("cloud.personalAgent.notInstalledChip").to_owned())
        } else if project
            .discovered_cli(cli)
            .is_some_and(DiscoveredCloudCliAgent::is_auth_unknown)
        {
            Some(t("cloud.personalAgent.checkingChip").to_owned())
        } else if project
            .discovered_cli(cli)
            .is_some_and(|a| a.installed && !a.is_logged_in())
        {
            Some(t("cloud.personalAgent.signInChip").to_owned())
        } else {
            saved_effort
                .map(|e| crate::features::chat_session::effort_label(reasoning_effort_as_str(e)))
        };
        let label = saved_model
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(session_menu::clean_model_label)
            .unwrap_or_else(|| fallback.to_owned());
        return (icon, label, hint);
    }
    let label = saved_model
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(session_menu::clean_model_label)
        .unwrap_or_else(|| fallback.to_owned());
    let effort = saved_effort
        .map(|e| crate::features::chat_session::effort_label(reasoning_effort_as_str(e)));
    (icon, label, effort)
}

/// Builds a conversation-scoped [`SessionMenu`] for a started/restored Personal
/// BYO chat: keeps the conversation pinned to `cli` (no agent switching rail,
/// matching `This Mac`), while letting the user switch Model and Reasoning
/// Effort and inspecting auth/VM status.
#[allow(clippy::too_many_arguments)]
pub fn cloud_pinned_byo_session_menu(
    prefix: &'static str,
    project_id: String,
    cli: CliAgentId,
    saved_model: Option<String>,
    saved_effort: Option<ReasoningEffort>,
    store_entity: Entity<PersonalAgentStore>,
    query: Option<Entity<TextInput>>,
    disabled: bool,
    on_session_control: session_menu::ChooseControl,
    cx: &mut App,
) -> SessionMenu {
    let store = store_entity.read(cx);
    let project_snapshot = store.project(&project_id).cloned().unwrap_or_default();
    let controls =
        project_snapshot.controls_for_with_selection(cli, saved_model.as_deref(), saved_effort);
    let notice = build_cloud_menu_notice(&project_id, Some(cli), &project_snapshot, &store_entity);

    let store_for_control = store_entity.clone();
    let project_for_control = project_id;
    let on_control: session_menu::ChooseControl = Rc::new(move |id, value, window, cx| {
        store_for_control.update(cx, |s, cx| {
            s.select_control_for_cli(&project_for_control, cli, id, value.clone(), cx)
        });
        on_session_control(id, value, window, cx);
    });

    SessionMenu {
        prefix,
        agents: Vec::new(),
        current_agent: Some(cloud_byo_installation_id(cli).to_owned()),
        on_agent: None,
        models_caption: Some(cli_label(cli).into()),
        controls,
        loading: project_snapshot.is_busy_loading(),
        query,
        show_mode: false,
        on_control,
        disabled,
        notice,
    }
}

/// Builds the complete [`SessionMenu`] for a Cloud Computer (shared between the
/// L1 Hero Composer and active [`crate::features::chat_session::UnifiedChatConversation`]s).
#[allow(clippy::too_many_arguments)]
pub fn cloud_session_menu(
    prefix: &'static str,
    project_id: String,
    store_entity: Entity<PersonalAgentStore>,
    query: Option<Entity<TextInput>>,
    disabled: bool,
    mut row_focus: impl FnMut(&'static str, &mut App) -> Option<FocusHandle>,
    cx: &mut App,
) -> SessionMenu {
    let store = store_entity.read(cx);
    let visible = cloud_visible_installations(store, &project_id);
    let active = cloud_active_installation(store, &project_id);
    let selected_cli = store.selected_agent(&project_id);
    let project_snapshot = store.project(&project_id).cloned().unwrap_or_default();

    let agents: Vec<AgentChoice> = visible
        .iter()
        .map(|inst| AgentChoice {
            id: inst.id.to_owned(),
            label: inst.label.clone().into(),
            icon_key: inst.runtime.icon_key().to_owned(),
            available: true,
            focus: row_focus(inst.id, cx),
        })
        .collect();

    let controls = selected_cli
        .map(|cli| project_snapshot.controls_for(cli))
        .unwrap_or_default();

    let notice =
        build_cloud_menu_notice(&project_id, selected_cli, &project_snapshot, &store_entity);

    let store_for_agent = store_entity.clone();
    let project_for_agent = project_id.clone();
    let query_for_agent = query.clone();
    let on_agent: session_menu::ChooseAgent = Rc::new(move |id, _, cx| {
        let cli = cloud_byo_agent_from_installation_id(&id);
        store_for_agent.update(cx, |s, cx| s.select_agent(&project_for_agent, cli, cx));
        if let Some(q) = query_for_agent.as_ref() {
            q.update(cx, |input, cx| input.clear(cx));
        }
    });

    let store_for_control = store_entity.clone();
    let project_for_control = project_id;
    let on_control: session_menu::ChooseControl = Rc::new(move |id, value, _, cx| {
        store_for_control.update(cx, |s, cx| {
            s.select_control(&project_for_control, id, value, cx)
        });
    });

    SessionMenu {
        prefix,
        agents,
        current_agent: Some(active.id.to_owned()),
        on_agent: Some(on_agent),
        models_caption: None,
        controls,
        loading: selected_cli.is_some() && project_snapshot.is_busy_loading(),
        query,
        show_mode: false,
        on_control,
        disabled,
        notice,
    }
}

pub(super) fn build_cloud_menu_notice(
    project_id: &str,
    selected_cli: Option<CliAgentId>,
    project: &ProjectPersonalAgent,
    store_entity: &Entity<PersonalAgentStore>,
) -> Option<SessionMenuNotice> {
    let Some(cli) = selected_cli else {
        // Hosted Cloud Agent: show subtle "Managed cloud" pill and fall through
        // to the standard "Default ✓" row.
        return Some(SessionMenuNotice {
            badge: Some(t("cloud.personalAgent.managedCloud").into()),
            selector: "cloud-hosted-notice",
            ..Default::default()
        });
    };

    let badge = Some(t("cloud.personalAgent.personalQuota").into());
    let agent_name = cli_label(cli);
    let prefers_device_code = cli == CliAgentId::Codex
        || project
            .discovered_cli(cli)
            .is_some_and(DiscoveredCloudCliAgent::supports_device_code);

    // 1. OAuth sign-in currently waiting on device-code confirmation or browser redirect.
    if let Some(active) = project
        .auth_in_flight
        .as_ref()
        .filter(|active| active.cli == cli)
    {
        let store = store_entity.clone();
        let pid = project_id.to_owned();
        if let Some(code) = active.user_code.as_deref().filter(|c| !c.trim().is_empty()) {
            let verify_url = active.auth_url.clone();
            return Some(SessionMenuNotice {
                badge,
                message: t("cloud.personalAgent.waitingDeviceCode").into(),
                code_display: Some(code.to_owned().into()),
                action_label: verify_url
                    .as_ref()
                    .map(|_| t("cloud.personalAgent.openVerifyPage").into()),
                on_action: verify_url.map(|url| -> Rc<dyn Fn(&mut Window, &mut App)> {
                    Rc::new(move |_, _| {
                        let _ = crate::platform::desktop::open_url(&url);
                    })
                }),
                secondary_action_label: Some(t("cloud.personalAgent.cancelAuth").into()),
                on_secondary_action: Some(Rc::new(move |_, cx| {
                    store.update(cx, |s, cx| s.cancel_oauth_login(&pid, cx));
                })),
                loading: true,
                selector: "cloud-byo-auth-device-code",
                ..Default::default()
            });
        }
        return Some(SessionMenuNotice {
            badge,
            message: t("cloud.personalAgent.waitingAuth").into(),
            action_label: Some(t("cloud.personalAgent.cancelAuth").into()),
            on_action: Some(Rc::new(move |_, cx| {
                store.update(cx, |s, cx| s.cancel_oauth_login(&pid, cx));
            })),
            loading: true,
            selector: "cloud-byo-auth-waiting",
            ..Default::default()
        });
    }

    // 1b. Signing out of the Cloud VM.
    if project.logging_out == Some(cli) {
        return Some(SessionMenuNotice {
            badge,
            message: tf(
                "cloud.personalAgent.signingOut",
                &[("agent", Arg::Text(agent_name.to_owned()))],
            )
            .into(),
            loading: true,
            selector: "cloud-byo-signing-out",
            ..Default::default()
        });
    }

    // 2. BYO CLI currently installing on demand.
    if project.installing == Some(cli) {
        let elapsed_suffix = project
            .install_started_at
            .map(|s| s.elapsed().as_secs())
            .filter(|&secs| secs > 0)
            .map(|secs| format!(" ({secs}s)"))
            .unwrap_or_default();
        return Some(SessionMenuNotice {
            badge,
            message: tf(
                "cloud.personalAgent.installing",
                &[
                    ("agent", Arg::Text(agent_name.to_owned())),
                    ("elapsed", Arg::Text(elapsed_suffix)),
                ],
            )
            .into(),
            loading: true,
            selector: "cloud-byo-installing",
            ..Default::default()
        });
    }

    // 3. VM waking / checking / discovering CLIs.
    if project.is_busy_loading() {
        let raw_phase = project.wake_phase.lock().unwrap().clone();
        let message = match &project.vm_state {
            PersonalVmState::Waking if raw_phase.as_deref() == Some("discovering") => tf(
                "cloud.personalAgent.discovering",
                &[("agent", Arg::Text(agent_name.to_owned()))],
            ),
            PersonalVmState::Waking => {
                let phase_key = match raw_phase.as_deref() {
                    Some("allocating") => "cloud.personalAgent.wakingPhase.allocating",
                    Some("connecting" | "initializing" | "resuming") => {
                        "cloud.personalAgent.wakingPhase.mounting"
                    }
                    Some("checking_files" | "ready") => "cloud.personalAgent.wakingPhase.verifying",
                    _ => "cloud.personalAgent.wakingPhase.queueing",
                };
                let elapsed = project
                    .wake_started_at
                    .map(|s| s.elapsed().as_secs())
                    .filter(|&secs| secs > 0)
                    .map(|secs| format!(" · {secs}s"))
                    .unwrap_or_default();
                let phase_label = format!("{}{elapsed}", t(phase_key));
                tf(
                    "cloud.personalAgent.waking",
                    &[
                        ("phase", Arg::Text(phase_label)),
                        ("agent", Arg::Text(agent_name.to_owned())),
                    ],
                )
            }
            PersonalVmState::Checking => t("cloud.personalAgent.checking").to_owned(),
            _ => tf(
                "cloud.personalAgent.discovering",
                &[("agent", Arg::Text(agent_name.to_owned()))],
            ),
        };
        return Some(SessionMenuNotice {
            badge,
            message: message.into(),
            loading: true,
            selector: "cloud-byo-loading",
            ..Default::default()
        });
    }

    // 4. Error from VM wake / discovery / OAuth.
    if let Some(error) = project
        .last_error
        .as_deref()
        .or_else(|| match &project.vm_state {
            PersonalVmState::Error(msg) => Some(msg.as_str()),
            _ => None,
        })
    {
        let store = store_entity.clone();
        let pid = project_id.to_owned();
        let retry_sign_in = project
            .discovered_cli(cli)
            .is_some_and(DiscoveredCloudCliAgent::needs_auth);
        let (secondary_label, on_secondary) = if retry_sign_in && prefers_device_code {
            let store_fb = store_entity.clone();
            let pid_fb = project_id.to_owned();
            (
                Some(t("cloud.personalAgent.signInBrowserFallbackButton").into()),
                Some(Rc::new(move |_: &mut Window, cx: &mut App| {
                    store_fb.update(cx, |s, cx| {
                        s.start_oauth_login_with_method(
                            &pid_fb,
                            cli,
                            CloudCliAuthMethod::Loopback,
                            cx,
                        );
                    });
                }) as Rc<dyn Fn(&mut Window, &mut App)>),
            )
        } else {
            (None, None)
        };
        return Some(SessionMenuNotice {
            badge,
            message: error.to_owned().into(),
            action_label: Some(
                t(if retry_sign_in {
                    if prefers_device_code {
                        "cloud.personalAgent.signInDeviceButton"
                    } else {
                        "cloud.personalAgent.signInButton"
                    }
                } else {
                    "cloud.personalAgent.retry"
                })
                .into(),
            ),
            on_action: Some(Rc::new(move |_, cx| {
                store.update(cx, |s, cx| {
                    if retry_sign_in {
                        let method = if prefers_device_code {
                            CloudCliAuthMethod::DeviceCode
                        } else {
                            CloudCliAuthMethod::Loopback
                        };
                        s.start_oauth_login_with_method(&pid, cli, method, cx);
                    } else {
                        s.ensure_ready(&pid, cx);
                    }
                });
            })),
            secondary_action_label: secondary_label,
            on_secondary_action: on_secondary,
            is_error: true,
            selector: "cloud-byo-error",
            ..Default::default()
        });
    }

    // 5. Discovered CLI states.
    if let Some(discovered) = project.discovered_cli(cli) {
        if !discovered.installed {
            let store = store_entity.clone();
            let pid = project_id.to_owned();
            return Some(SessionMenuNotice {
                badge,
                message: tf(
                    "cloud.personalAgent.notInstalledHint",
                    &[("agent", Arg::Text(agent_name.to_owned()))],
                )
                .into(),
                action_label: discovered.installable.then(|| {
                    tf(
                        "cloud.personalAgent.installButton",
                        &[("agent", Arg::Text(agent_name.to_owned()))],
                    )
                    .into()
                }),
                on_action: discovered
                    .installable
                    .then(|| -> Rc<dyn Fn(&mut Window, &mut App)> {
                        Rc::new(move |_: &mut Window, cx: &mut App| {
                            store.update(cx, |s, cx| s.install_cli(&pid, cli, cx));
                        })
                    }),
                selector: "cloud-byo-not-installed",
                ..Default::default()
            });
        }

        if discovered.is_auth_unknown() {
            let store = store_entity.clone();
            let pid = project_id.to_owned();
            return Some(SessionMenuNotice {
                badge,
                message: tf(
                    "cloud.personalAgent.authUnknownHint",
                    &[("agent", Arg::Text(agent_name.to_owned()))],
                )
                .into(),
                action_label: Some(t("cloud.personalAgent.retry").into()),
                on_action: Some(Rc::new(move |_, cx| {
                    store.update(cx, |s, cx| s.refresh_agents(&pid, cx));
                })),
                loading: true,
                selector: "cloud-byo-auth-unknown",
                ..Default::default()
            });
        }

        if !discovered.is_logged_in() {
            let store = store_entity.clone();
            let pid = project_id.to_owned();
            let hint_key = if discovered.is_expired() {
                "cloud.personalAgent.expiredHint"
            } else {
                "cloud.personalAgent.signInHint"
            };
            let (primary_label, primary_method, secondary_label, on_secondary) =
                if prefers_device_code {
                    let store_fb = store_entity.clone();
                    let pid_fb = project_id.to_owned();
                    (
                        t("cloud.personalAgent.signInDeviceButton"),
                        CloudCliAuthMethod::DeviceCode,
                        Some(t("cloud.personalAgent.signInBrowserFallbackButton").into()),
                        Some(Rc::new(move |_: &mut Window, cx: &mut App| {
                            store_fb.update(cx, |s, cx| {
                                s.start_oauth_login_with_method(
                                    &pid_fb,
                                    cli,
                                    CloudCliAuthMethod::Loopback,
                                    cx,
                                );
                            });
                        })
                            as Rc<dyn Fn(&mut Window, &mut App)>),
                    )
                } else {
                    (
                        t("cloud.personalAgent.signInButton"),
                        CloudCliAuthMethod::Loopback,
                        None,
                        None,
                    )
                };
            return Some(SessionMenuNotice {
                badge,
                message: tf(hint_key, &[("agent", Arg::Text(agent_name.to_owned()))]).into(),
                action_label: Some(primary_label.into()),
                on_action: Some(Rc::new(move |_, cx| {
                    store.update(cx, |s, cx| {
                        s.start_oauth_login_with_method(&pid, cli, primary_method, cx);
                    });
                })),
                secondary_action_label: secondary_label,
                on_secondary_action: on_secondary,
                is_error: discovered.is_expired(),
                selector: if discovered.is_expired() {
                    "cloud-byo-expired"
                } else {
                    "cloud-byo-sign-in"
                },
                ..Default::default()
            });
        }

        if discovered.models.is_empty() {
            let store = store_entity.clone();
            let pid = project_id.to_owned();
            let store_out = store_entity.clone();
            let pid_out = project_id.to_owned();
            return Some(SessionMenuNotice {
                badge,
                message: tf(
                    "cloud.agentCompute.error.noModelsLoaded",
                    &[("agent", Arg::Text(agent_name.to_owned()))],
                )
                .into(),
                action_label: Some(t("cloud.personalAgent.retry").into()),
                on_action: Some(Rc::new(move |_, cx| {
                    store.update(cx, |s, cx| s.refresh_agents(&pid, cx));
                })),
                secondary_action_label: Some(t("cloud.personalAgent.signOut").into()),
                on_secondary_action: Some(Rc::new(move |_, cx| {
                    store_out.update(cx, |s, cx| s.logout_cli(&pid_out, cli, cx));
                })),
                selector: "cloud-byo-models-empty",
                ..Default::default()
            });
        }

        // Logged in! Show the flat model list + reasoning slider, with a quiet
        // footer displaying the isolated Cloud VM account & Sign-out button.
        let store_out = store_entity.clone();
        let pid_out = project_id.to_owned();
        let footer_account: SharedString = discovered
            .account
            .as_ref()
            .map(|a| a.label.trim())
            .filter(|l| !l.is_empty())
            .map(|l| format!("Cloud VM · {l}"))
            .unwrap_or_else(|| t("cloud.personalAgent.cloudAccountFallback").to_owned())
            .into();
        return Some(SessionMenuNotice {
            badge,
            footer_account: Some(footer_account),
            footer_action_label: Some(t("cloud.personalAgent.signOut").into()),
            on_footer_action: Some(Rc::new(move |_, cx| {
                store_out.update(cx, |s, cx| s.logout_cli(&pid_out, cli, cx));
            })),
            selector: "cloud-byo-ready",
            ..Default::default()
        });
    }

    // 6. Idle / not yet discovered: offer Sign in / wake button.
    let store = store_entity.clone();
    let pid = project_id.to_owned();
    let primary_method = if prefers_device_code {
        CloudCliAuthMethod::DeviceCode
    } else {
        CloudCliAuthMethod::Loopback
    };
    let primary_label = if prefers_device_code {
        t("cloud.personalAgent.signInDeviceButton")
    } else {
        t("cloud.personalAgent.signInButton")
    };
    Some(SessionMenuNotice {
        badge,
        message: tf(
            "cloud.personalAgent.signInHint",
            &[("agent", Arg::Text(agent_name.to_owned()))],
        )
        .into(),
        action_label: Some(primary_label.into()),
        on_action: Some(Rc::new(move |_, cx| {
            store.update(cx, |s, cx| {
                s.start_oauth_login_with_method(&pid, cli, primary_method, cx);
            });
        })),
        selector: "cloud-byo-idle",
        ..Default::default()
    })
}
