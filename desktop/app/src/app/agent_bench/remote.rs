//! The regular launcher reads available agents from the selected computer.
//! Each draft owns its unbound Host client. Only the first send binds it.
use super::*;
use crate::agent::contract::session_port::{MachineCapabilities, ProviderCapability};
use crate::features::chat_session::session_menu::{
    self, AgentChoice, SessionMenu, SessionMenuNotice, SessionMenuSetup,
};
use crate::features::session_ports::{HostClient, inspection_from_capabilities};
use crate::localization::t;
use crate::workspace::hosts::remote::Hosts;
use std::path::Path;

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct RemoteKey {
    authority: String,
    root: PathBuf,
}

enum Inventory {
    Idle,
    Pending { _task: Task<()> },
    Unavailable(String),
    Ready(Box<MachineCapabilities>),
}

pub(super) struct RemoteDraft {
    key: RemoteKey,
    hosts: Arc<Hosts>,
    port: Arc<HostClient>,
    pub prompt: String,
    inventory: Inventory,
    choices: AgentRoutingPreferences,
    // Rebuild only when the Host reply or selection changes, never while rendering.
    controls: Vec<AgentSessionControl>,
}

impl RemoteDraft {
    fn current(&self, cx: &App) -> bool {
        let Some((device, folder)) = MachineId::remote_target_from_tab_root(&self.key.root) else {
            return false;
        };
        let Some(catalog) = crate::features::hosts::current(cx) else {
            return false;
        };
        crate::app::cloud_authority::account_key(cx).as_ref() == Some(&self.key.authority)
            && catalog
                .hosts()
                .is_some_and(|hosts| Arc::ptr_eq(&hosts, &self.hosts))
            && catalog
                .remote_agent_for(device, Some(folder))
                .is_some_and(|(host, _)| catalog.reachable(host, cx))
    }

    fn providers(&self) -> &[ProviderCapability] {
        match &self.inventory {
            Inventory::Ready(caps) => &caps.providers,
            _ => &[],
        }
    }

    pub fn selected(&self) -> Option<&ProviderCapability> {
        let id = self.choices.selected_runtime_id.as_deref()?;
        self.providers().iter().find(|p| p.id == id)
    }

    fn inspection(&self) -> Option<RuntimeInspection> {
        let Inventory::Ready(caps) = &self.inventory else {
            return None;
        };
        Some(inspection_from_capabilities(
            caps,
            Some(&self.selected()?.id),
        ))
    }

    fn refresh_controls(&mut self) {
        self.controls = self
            .inspection()
            .map(|inspection| {
                resolve_runtime_controls(&inspection, &self.choices.preferred_route())
            })
            .unwrap_or_default();
    }

    fn accept_inventory(&mut self, mut caps: MachineCapabilities) {
        let mut ids = HashSet::new();
        caps.providers
            .retain(|p| !p.id.trim().is_empty() && ids.insert(p.id.clone()));
        let Some(first) = caps.providers.first() else {
            self.inventory = Inventory::Unavailable(t("hosts.agent.noneAvailable").into());
            return;
        };
        // A previous preference is a hint, never a provider invented by the client.
        if !self
            .choices
            .selected_runtime_id
            .as_ref()
            .is_some_and(|id| ids.contains(id))
        {
            self.choices.selected_runtime_id = Some(first.id.clone());
        }
        self.inventory = Inventory::Ready(Box::new(caps));
        self.refresh_controls();
    }

    fn select(&mut self, id: AgentSessionControlId, value: String) {
        let Some(inspection) = self.inspection() else {
            return;
        };
        let route = self.choices.preferred_route();
        if !self
            .controls
            .iter()
            .any(|c| c.id == id && c.options.iter().any(|o| o.value == value))
        {
            return;
        }
        let patch = route_patch_for_control(&inspection, &route, id, &value);
        // Host IDs are opaque and may not be registered on this computer.
        if let Some(runtime) = &self.choices.selected_runtime_id {
            self.choices
                .routes
                .insert(runtime.clone(), route.merged(&patch));
            self.refresh_controls();
        }
    }

    pub fn trigger(&self) -> (String, Option<String>) {
        if let Some(provider) = self.selected() {
            return session_menu::trigger_summary(&self.controls, &provider.display_name);
        }
        let text = match self.inventory {
            Inventory::Pending { .. } => t("hosts.agent.discovering"),
            _ => t("hosts.agent.noneAvailable"),
        };
        (text.into(), None)
    }
}

impl AgentBenchLauncher {
    pub(super) fn remote_draft(&self, slot: LauncherSlot) -> Option<&RemoteDraft> {
        match &self.pages.get(&slot)?.target {
            DraftTarget::Remote(draft) => Some(draft),
            _ => None,
        }
    }

    fn remote_draft_mut(&mut self, slot: LauncherSlot) -> Option<&mut RemoteDraft> {
        match &mut self.pages.get_mut(&slot)?.target {
            DraftTarget::Remote(draft) => Some(draft),
            _ => None,
        }
    }

    pub(super) fn is_remote_slot(&self, slot: LauncherSlot, root: Option<&Path>) -> bool {
        self.remote_draft(slot).is_some()
            || root
                .and_then(MachineId::remote_target_from_tab_root)
                .is_some()
    }

    pub(super) fn new_remote_draft(&self, root: &Path, cx: &App) -> Option<Box<RemoteDraft>> {
        let key = RemoteKey {
            authority: crate::app::cloud_authority::account_key(cx)?,
            root: root.to_owned(),
        };
        let (device, folder) = MachineId::remote_target_from_tab_root(root)?;
        let (hosts, name, prompt) = Self::remote_host(device, folder, cx).ok()?;
        let port = Arc::new(HostClient::remote_ssh(
            hosts.clone(),
            folder.to_owned(),
            name,
        ));
        Some(Box::new(RemoteDraft {
            choices: self.remote_choices.get(&key).cloned().unwrap_or_default(),
            key,
            hosts,
            port,
            prompt,
            inventory: Inventory::Idle,
            controls: Vec::new(),
        }))
    }

    pub(super) fn retry_remote_inventory(&mut self, slot: LauncherSlot, cx: &mut Context<Self>) {
        let Some(draft) = self.remote_draft_mut(slot) else {
            return;
        };
        if !matches!(draft.inventory, Inventory::Idle | Inventory::Unavailable(_)) {
            return;
        }
        if !draft.current(cx) {
            draft.inventory = Inventory::Unavailable(t("hosts.folder.denied").into());
            cx.notify();
            return;
        }
        let port = draft.port.clone();
        let worker = port.clone();
        let discovery = cx
            .background_executor()
            .spawn(async move { worker.discover(false) });
        draft.inventory = Inventory::Pending {
            _task: cx.spawn(async move |this, cx| {
                let result = discovery.await;
                let _ = this.update(cx, |s, cx| {
                    let Some(draft) = s.remote_draft_mut(slot) else {
                        return;
                    };
                    if !Arc::ptr_eq(&draft.port, &port) {
                        return;
                    }
                    match result {
                        _ if !draft.current(cx) => {
                            draft.inventory =
                                Inventory::Unavailable(t("hosts.folder.denied").into());
                        }
                        Err(err) => draft.inventory = Inventory::Unavailable(err.message),
                        Ok(caps) => draft.accept_inventory(caps),
                    }
                    cx.notify();
                });
            }),
        };
        cx.notify();
    }

    pub(super) fn remote_session_menu(
        &self,
        slot: LauncherSlot,
        draft: &RemoteDraft,
        chats: bool,
        cx: &Context<Self>,
    ) -> SessionMenu {
        let host = cx.weak_entity();
        let controls_host = host.clone();
        let retry_host = host.clone();
        let selected = draft.selected().map(|p| p.id.clone());
        let agent_port = Arc::downgrade(&draft.port);
        let control_port = agent_port.clone();
        let notice = match &draft.inventory {
            Inventory::Unavailable(reason) => Some(SessionMenuNotice {
                selector: "launcher-remote-unavailable",
                setup: Some(
                    SessionMenuSetup::new(
                        t("hosts.agent.noneAvailable"),
                        reason.clone(),
                        t("cloud.personalAgent.retry"),
                        Rc::new(move |_, cx| {
                            let _ =
                                retry_host.update(cx, |s, cx| s.retry_remote_inventory(slot, cx));
                        }),
                    )
                    .keep_open(),
                ),
                ..Default::default()
            }),
            _ => None,
        };
        SessionMenu {
            prefix: "launcher",
            agents: draft
                .providers()
                .iter()
                .map(|p| AgentChoice {
                    id: p.id.clone(),
                    label: p.display_name.clone().into(),
                    icon_key: p.icon_key.clone().unwrap_or_else(|| p.id.clone()),
                    available: chats,
                    focus: None,
                    attention: false,
                    note: None,
                })
                .collect(),
            installable: Vec::new(),
            current_agent: selected.clone(),
            on_agent: Some(Rc::new(move |id, _, cx| {
                let _ = host.update(cx, |s, cx| {
                    if let Some(draft) = s.remote_draft_mut(slot)
                        && agent_port.ptr_eq(&Arc::downgrade(&draft.port))
                        && draft.providers().iter().any(|p| p.id == id)
                    {
                        draft.choices.selected_runtime_id = Some(id);
                        draft.refresh_controls();
                        cx.notify();
                    }
                });
            })),
            controls: draft.controls.clone(),
            loading: matches!(draft.inventory, Inventory::Pending { .. }),
            on_control: Rc::new(move |id, value, _, cx| {
                let _ = controls_host.update(cx, |s, cx| {
                    if let Some(draft) = s.remote_draft_mut(slot)
                        && control_port.ptr_eq(&Arc::downgrade(&draft.port))
                        && draft.choices.selected_runtime_id == selected
                    {
                        draft.select(id, value);
                        cx.notify();
                    }
                });
            }),
            disabled: !chats,
            notice,
            footnote: None,
        }
    }

    pub(super) fn submit_remote_draft(
        &mut self,
        slot: LauncherSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let LauncherSlot::Tab(tab) = slot else { return };
        let Some(bench) = self.workbench.upgrade() else {
            return;
        };
        let Some(draft) = self.remote_draft(slot) else {
            return;
        };
        let root = &draft.key.root;
        if !draft.current(cx) || bench.read(cx).tab_root(tab) != Some(root) {
            self.set_launch_error(slot, t("hosts.folder.denied").into(), cx);
            cx.notify();
            return;
        }
        let Some(provider) = draft.selected() else {
            self.set_picker_open(slot, true, cx);
            return;
        };
        let Some(permit) = bench.update(cx, |w, cx| w.reserve_creation(ItemKind::Chat, tab, cx))
        else {
            return;
        };
        let controls = &draft.controls;
        let value = |id| {
            controls
                .iter()
                .find(|c| c.id == id)
                .and_then(|c| c.value.clone())
        };
        let start = machine_pool::RemoteChat::New {
            port: draft.port.clone(),
            provider: provider.id.clone(),
            model: value(AgentSessionControlId::Model),
            effort: value(AgentSessionControlId::Effort),
            mode: value(AgentSessionControlId::Mode),
        };
        let item = self
            .pool
            .remote_host_chat(start, draft.prompt.clone(), root, window, cx);
        // A stale reservation must neither send a turn nor consume the draft.
        let conversation = item.conversation().clone();
        if bench
            .update(cx, |w, cx| w.commit_creation(permit, Rc::new(item), cx))
            .is_none()
        {
            return;
        }
        let submission = self.build_seeded_submission(slot, cx);
        self.remote_choices
            .insert(draft.key.clone(), draft.choices.clone());
        self.remove_page(slot);
        conversation.update(cx, |chat, cx| {
            chat.set_seeded_submission(submission, window, cx)
        });
        cx.notify();
    }
}
