//! Model picker installation rows, trigger chip summaries, and Cloud session
//! menu notices for Cloud Agent Compute.

use super::readiness::{CloudCliReadiness, cli_account_name, cli_plan_name, cloud_cli_readiness};
use super::status_row::cloud_computer_name;
use super::store::{PersonalAgentStore, PersonalVmState, ProjectPersonalAgent};
use super::{
    DEFAULT_CLOUD_BYO_AGENTS, cli_icon_key, cli_label, cloud_byo_agent_from_installation_id,
    cloud_byo_installation, cloud_byo_installation_id, reasoning_effort_as_str,
};
use crate::agent::connections::legacy_local_agent_inventory::Installation;
use crate::features::chat_session::session_menu::{
    self, AgentChoice, SessionMenu, SessionMenuNotice, SessionMenuSetup,
};
use crate::features::cloud::agent::hosted_installation;
use crate::localization::{Arg, t, tf};
use crate::ui::form_input::TextInput;
use crate::workspace::cloud::agent_compute_api::{CliAgentId, ReasoningEffort};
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
    // Before the computer has answered, offer the default CLIs; afterwards,
    // only those its catalog offers (plus the chosen one, whose row explains).
    let offered = |cli: CliAgentId| {
        project.is_none_or(|p| {
            !p.discovered
                || p.selected_agent == Some(cli)
                || p.discovered_cli(cli)
                    .is_some_and(|a| a.installed || a.installable)
        })
    };
    for &cli in DEFAULT_CLOUD_BYO_AGENTS {
        if offered(cli) {
            seen.insert(cli);
            list.push(cloud_byo_installation(cli));
        }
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
    // Not ready yet: just the Agent's name. What it waits on is said once,
    // in the status row under the composer.
    (icon, fallback.to_owned(), None)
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
        let hint = saved_effort
            .map(|e| crate::features::chat_session::effort_label(reasoning_effort_as_str(e)));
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
    let computer = cloud_computer_name(&project_id, cx);
    let elsewhere = store.signed_in_elsewhere(&project_id, cli);
    let notice = build_cloud_menu_notice(
        &project_id,
        &computer,
        Some(cli),
        &project_snapshot,
        elsewhere,
        &store_entity,
    );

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
        loading: menu_loading(&project_snapshot, cli),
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
    let elsewhere = selected_cli.is_some_and(|cli| store.signed_in_elsewhere(&project_id, cli));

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

    let computer = cloud_computer_name(&project_id, cx);
    let notice = build_cloud_menu_notice(
        &project_id,
        &computer,
        selected_cli,
        &project_snapshot,
        elsewhere,
        &store_entity,
    );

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
        loading: selected_cli.is_some_and(|cli| menu_loading(&project_snapshot, cli)),
        query,
        show_mode: false,
        on_control,
        disabled,
        notice,
    }
}

/// The model column shows "Loading models…" while nothing is known yet about
/// `cli` on this computer (or it is checking / signing out).
fn menu_loading(project: &ProjectPersonalAgent, cli: CliAgentId) -> bool {
    matches!(
        cloud_cli_readiness(project, cli),
        CloudCliReadiness::Preparing
            | CloudCliReadiness::CheckingSignIn
            | CloudCliReadiness::SigningOut
    ) && project.sign_in_requested != Some(cli)
}

/// `signed_in_elsewhere`: the CLI is signed in on another cloud computer this
/// session has seen, so the card says each computer signs in on its own.
pub(super) fn build_cloud_menu_notice(
    project_id: &str,
    computer: &str,
    selected_cli: Option<CliAgentId>,
    project: &ProjectPersonalAgent,
    signed_in_elsewhere: bool,
    store_entity: &Entity<PersonalAgentStore>,
) -> Option<SessionMenuNotice> {
    let Some(cli) = selected_cli else {
        // Hosted Puppyone Agent: billed to PuppyOne credits, nothing to set up.
        return Some(SessionMenuNotice {
            heading: Some(t("cloud.agentCompute.billing.hosted").into()),
            selector: "cloud-hosted-notice",
            ..Default::default()
        });
    };
    let agent = cli_label(cli).to_owned();
    let account = cli_account_name(cli).to_owned();
    let args = || {
        vec![
            ("agent", Arg::Text(agent.clone())),
            ("computer", Arg::Text(computer.to_owned())),
            ("account", Arg::Text(account.clone())),
        ]
    };
    let heading = Some(
        tf(
            "cloud.agentCompute.billing.byo",
            &[("plan", Arg::Text(cli_plan_name(cli).to_owned()))],
        )
        .into(),
    );
    let readiness = cloud_cli_readiness(project, cli);

    // The one thing the person does: sign in. Waking and installing ride along.
    if readiness.offers_sign_in() || project.sign_in_requested == Some(cli) {
        let expired = matches!(readiness, CloudCliReadiness::NeedsSignIn { expired: true });
        let signed_in_elsewhere = !expired && signed_in_elsewhere;
        let store = store_entity.clone();
        let pid = project_id.to_owned();
        return Some(SessionMenuNotice {
            heading,
            setup: Some(SessionMenuSetup {
                title: tf(
                    if expired {
                        "cloud.agentCompute.setup.signedOutTitle"
                    } else {
                        "cloud.agentCompute.setup.firstUseTitle"
                    },
                    &args(),
                )
                .into(),
                body: tf(
                    if expired {
                        "cloud.agentCompute.setup.signedOutBody"
                    } else if signed_in_elsewhere {
                        "cloud.agentCompute.setup.anotherComputerBody"
                    } else {
                        "cloud.agentCompute.setup.firstUseBody"
                    },
                    &args(),
                )
                .into(),
                action_label: tf(
                    if expired {
                        "cloud.agentCompute.signInAgain"
                    } else {
                        "cloud.agentCompute.signIn"
                    },
                    &args(),
                )
                .into(),
                on_action: Rc::new(move |_, cx| {
                    store.update(cx, |s, cx| s.request_sign_in(&pid, cli, cx));
                }),
            }),
            selector: "cloud-byo-sign-in",
            ..Default::default()
        });
    }

    match readiness {
        CloudCliReadiness::Ready => {
            let store_out = store_entity.clone();
            let pid_out = project_id.to_owned();
            let signed_in_as = project
                .discovered_cli(cli)
                .and_then(|a| a.account.as_ref())
                .map(|a| a.label.trim().to_owned())
                .filter(|label| !label.is_empty());
            let footer_account = match signed_in_as {
                Some(label) => tf(
                    "cloud.agentCompute.signedInAs",
                    &[
                        ("computer", Arg::Text(computer.to_owned())),
                        ("label", Arg::Text(label)),
                    ],
                ),
                None => tf(
                    "cloud.agentCompute.signedIn",
                    &[("computer", Arg::Text(computer.to_owned()))],
                ),
            };
            Some(SessionMenuNotice {
                heading,
                footer_account: Some(footer_account.into()),
                footer_action_label: Some(t("cloud.personalAgent.signOut").into()),
                on_footer_action: Some(Rc::new(move |_, cx| {
                    store_out.update(cx, |s, cx| s.logout_cli(&pid_out, cli, cx));
                })),
                selector: "cloud-byo-ready",
                ..Default::default()
            })
        }
        CloudCliReadiness::NoModels => Some(SessionMenuNotice {
            heading,
            message: tf("cloud.agentCompute.status.noModels", &args()).into(),
            is_error: true,
            selector: "cloud-byo-models-empty",
            ..Default::default()
        }),
        CloudCliReadiness::NotOffered => Some(SessionMenuNotice {
            heading,
            message: tf("cloud.agentCompute.status.notOffered", &args()).into(),
            is_error: true,
            selector: "cloud-byo-not-offered",
            ..Default::default()
        }),
        // Preparing / checking / signing out: the model column shows its
        // loading row; the status row under the composer says the rest.
        _ => Some(SessionMenuNotice {
            heading,
            selector: "cloud-byo-loading",
            ..Default::default()
        }),
    }
}
