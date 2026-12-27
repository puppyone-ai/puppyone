//! The regular launcher reads available agents from the selected computer.
//! Each draft owns its unbound Agent Client. Only the first send binds it.
use super::*;
use crate::agent::contract::session_port::{
    AgentAvailability, AgentCatalogMode, MachineCapabilities, ProviderCapability,
};
use crate::features::chat_session::session_menu::{
    self, AgentChoice, SessionMenu, SessionMenuNotice, SessionMenuSetup,
};
use crate::features::session_ports::{
    CatalogStart, AgentClient, follow_catalog, inspection_from_capabilities,
};
use crate::localization::t;
use po_client::server_access::connections::ServerConnections;
use std::path::Path;

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct RemoteKey {
    authority: String,
    root: PathBuf,
}

enum Inventory {
    Idle,
    Pending,
    Unavailable(String),
    Ready(Box<MachineCapabilities>),
}

pub(super) struct RemoteDraft {
    key: RemoteKey,
    servers: Arc<ServerConnections>,
    name: String,
    signing_in: Option<Entity<crate::features::terminal::TerminalView>>,
    port: Arc<AgentClient>,
    pub prompt: String,
    inventory: Inventory,
    catalog_task: Option<Task<()>>,
    loaded_at: Option<std::time::Instant>,
    choices: AgentRoutingPreferences,
    // Rebuild only when the Server reply or selection changes, never while rendering.
    controls: Vec<AgentSessionControl>,
}

impl RemoteDraft {
    fn current(&self, cx: &App) -> bool {
        let Some((device, folder)) = ConnectionTarget::remote_target_from_tab_root(&self.key.root)
        else {
            return false;
        };
        let Some(catalog) = crate::features::computers::current(cx) else {
            return false;
        };
        crate::app::cloud_authority::account_key(cx).as_ref() == Some(&self.key.authority)
            && catalog
                .servers()
                .is_some_and(|servers| Arc::ptr_eq(&servers, &self.servers))
            && catalog
                .remote_agent_for(device, Some(folder))
                .is_some_and(|(computer, _)| catalog.reachable(computer, cx))
    }

    fn providers(&self) -> &[ProviderCapability] {
        match &self.inventory {
            Inventory::Ready(caps) => &caps.providers,
            _ => &[],
        }
    }

    fn sign_in_row(&self, id: &str) -> Option<&crate::agent::contract::session_port::AgentListing> {
        let Inventory::Ready(caps) = &self.inventory else {
            return None;
        };
        caps.agent_list
            .as_ref()?
            .iter()
            .find(|row| row.id == id && row.availability == AgentAvailability::SignInRequired)
    }

    pub(super) fn modes(&self) -> Option<&AgentSessionControl> {
        session_menu::mode_control(&self.controls)
    }

    pub(super) fn port_key(&self) -> std::sync::Weak<AgentClient> {
        Arc::downgrade(&self.port)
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

    fn accept_inventory(&mut self, caps: MachineCapabilities) {
        self.loaded_at = Some(std::time::Instant::now());
        // First visit may select a default. A missing remembered or explicit
        // choice must stay unresolved until a person chooses a replacement.
        if self.choices.selected_runtime_id.is_none() {
            self.choices.selected_runtime_id =
                po_client::server_access::agent::remote::RemoteSelection::sole_default(&caps)
                    .map(|choice| choice.provider);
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
        // Server-provided IDs are opaque and may not be registered on this computer.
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
        if let Some(id) = self.choices.selected_runtime_id.as_deref()
            && let Some(row) = self.sign_in_row(id)
        {
            return (row.display_name.clone(), None);
        }
        let text = match self.inventory {
            Inventory::Ready(_) if !self.providers().is_empty() && self.choices.selected_runtime_id.is_none() => {
                t("settings.nav.agents")
            }
            Inventory::Ready(_) if !self.providers().is_empty() => t("hosts.agent.chooseAgain"),
            Inventory::Pending => t("hosts.agent.discovering"),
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
                .and_then(ConnectionTarget::remote_target_from_tab_root)
                .is_some()
    }

    pub(super) fn new_remote_draft(&self, root: &Path, cx: &App) -> Option<Box<RemoteDraft>> {
        let key = RemoteKey {
            authority: crate::app::cloud_authority::account_key(cx)?,
            root: root.to_owned(),
        };
        let (device, folder) = ConnectionTarget::remote_target_from_tab_root(root)?;
        let (servers, name, prompt) = Self::remote_computer(device, folder, cx).ok()?;
        let port = Arc::new(AgentClient::remote_ssh(
            servers.clone(),
            folder.to_owned(),
            name.clone(),
        ));
        Some(Box::new(RemoteDraft {
            choices: self.remote_choices.get(&key).cloned().unwrap_or_default(),
            key,
            servers,
            name,
            signing_in: None,
            port,
            prompt,
            inventory: Inventory::Idle,
            catalog_task: None,
            loaded_at: None,
            controls: Vec::new(),
        }))
    }

    pub(super) fn retry_remote_inventory(&mut self, slot: LauncherSlot, cx: &mut Context<Self>) {
        let Some(draft) = self.remote_draft_mut(slot) else {
            return;
        };
        if matches!(draft.inventory, Inventory::Pending) {
            return;
        }
        let refresh = matches!(draft.inventory, Inventory::Unavailable(_))
            || matches!(&draft.inventory, Inventory::Ready(_) if draft.selected().is_none());
        if !refresh
            && draft
                .loaded_at
                .is_some_and(|at| at.elapsed().as_secs() < 30)
        {
            return;
        }
        if !draft.current(cx) {
            draft.inventory = Inventory::Unavailable(t("hosts.folder.denied").into());
            cx.notify();
            return;
        }
        let port = draft.port.clone();
        if !matches!(draft.inventory, Inventory::Ready(_)) {
            draft.inventory = Inventory::Pending;
        }
        draft.catalog_task = Some(follow_catalog(
            cx,
            AgentCatalogMode::Detailed,
            CatalogStart::Load((*port).clone(), refresh),
            move |s, result, cx| {
                let Some(draft) = s.remote_draft_mut(slot) else {
                    return false;
                };
                if !Arc::ptr_eq(&draft.port, &port) {
                    return false;
                }
                let current = draft.current(cx);
                match result {
                    _ if !current => {
                        draft.inventory = Inventory::Unavailable(t("hosts.folder.denied").into())
                    }
                    Err(err) => draft.inventory = Inventory::Unavailable(err.message),
                    Ok(caps) => draft.accept_inventory(caps),
                }
                cx.notify();
                current
            },
        ));
        cx.notify();
    }

    fn sign_in_on_peer(
        &mut self,
        slot: LauncherSlot,
        port: &std::sync::Weak<AgentClient>,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.remote_draft(slot) else {
            return;
        };
        let LauncherSlot::Tab(tab) = slot else { return };
        if !draft.current(cx)
            || !port.ptr_eq(&Arc::downgrade(&draft.port))
            || draft.choices.selected_runtime_id.as_deref() != Some(id)
            || !draft.sign_in_row(id).is_some_and(|row| row.can_sign_in)
            || draft.signing_in.is_some()
            || self
                .workbench
                .upgrade()
                .is_none_or(|wb| wb.read(cx).tab_root(tab) != Some(&draft.key.root))
        {
            return;
        }
        let root = draft.key.root.clone();
        let Some((device, folder)) = ConnectionTarget::remote_target_from_tab_root(&root) else {
            return;
        };
        let Ok((servers, computer_name, _)) = Self::remote_computer(device, folder, cx) else {
            return;
        };
        let target = crate::features::computers::Target {
            servers,
            device: device.into(),
            folder: folder.into(),
            computer_name,
            capabilities: vec!["folder.agent".into()],
        };
        let Some(view) = self.place_server_sign_in(target, id, root, window, cx) else {
            return;
        };
        let Some(draft) = self.remote_draft_mut(slot) else {
            return;
        };
        draft.signing_in = Some(view.clone());
        cx.observe(&view, move |s, view, cx| {
            if !view.read(cx).running
                && let Some(draft) = s.remote_draft_mut(slot)
                && draft.signing_in.as_ref() == Some(&view)
            {
                draft.signing_in = None;
                draft.inventory = Inventory::Unavailable(t("hosts.agent.discovering").into());
                s.retry_remote_inventory(slot, cx);
            }
        })
        .detach();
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
        let selected = draft.choices.selected_runtime_id.clone();
        let agent_port = Arc::downgrade(&draft.port);
        let control_port = agent_port.clone();
        let sign_in = selected.as_deref().and_then(|id| draft.sign_in_row(id));
        let reason = match &draft.inventory {
            Inventory::Ready(_) if draft.selected().is_none() && !draft.providers().is_empty() => {
                selected.as_ref().map(|_| t("hosts.agent.chooseAgain").to_string())
            }
            Inventory::Unavailable(reason) => Some(reason.clone()),
            Inventory::Ready(_) if draft.selected().is_none() => {
                Some(t("hosts.agent.noneAvailable").to_string())
            }
            _ => None,
        };
        let notice = if let Some(row) = sign_in.filter(|r| r.can_sign_in) {
            let id = row.id.clone();
            let port = agent_port.clone();
            let args = [
                ("computer", draft.name.clone().into()),
                ("account", row.display_name.clone().into()),
            ];
            Some(SessionMenuNotice {
                selector: "launcher-remote-sign-in",
                setup: Some(
                    SessionMenuSetup::new(
                        row.display_name.clone(),
                        crate::localization::tf("cloud.computer.setup.body", &args),
                        t("puppytwo.picker.signInAction"),
                        Rc::new(move |window, cx| {
                            let _ = retry_host.update(cx, |s, cx| {
                                s.sign_in_on_peer(slot, &port, &id, window, cx)
                            });
                        }),
                    )
                    .busy(draft.signing_in.is_some()),
                ),
                ..Default::default()
            })
        } else {
            reason.map(|reason| SessionMenuNotice {
                selector: "launcher-remote-unavailable",
                setup: Some(
                    SessionMenuSetup::new(
                        draft.name.clone(),
                        reason,
                        t("cloud.personalAgent.retry"),
                        Rc::new(move |_, cx| {
                            let _ =
                                retry_host.update(cx, |s, cx| s.retry_remote_inventory(slot, cx));
                        }),
                    )
                    .keep_open(),
                ),
                ..Default::default()
            })
        };
        let mut agents = draft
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
            .collect::<Vec<_>>();
        if let Inventory::Ready(caps) = &draft.inventory
            && let Some(rows) = &caps.agent_list
        {
            for row in rows
                .iter()
                .filter(|row| row.availability == AgentAvailability::SignInRequired)
            {
                agents.push(AgentChoice {
                    id: row.id.clone(),
                    label: row.display_name.clone().into(),
                    icon_key: row.icon_key.clone().unwrap_or_else(|| row.id.clone()),
                    available: chats && row.can_sign_in,
                    focus: None,
                    attention: true,
                    note: None,
                });
            }
        }
        SessionMenu {
            prefix: "launcher",
            agents,
            installable: Vec::new(),
            current_agent: selected.clone(),
            on_agent: Some(Rc::new(move |id, _, cx| {
                let _ = host.update(cx, |s, cx| {
                    if let Some(draft) = s.remote_draft_mut(slot)
                        && agent_port.ptr_eq(&Arc::downgrade(&draft.port))
                        && (draft.providers().iter().any(|p| p.id == id)
                            || draft.sign_in_row(&id).is_some_and(|row| row.can_sign_in))
                    {
                        let changed = draft.choices.selected_runtime_id.as_ref() != Some(&id);
                        draft.choices.selected_runtime_id = Some(id);
                        draft.refresh_controls();
                        if changed {
                            s.page_mut(slot, cx).permission = None;
                        }
                        cx.notify();
                    }
                });
            })),
            controls: draft.controls.clone(),
            loading: matches!(draft.inventory, Inventory::Pending),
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
        let Ok(mode) = self.draft_permission(slot, &provider.id, None, cx) else {
            self.reject_draft_permission(slot, cx);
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
            mode,
        };
        let item = self
            .pool
            .remote_computer_chat(start, draft.prompt.clone(), root, window, cx);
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
