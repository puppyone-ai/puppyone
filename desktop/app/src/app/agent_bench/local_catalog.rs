//! The local launcher's installation evidence is useful during startup and
//! for setup/terminal actions. Once connected, the Server owns the chat list.
use super::*;
use crate::agent::contract::session_port::{
    AgentAvailability, AgentCatalogMode, MachineCapabilities,
};
use crate::features::session_ports::{CatalogStart, follow_catalog};
use std::time::Instant;

#[derive(Default)]
pub(super) struct LocalCatalog {
    pub root: Option<PathBuf>,
    rows: Option<Vec<Installation>>,
    last_request: Option<Instant>,
    task: Option<Task<()>>,
}

pub(super) fn chat_rows(caps: &MachineCapabilities) -> Option<Vec<Installation>> {
    // Older ServerConnections only report signed-in providers. Keep local setup
    // evidence there so users can still find and sign in to installed CLIs.
    let rows = caps.agent_list.as_ref()?;
    Some(
        rows.iter()
            .filter_map(|row| {
                if matches!(
                    row.availability,
                    AgentAvailability::NotInstalled | AgentAvailability::Unavailable
                ) {
                    return None;
                }
                let mut installation = state::pending_local_installation(&row.id, &[])?;
                if !row.display_name.is_empty() {
                    installation.label = row.display_name.clone();
                }
                Some(installation)
            })
            .collect(),
    )
}

impl AgentBenchLauncher {
    pub(super) fn local_installations(&self) -> &[Installation] {
        if self.chat_mode
            && !self.discovery_override
            && let Some(rows) = &self.local_catalog.rows
        {
            return rows;
        }
        &self.installations
    }

    pub(super) fn local_choice_missing(&self, active: &Installation) -> bool {
        self.chat_mode
            && self.local_catalog.rows.is_some()
            && self.selection.desired_runtime_id().is_some_and(|desired| {
                !state::installation_matches(active, desired)
                    || !self
                        .visible_installations()
                        .iter()
                        .any(|i| state::installation_matches(i, desired))
            })
    }

    pub(super) fn load_local_catalog(&mut self, refresh: bool, cx: &mut Context<Self>) {
        if self.discovery_override
            || !self.chat_mode
            || self.is_cloud_target()
            || crate::features::computers::read_link(cx).is_none_or(|host| host.status.is_none())
        {
            return;
        }
        let Some(root) = self
            .shown
            .root
            .clone()
            .filter(|root| self.shown.roots.contains(root))
        else {
            return;
        };
        if !refresh
            && self
                .local_catalog
                .last_request
                .is_some_and(|at| at.elapsed().as_secs() < 30)
        {
            return;
        }
        let Ok(client) = self.chats.catalog_client(&root, cx) else {
            return;
        };
        self.local_catalog.root = Some(root.clone());
        self.local_catalog.last_request = Some(Instant::now());
        self.local_catalog.task = Some(follow_catalog(
            cx,
            AgentCatalogMode::Summary,
            CatalogStart::Load(client, refresh),
            move |s, result, cx| {
                if s.local_catalog.root.as_ref() != Some(&root) || s.discovery_override {
                    return false;
                }
                match result {
                    Ok(caps) => {
                        s.local_catalog.rows = chat_rows(&caps);
                        s.local_catalog.last_request = Some(Instant::now());
                        s.sync_placeholders(cx);
                    }
                    Err(_) => s.local_catalog.last_request = None,
                }
                cx.notify();
                true
            },
        ));
    }
}
