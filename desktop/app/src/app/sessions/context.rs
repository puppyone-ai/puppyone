//! Per-window navigation for native panes and template slots. Keep heavyweight
//! resources in their original owners (live tabs, Explorer, MachinePool).
use super::*;
use crate::app::active_context::ActiveContext;

#[derive(Default)]
pub(super) struct WorkspaceStore {
    pub active: ActiveContext,
    // Routing hints only. A remembered folder never confers access.
    last: HashMap<Machine, WorkspaceTarget>,
    authority: Option<String>,
}

impl WorkspaceStore {
    pub(super) fn upgrade_remote_address(&mut self, registration: &str, device: &str) -> bool {
        if let Some(WorkspaceTarget::Remote { folder_id, .. }) =
            self.last.remove(&Machine::remote(registration))
        {
            self.last
                .entry(Machine::remote(device))
                .or_insert(WorkspaceTarget::Remote {
                    device_id: device.to_owned(),
                    folder_id,
                });
        }
        self.active.upgrade_remote_address(registration, device)
    }

    fn remember(&mut self, target: &WorkspaceTarget) {
        self.last.insert(target.machine(), target.clone());
    }
}

impl Sessions {
    /// Forget non-local routing hints when the deployment, login or account
    /// changes. Provider access is still checked on each individual action.
    pub fn sync_authority(&mut self, cx: &mut Context<Self>) -> bool {
        let current = crate::app::cloud_authority::account_key(cx);
        if self.navigation.authority == current {
            return false;
        }
        let was_signed_in = self.navigation.authority.is_some();
        self.navigation.authority = current;
        if !was_signed_in {
            return false;
        }
        self.navigation.last.retain(|m, _| *m == Machine::Local);
        if self.forget_remote_threads(|_| true) {
            self.persist();
        }
        self.remote_states.clear();
        self.retired_remote.clear();
        self.remote_unread.clear();
        self.recent.retain(|id| {
            self.library
                .card_of(id)
                .is_some_and(|c| c.machine == Machine::Local)
        });
        if self.active_machine() != Machine::Local {
            let local = self
                .last_local_root()
                .unwrap_or_else(crate::platform::paths::home_dir);
            self.browse_workspace(WorkspaceTarget::Local(local), cx);
        }
        cx.notify();
        true
    }

    pub fn detach_remote_chat(&mut self, cx: &mut Context<Self>) {
        if self.context().card().is_some()
            && let Some(target @ WorkspaceTarget::Remote { .. }) =
                self.context().workspace().cloned()
        {
            self.navigation.active.browse_workspace(target);
            crate::features::computers::server_status_feed(cx)
                .update(cx, |f, cx| f.set_active_session(None, cx));
            cx.notify();
        }
    }

    pub fn context(&self) -> &ActiveContext {
        &self.navigation.active
    }

    pub fn active_machine(&self) -> Machine {
        self.context().machine().clone()
    }

    pub fn last_local_root(&self) -> Option<PathBuf> {
        self.navigation
            .last
            .get(&Machine::Local)?
            .local_root()
            .map(Path::to_owned)
    }

    pub fn selected_remote_folder(&self, device: &str) -> Option<String> {
        let target = self
            .navigation
            .last
            .get(&Machine::remote(device.to_owned()))?;
        target.remote_target().map(|(_, folder)| folder.to_owned())
    }

    /// A browse intent may have no chat. Leave the outgoing card and its
    /// native views alive, but detach them from focus, read receipts and input.
    pub fn browse_workspace(&mut self, target: WorkspaceTarget, cx: &mut Context<Self>) {
        if !self.machine_visible(&target.machine()) || self.context().workspace() == Some(&target) {
            return;
        }
        if target.machine() != Machine::Local {
            self.navigation.authority = crate::app::cloud_authority::account_key(cx);
        }
        self.navigation.remember(&target);
        self.navigation.active.browse_workspace(target);
        self.finish_browse(cx);
    }

    pub fn browse_remote_machine(&mut self, device: &str, cx: &mut Context<Self>) {
        self.navigation.authority = crate::app::cloud_authority::account_key(cx);
        self.navigation.active.browse_remote_machine(device);
        self.finish_browse(cx);
    }

    fn finish_browse(&mut self, cx: &mut Context<Self>) {
        self.detach_directory_if_needed();
        if self.pending_cloud_card.take().is_some() {
            self.workbench
                .update(cx, |b, cx| b.set_pending_card(None, cx));
        }
        if self.shown().is_none() {
            crate::features::computers::server_status_feed(cx)
                .update(cx, |feed, cx| feed.set_active_session(None, cx));
        }
        cx.notify();
    }

    /// Publish the binding before notifying consumers. A queued event only
    /// carries its revision, so a superseded activation cannot replay a target.
    pub(super) fn activate(
        &mut self,
        target: Option<WorkspaceTarget>,
        card: Option<String>,
        draft: bool,
        cx: &mut Context<Self>,
    ) {
        let target = target.unwrap_or_else(|| {
            WorkspaceTarget::Local(
                self.last_local_root()
                    .unwrap_or_else(crate::platform::paths::home_dir),
            )
        });
        if target.machine() != Machine::Local {
            self.navigation.authority = crate::app::cloud_authority::account_key(cx);
        }
        self.navigation.remember(&target);
        let active = &mut self.navigation.active;
        let generation = match (draft, card) {
            (true, id) => active.activate_new_draft(id, target),
            (_, Some(id)) => active.activate_card(id, target),
            _ => active.browse_workspace(target),
        };
        if let Some(pending) = self.pending_cloud_card.as_mut() {
            pending.generation = generation;
        }
        self.detach_directory_if_needed();
        cx.emit(SessionsEvent::Activated { generation });
        cx.notify();
    }

    pub fn matches_scope(&self, card: &Card) -> bool {
        if card.machine != *self.context().machine() {
            return false;
        }
        match self.context().workspace() {
            Some(WorkspaceTarget::Remote { folder_id, .. }) => card.sessions.iter().all(|s| {
                s.remote_folder
                    .as_deref()
                    .is_some_and(|f| f.eq_ignore_ascii_case(folder_id))
            }),
            None if card.machine.is_remote() => false,
            _ => true,
        }
    }

    pub fn shown(&self) -> Option<&str> {
        let id = self.mounted_card.as_deref()?;
        let card = self.library.card(id)?;
        if matches!(card.machine, Machine::Remote(_)) && self.context().card() != Some(id) {
            return None;
        }
        self.matches_scope(card).then_some(id)
    }

    /// A native workbench may still contain a warm conversation from a
    /// different machine. Never mount it into a file-only scope.
    pub fn chat_visible(&self, cx: &App) -> bool {
        match self.context().machine() {
            Machine::Remote(id) => {
                self.shown().is_some() && self.remote_chat_folder(id, cx).is_some()
            }
            _ => self.mounted_card.is_none() || self.shown().is_some(),
        }
    }

    pub(in crate::app) fn chat_notice(&self, cx: &App) -> Option<ChatNotice> {
        if let Some(issue) = self.connection_notice(cx) {
            return Some(issue);
        }
        if self.chat_visible(cx) {
            return None;
        }
        let key = match self.context().machine() {
            Machine::Remote(id) if self.remote_chat_folder(id, cx).is_none() => {
                if let Some(catalog) = crate::features::computers::current(cx)
                    && let Some(device) = catalog.other_device(id)
                    && !catalog.reachable(device, cx)
                {
                    return Some(ChatNotice::Offline {
                        platform: device.platform.clone(),
                        name: catalog.device_label(device),
                    });
                }
                if self.context().workspace().is_none() {
                    return Some(ChatNotice::Status(crate::localization::t(
                        crate::features::computers::machine_notice(id, cx),
                    )));
                }
                let folder = self.selected_remote_folder(id);
                if crate::features::computers::current(cx)
                    .and_then(|c| c.remote_folder_for(id, folder.as_deref()))
                    .is_some()
                {
                    "hosts.agent.filesOnly"
                } else {
                    "hosts.folder.denied"
                }
            }
            _ => "puppytwo.sidebar.newChat",
        };
        Some(ChatNotice::Status(crate::localization::t(key)))
    }
}
