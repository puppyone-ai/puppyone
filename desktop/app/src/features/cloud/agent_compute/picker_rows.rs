//! Model picker rows, trigger chip summaries, and session menu notices for a
//! cloud computer's own CLIs.

use super::status_row::cloud_computer_name;
use super::store::ComputerAgentStore;
use super::{
    Readiness, account_name, agent_icon_key, agent_label, cloud_agent, cloud_agent_installation,
    cloud_agents, plan_name,
};
use crate::agent::contract::local_installation::Installation;
use crate::features::chat_session::session_menu::{
    self, AgentChoice, SessionMenu, SessionMenuNotice, SessionMenuSetup,
};
use crate::features::cloud::agent::hosted_installation;
use crate::localization::{Arg, t, tf};
use gpui::*;
use po_client::server_access::agent::cloud_computer::ComputerState;
use std::rc::Rc;

/// Visible Agents for a Cloud Computer's model picker: the hosted PuppyOne
/// Agent first, then every CLI the computer's Server keeps, unless the server
/// has no personal cloud computers (404/405).
pub fn cloud_visible_installations(
    store: &ComputerAgentStore,
    project_id: &str,
) -> Vec<Installation> {
    let mut list = vec![hosted_installation()];
    if store
        .project(project_id)
        .is_some_and(|p| p.state == ComputerState::Unsupported)
    {
        return list;
    }
    list.extend(
        store
            .project(project_id)
            .map(|p| p.cloud_cli_ids())
            .unwrap_or_else(cloud_agents)
            .iter()
            .filter_map(|agent| {
                let mut inst = cloud_agent_installation(agent)?;
                if let Some(project) = store.project(project_id) {
                    inst.label = project.cli_label(agent);
                }
                Some(inst)
            }),
    );
    list
}

/// Active installation for a Cloud Computer's composer (`PuppyOne Agent` by
/// default, or the chosen CLI).
pub fn cloud_active_installation(store: &ComputerAgentStore, project_id: &str) -> Installation {
    store
        .selected_agent(project_id)
        .and_then(|agent| cloud_agent_installation(&agent))
        .unwrap_or_else(hosted_installation)
}

/// Composer trigger summary `(icon_key, label, secondary_effort_or_hint)` for
/// a Cloud Computer.
pub fn cloud_trigger_summary(
    store: &ComputerAgentStore,
    project_id: &str,
) -> (Option<String>, String, Option<String>) {
    let Some(agent) = store.selected_agent(project_id) else {
        let hosted = hosted_installation();
        return (Some(hosted.runtime.icon_key()), hosted.label, None);
    };
    cloud_pinned_trigger_summary(store, project_id, &agent, None)
}

/// Composer trigger summary for a chat of `agent` (reflecting its own saved
/// `model` at once, even before the computer is reached).
pub fn cloud_pinned_trigger_summary(
    store: &ComputerAgentStore,
    project_id: &str,
    agent: &str,
    saved_model: Option<&str>,
) -> (Option<String>, String, Option<String>) {
    let icon = Some(agent_icon_key(agent));
    let fallback = agent_label(agent);
    let controls = store
        .project(project_id)
        .map(|p| p.controls_for(agent, saved_model))
        .unwrap_or_default();
    if !controls.is_empty() {
        let (label, effort) = session_menu::trigger_summary(&controls, &fallback);
        return (icon, label, effort);
    }
    let label = saved_model
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(session_menu::clean_model_label)
        .unwrap_or(fallback);
    (icon, label, None)
}

/// A started chat's [`SessionMenu`]: it stays with `agent` (no Agent rail,
/// like a chat on This Mac) while its model can change and its sign-in shows.
#[allow(clippy::too_many_arguments)]
pub fn cloud_pinned_session_menu(
    prefix: &'static str,
    project_id: String,
    agent: String,
    saved_model: Option<String>,
    store_entity: Entity<ComputerAgentStore>,
    disabled: bool,
    on_session_control: session_menu::ChooseControl,
    cx: &mut App,
) -> SessionMenu {
    let store = store_entity.read(cx);
    let controls = store
        .project(&project_id)
        .map(|p| p.controls_for(&agent, saved_model.as_deref()))
        .unwrap_or_default();
    let loading = menu_loading(store, &project_id, &agent);
    let computer = cloud_computer_name(&project_id, cx);
    let notice = build_cloud_menu_notice(&project_id, &computer, Some(&agent), &store_entity, cx);

    let store_for_control = store_entity.clone();
    let agent_for_control = agent.clone();
    let on_control: session_menu::ChooseControl = Rc::new(move |id, value, window, cx| {
        store_for_control.update(cx, |s, cx| {
            s.select_control_for(&project_id, &agent_for_control, id, value.clone(), cx)
        });
        on_session_control(id, value, window, cx);
    });

    SessionMenu {
        prefix,
        agents: Vec::new(),
        current_agent: super::cloud_agent_installation_id(&agent).map(str::to_owned),
        on_agent: None,
        controls,
        loading,
        on_control,
        disabled,
        notice,
        installable: Vec::new(),
        footnote: None,
    }
}

/// Builds the complete [`SessionMenu`] for a Cloud Computer (shared between the
/// L1 Hero Composer and active [`crate::features::chat_session::UnifiedChatConversation`]s).
#[allow(clippy::too_many_arguments)]
pub fn cloud_session_menu(
    prefix: &'static str,
    project_id: String,
    store_entity: Entity<ComputerAgentStore>,
    disabled: bool,
    mut row_focus: impl FnMut(&'static str, &mut App) -> Option<FocusHandle>,
    cx: &mut App,
) -> SessionMenu {
    let store = store_entity.read(cx);
    let visible = cloud_visible_installations(store, &project_id);
    let active = cloud_active_installation(store, &project_id);
    let selected = store.selected_agent(&project_id);
    let controls = selected
        .as_deref()
        .and_then(|agent| {
            store
                .project(&project_id)
                .map(|p| p.controls_for(agent, None))
        })
        .unwrap_or_default();
    let loading = selected
        .as_deref()
        .is_some_and(|agent| menu_loading(store, &project_id, agent));

    let agents: Vec<AgentChoice> = visible
        .iter()
        .map(|inst| AgentChoice {
            id: inst.id.to_owned(),
            label: inst.label.clone().into(),
            icon_key: inst.runtime.icon_key().to_owned(),
            available: true,
            focus: row_focus(inst.id, cx),
            attention: false,
            note: None,
        })
        .collect();

    let computer = cloud_computer_name(&project_id, cx);
    let notice = build_cloud_menu_notice(
        &project_id,
        &computer,
        selected.as_deref(),
        &store_entity,
        cx,
    );

    let store_for_agent = store_entity.clone();
    let project_for_agent = project_id.clone();
    let on_agent: session_menu::ChooseAgent = Rc::new(move |id, _, cx| {
        let agent = if super::is_built_in_agent(&id) {
            None
        } else {
            let Some(agent) = cloud_agent(&id) else {
                return;
            };
            Some(agent)
        };
        store_for_agent.update(cx, |s, cx| s.select_agent(&project_for_agent, agent, cx));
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
        controls,
        loading,
        on_control,
        disabled,
        notice,
        installable: Vec::new(),
        footnote: None,
    }
}

/// The model column shows "Loading models…" while the computer is being
/// reached for `agent`.
fn menu_loading(store: &ComputerAgentStore, project_id: &str, agent: &str) -> bool {
    store.readiness(project_id, agent) == Readiness::Preparing
}

/// The card the menu shows for the chosen Agent: what it is billed to, and
/// the one thing the person may need to do (sign the CLI in there).
pub(super) fn build_cloud_menu_notice(
    project_id: &str,
    computer: &str,
    selected: Option<&str>,
    store_entity: &Entity<ComputerAgentStore>,
    cx: &App,
) -> Option<SessionMenuNotice> {
    let Some(agent) = selected else {
        // Hosted PuppyOne Agent: billed to PuppyOne credits, nothing to set up.
        return Some(SessionMenuNotice {
            heading: Some(t("cloud.agentCompute.billing.hosted").into()),
            selector: "cloud-hosted-notice",
            ..Default::default()
        });
    };
    let args = || {
        vec![
            ("agent", Arg::Text(agent_label(agent))),
            ("computer", Arg::Text(computer.to_owned())),
            ("account", Arg::Text(account_name(agent))),
        ]
    };
    let heading = Some(
        tf(
            "cloud.agentCompute.billing.byo",
            &[("plan", Arg::Text(plan_name(agent)))],
        )
        .into(),
    );
    let store = store_entity.read(cx);
    let readiness = store.readiness(project_id, agent);
    let requested = store
        .project(project_id)
        .is_some_and(|p| p.sign_in_requested.as_deref() == Some(agent));

    // The one thing the person does: sign in there, in a terminal.
    if readiness == Readiness::NeedsSignIn || requested {
        let store = store_entity.clone();
        let pid = project_id.to_owned();
        let agent_for_action = agent.to_owned();
        return Some(SessionMenuNotice {
            heading,
            setup: Some({
                let setup = SessionMenuSetup::new(
                    tf("cloud.agentCompute.setup.firstUseTitle", &args()),
                    tf("cloud.computer.setup.body", &args()),
                    tf("cloud.agentCompute.signIn", &args()),
                    Rc::new(move |_, cx| {
                        store.update(cx, |s, cx| s.request_sign_in(&pid, &agent_for_action, cx));
                    }),
                );
                match crate::ui::agent_brand_mark::AgentMark::from_icon_key(agent) {
                    Some(_) => setup.mark(agent, false),
                    None => setup,
                }
            }),
            selector: "cloud-computer-sign-in",
            ..Default::default()
        });
    }

    match readiness {
        Readiness::Ready => Some(SessionMenuNotice {
            heading,
            footer_account: Some(
                tf(
                    "cloud.agentCompute.signedIn",
                    &[("computer", Arg::Text(computer.to_owned()))],
                )
                .into(),
            ),
            selector: "cloud-computer-ready",
            ..Default::default()
        }),
        Readiness::SigningIn => Some(SessionMenuNotice {
            heading,
            message: tf("cloud.computer.status.signingIn", &args()).into(),
            selector: "cloud-computer-signing-in",
            ..Default::default()
        }),
        Readiness::NoServer => Some(SessionMenuNotice {
            heading,
            message: t("cloud.computer.noHost").into(),
            is_error: true,
            selector: "cloud-computer-no-host",
            ..Default::default()
        }),
        Readiness::Failed(reason) => Some(SessionMenuNotice {
            heading,
            message: tf(
                "cloud.agentCompute.status.failed",
                &[
                    ("agent", Arg::Text(agent_label(agent))),
                    ("reason", Arg::Text(reason)),
                ],
            )
            .into(),
            is_error: true,
            selector: "cloud-computer-failed",
            ..Default::default()
        }),
        // Getting ready or not asked yet: the model column shows its loading
        // row; the status row under the composer says the rest.
        _ => Some(SessionMenuNotice {
            heading,
            selector: "cloud-computer-loading",
            ..Default::default()
        }),
    }
}
