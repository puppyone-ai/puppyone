//! Native view of a scoped Host catalog. The Host, not the phone's icon map,
//! supplies the provider identity, readiness and model choices.
use crate::{AgentModelInfo, MobileError, SharedFolder};
use po_client::features::session_ports::host::CatalogStart;
use po_client::features::session_ports::remote_host::RemoteSelection;
use po_contracts::agent::contract::session_port::{
    AgentAvailability, MachineCapabilities,
};
use po_workspace::cloud::auth::Cancellation;
use po_workspace::workspace::hosts::protocol::Capability;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ServerAgentState {
    Ready,
    Detected,
    SignInRequired,
    NotInstalled,
    Unavailable,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ServerAgent {
    pub id: String,
    pub label: String,
    pub icon_key: Option<String>,
    pub state: ServerAgentState,
    pub models: Vec<AgentModelInfo>,
    pub modes: Vec<String>,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct ServerAgentChoice {
    pub provider: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
}

impl From<ServerAgentChoice> for RemoteSelection {
    fn from(c: ServerAgentChoice) -> Self {
        Self {
            provider: c.provider,
            model: c.model,
            effort: c.effort,
            mode: c.mode,
        }
    }
}

#[derive(uniffi::Object)]
pub struct ServerAgentCatalog {
    pub(crate) capabilities: MachineCapabilities,
    pub(crate) checking_logins: bool,
}

#[uniffi::export]
impl ServerAgentCatalog {
    /// iOS starter preference, only before the person has chosen an Agent.
    pub fn draft_default(&self) -> Option<ServerAgentChoice> {
        if self.checking_logins {
            return None;
        }
        let mut fallback = None;
        for provider in &self.capabilities.providers {
            if provider.id.trim().is_empty() {
                continue;
            }
            let models = provider.resolved_models();
            let model = models.iter().find(|m| m.is_default).or_else(|| models.first());
            let choice = ServerAgentChoice {
                provider: provider.id.clone(),
                model: model.map(|m| m.id.clone()),
                effort: model.and_then(|m| m.effective_default_effort().map(str::to_owned)),
                mode: None,
            };
            if model.is_some() {
                return Some(choice);
            }
            fallback.get_or_insert(choice);
        }
        fallback
    }

    pub fn selection(
        &self,
        previous: Option<ServerAgentChoice>,
        allow_default: bool,
    ) -> Option<ServerAgentChoice> {
        if let Some(previous) = previous {
            return RemoteSelection::from(previous.clone())
                .validate(&self.capabilities)
                .ok()
                .map(|_| previous);
        }
        if !allow_default || self.checking_logins {
            return None;
        }
        let c = RemoteSelection::sole_default(&self.capabilities)?;
        Some(ServerAgentChoice {
            provider: c.provider,
            model: c.model,
            effort: c.effort,
            mode: c.mode,
        })
    }

    pub fn rows(&self) -> Vec<ServerAgent> {
        let caps = &self.capabilities;
        let mut rows = Vec::new();
        for provider in &caps.providers {
            let models = provider
                .resolved_models()
                .into_iter()
                .map(|model| AgentModelInfo {
                    label: model.display_label().to_owned(),
                    default_effort: model.effective_default_effort().map(str::to_owned),
                    id: model.id,
                    efforts: model.reasoning_efforts,
                    is_default: model.is_default,
                })
                .collect();
            rows.push(ServerAgent {
                id: provider.id.clone(),
                label: if provider.display_name.is_empty() {
                    provider.id.clone()
                } else {
                    provider.display_name.clone()
                },
                icon_key: provider.icon_key.clone(),
                state: ServerAgentState::Ready,
                modes: provider.modes.clone(),
                models,
            });
        }
        if self.checking_logins {
            return rows;
        }
        for row in caps.agent_list.iter().flatten() {
            if rows.iter().any(|p| p.id == row.id) {
                continue;
            }
            rows.push(ServerAgent {
                id: row.id.clone(),
                label: if row.display_name.is_empty() {
                    row.id.clone()
                } else {
                    row.display_name.clone()
                },
                icon_key: row.icon_key.clone(),
                models: Vec::new(),
                modes: Vec::new(),
                state: match row.availability {
                    AgentAvailability::Detected => ServerAgentState::Detected,
                    AgentAvailability::SignInRequired => ServerAgentState::SignInRequired,
                    AgentAvailability::NotInstalled => ServerAgentState::NotInstalled,
                    // A listing alone cannot authorize a runnable selection.
                    _ => ServerAgentState::Unavailable,
                },
            });
        }
        rows
    }
}

#[derive(uniffi::Object)]
pub struct ServerAgentFeed {
    folder: Arc<SharedFolder>,
    cursor: tokio::sync::Mutex<Option<CatalogStart>>,
    stop: Cancellation,
}

#[uniffi::export]
impl SharedFolder {
    pub fn agent_feed(self: Arc<Self>, refresh: bool) -> Result<Arc<ServerAgentFeed>, MobileError> {
        let start = CatalogStart::Load(self.host_client()?, refresh);
        Ok(Arc::new(ServerAgentFeed {
            folder: self,
            cursor: tokio::sync::Mutex::new(Some(start)),
            stop: Cancellation::default(),
        }))
    }
}

#[uniffi::export]
impl ServerAgentFeed {
    /// Yields ready options, then any pending login recheck, then Host changes.
    pub async fn next_agents(&self) -> Result<Option<Arc<ServerAgentCatalog>>, MobileError> {
        let mut cursor = self.cursor.lock().await;
        let Some(start) = cursor.take() else {
            return Ok(None);
        };
        self.folder.current(Capability::Agent)?;
        let result = tokio::select! {
            _ = self.stop.cancelled() => return Ok(None),
            result = start.next_picker() => result,
        };
        if self.stop.is_cancelled() {
            return Ok(None);
        }
        self.folder.current(Capability::Agent)?;
        let catalog = result
            .ok_or_else(|| MobileError::Failed {
                reason: "Agent connection closed. Refresh the list.".into(),
            })?
            .map_err(|e| MobileError::Failed { reason: e.message })?;
        *cursor = Some(catalog.next);
        Ok(Some(Arc::new(ServerAgentCatalog {
            capabilities: catalog.capabilities,
            checking_logins: catalog.checking_logins,
        })))
    }

    pub fn stop_following(&self) {
        self.stop.cancel();
    }
}
