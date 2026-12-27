//! A cancel-by-drop cursor for a single target. The Server owns discovery;
//! consumers only choose when a detailed inspection is appropriate.
use super::{CatalogUpdates, AgentCatalogStream, AgentClient, client::needs_login_recheck};
use crate::agent::contract::session_port::{AgentCatalogMode, MachineCapabilities, SessionPortError};
use crate::server_access::connections::runtime;

pub enum CatalogStart {
    Load(AgentClient, bool),
    Follow(CatalogUpdates),
}

/// A ready Agent can be selected explicitly during the one-time login recheck.
/// Only a settled snapshot can establish a sole default or report a login refusal.
pub struct PickerCatalog {
    pub capabilities: MachineCapabilities,
    pub checking_logins: bool,
    pub next: CatalogStart,
}

impl CatalogStart {
    /// No polling. A closed subscription terminates the stream instead of
    /// opening a different computer or silently reusing an old snapshot.
    pub async fn next_read(
        self,
        mode: AgentCatalogMode,
    ) -> Option<impl FnOnce() -> Result<AgentCatalogStream, SessionPortError> + Send> {
        let (client, refresh, opening) = match self {
            Self::Load(client, refresh) => (client, refresh, true),
            Self::Follow(mut updates) => {
                if !updates.changed().await {
                    return None;
                }
                (updates.client(), false, false)
            }
        };
        // Let each platform schedule the same blocking read on its own executor.
        Some(move || client.read_catalog(mode, refresh, opening))
    }

    pub async fn next(
        self,
        mode: AgentCatalogMode,
    ) -> Option<Result<AgentCatalogStream, SessionPortError>> {
        let read = self.next_read(mode).await?;
        Some(run(read).await)
    }

    /// Like `next(Detailed)`, but a streaming picker need not wait for an unrelated
    /// login check. Stay on the original Server client. A push never starts a recheck.
    pub async fn next_picker(self) -> Option<Result<PickerCatalog, SessionPortError>> {
        let mode = AgentCatalogMode::Detailed;
        let mut start = self;
        if let Self::Load(client, false) = start {
            let first = match run(move || client.agent_catalog(mode, false)).await {
                Ok(first) => first,
                Err(error) => return Some(Err(error)),
            };
            if !needs_login_recheck(&first.capabilities) {
                return Some(Ok(first.into()));
            }
            start = Self::Load(first.updates.client(), true);
            if !first.capabilities.providers.is_empty() {
                return Some(Ok(PickerCatalog {
                    capabilities: first.capabilities,
                    checking_logins: true,
                    next: start,
                }));
            }
        }
        Some(start.next(mode).await?.map(Into::into))
    }
}

impl From<AgentCatalogStream> for PickerCatalog {
    fn from(catalog: AgentCatalogStream) -> Self {
        Self {
            capabilities: catalog.capabilities,
            checking_logins: false,
            next: CatalogStart::Follow(catalog.updates),
        }
    }
}

async fn run(
    read: impl FnOnce() -> Result<AgentCatalogStream, SessionPortError> + Send + 'static,
) -> Result<AgentCatalogStream, SessionPortError> {
    runtime().spawn_blocking(read).await.unwrap_or_else(|_| {
        Err(SessionPortError::unavailable("Could not read the Agent catalog."))
    })
}
