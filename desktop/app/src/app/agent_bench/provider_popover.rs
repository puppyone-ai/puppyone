//! The hero composer's session menu: the launcher's Agents, the active
//! Agent's models, reasoning effort and mode, fed into the shared
//! [`session_menu`] so the launcher and an open conversation offer the same
//! menu. Opening the Agent in a terminal is the first screen's own switch.
use super::*;
use crate::features::chat_session::session_menu::{
    self, AgentChoice, SessionMenu, SessionMenuNotice, SessionMenuSetup,
};
use crate::features::cloud::{cloud_session_menu, cloud_trigger_summary, global_computer_agents};
use crate::localization::t as tr;
use std::rc::Rc;

impl AgentBenchLauncher {
    /// The trigger's words: the chosen model, else the Agent's name, and the
    /// reasoning effort.
    pub(super) fn trigger_summary(
        &self,
        active: Option<&Installation>,
        cloud_project: Option<&str>,
        cx: &mut App,
    ) -> (String, Option<String>) {
        if let Some(project_id) = cloud_project {
            let store = global_computer_agents(cx);
            let (_, label, effort) = cloud_trigger_summary(store.read(cx), project_id);
            return (label, effort);
        }
        let fallback = active
            .map(|i| i.label.clone())
            .unwrap_or_else(|| tr("terminal.launcher.title").to_owned());
        session_menu::trigger_summary(&self.active_controls(cx), &fallback)
    }

    /// What `slot`'s session menu shows; its choices update the launcher.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn session_menu(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        active: Option<&Installation>,
        visible: &[Installation],
        chats: bool,
        terminals: bool,
        cloud_project: Option<&str>,
        cx: &mut Context<Self>,
    ) -> SessionMenu {
        if let Some(project_id) = cloud_project {
            let store = global_computer_agents(cx);
            let focus_handles: std::collections::HashMap<&'static str, FocusHandle> = visible
                .iter()
                .map(|inst| (inst.id, self.row_focus(slot, inst.id, cx)))
                .collect();
            return cloud_session_menu(
                "launcher",
                project_id.to_owned(),
                store,
                !chats,
                |id, _| focus_handles.get(id).cloned(),
                cx,
            );
        }
        // Detected Agents first, then the bundled ones.
        let agents = visible
            .iter()
            .filter(|i| !i.bundled())
            .chain(visible.iter().filter(|i| i.bundled()))
            .map(|inst| AgentChoice {
                id: inst.id.to_owned(),
                label: inst.label.clone().into(),
                icon_key: inst.runtime.icon_key().to_owned(),
                available: if inst.chat { chats } else { terminals },
                focus: Some(self.row_focus(slot, inst.id, cx)),
                attention: self.needs_sign_in(&agent_chat_runtime_id(inst), cx),
            })
            .collect::<Vec<_>>();
        let notice = active
            .filter(|inst| self.needs_sign_in(&agent_chat_runtime_id(inst), cx))
            .map(|inst| self.sign_in_notice(group, tab, inst, cx));
        let host = cx.weak_entity();
        let on_agent: session_menu::ChooseAgent = Rc::new(move |id, _, cx| {
            let _ = host.update(cx, |s, cx| s.select_agent_live(slot, id, cx));
        });
        let host = cx.weak_entity();
        SessionMenu {
            prefix: "launcher",
            agents,
            current_agent: active.map(|i| i.id.to_owned()),
            on_agent: Some(on_agent),
            controls: self.active_controls(cx),
            loading: self.is_checking_active(cx) || self.discovery_label().is_some(),
            on_control: Rc::new(move |id, value, _, cx| {
                let _ = host.update(cx, |s, cx| s.select_control(slot, id, value, cx));
            }),
            disabled: !chats,
            notice,
        }
    }

    /// The card shown instead of the models of an Agent that needs the person
    /// to sign in: one button that opens the Agent's own sign-in in a terminal
    /// beside this tab (`cursor-agent login`), or, for an Agent without one we
    /// can run, that checks again once the person signed in there.
    fn sign_in_notice(
        &self,
        group: Id,
        tab: Option<Id>,
        installation: &Installation,
        cx: &Context<Self>,
    ) -> SessionMenuNotice {
        use crate::localization::{Arg, tf};
        let agent = installation.label.clone();
        let args = || [("agent", Arg::Text(agent.clone()))];
        let opened = self.sign_in_opened();
        let runnable =
            crate::features::local_agents::sign_in_args(installation.id).is_some() && !opened;
        let body: SharedString = if self.is_checking_active(cx) {
            tr("puppytwo.picker.signInChecking").into()
        } else if opened {
            tr("puppytwo.picker.signInFinish").into()
        } else if runnable {
            tr("puppytwo.picker.signInBody").into()
        } else {
            tf("puppytwo.picker.signInElsewhere", &args()).into()
        };
        let action_label: SharedString = if runnable {
            tf("puppytwo.picker.signInAction", &args()).into()
        } else {
            tr("puppytwo.picker.checkAgain").into()
        };
        let host = cx.weak_entity();
        SessionMenuNotice {
            setup: Some(SessionMenuSetup {
                title: tf("puppytwo.picker.signInTitle", &args()).into(),
                body,
                action_label,
                on_action: Rc::new(move |window, cx| {
                    let _ = host.update(cx, |s, cx| s.sign_in_active(group, tab, window, cx));
                }),
            }),
            selector: "launcher-sign-in",
            ..Default::default()
        }
    }
}
