//! The hero composer's session menu: the launcher's Agents, the active
//! Agent's models, reasoning effort and mode, fed into the shared
//! [`session_menu`] so the launcher and an open conversation offer the same
//! menu. Opening the Agent in a terminal is the first screen's own switch.
use super::*;
use crate::features::cloud::{cloud_session_menu, cloud_trigger_summary, global_personal_agent};
use crate::features::chat_session::{session_menu::{self, AgentChoice, SessionMenu}};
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
            let store = global_personal_agent(cx);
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
        active: Option<&Installation>,
        visible: &[Installation],
        chats: bool,
        terminals: bool,
        cloud_project: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SessionMenu {
        if let Some(project_id) = cloud_project {
            let query = Some(self.ensure_model_search(slot, window, cx));
            let store = global_personal_agent(cx);
            let focus_handles: std::collections::HashMap<&'static str, FocusHandle> = visible
                .iter()
                .map(|inst| (inst.id, self.row_focus(slot, inst.id, cx)))
                .collect();
            return cloud_session_menu(
                "launcher",
                project_id.to_owned(),
                store,
                query,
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
            })
            .collect::<Vec<_>>();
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
            models_caption: None,
            controls: self.active_controls(cx),
            loading: self.is_inspecting_active() || self.discovery_label().is_some(),
            query: Some(self.ensure_model_search(slot, window, cx)),
            show_mode: false,
            on_control: Rc::new(move |id, value, _, cx| {
                let _ = host.update(cx, |s, cx| s.select_control(slot, id, value, cx));
            }),
            disabled: !chats,
            notice: None,
        }
    }
}
