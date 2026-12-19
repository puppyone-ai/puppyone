//! A cancel-by-drop cursor for a single target. The Host owns discovery;
//! consumers only choose when a detailed inspection is appropriate.
use super::{CatalogUpdates, HostCatalog, HostClient};
use crate::agent::contract::session_port::{AgentCatalogMode, SessionPortError};
use crate::workspace::hosts::remote::runtime;

pub enum CatalogStart {
    Load(HostClient, bool),
    Follow(CatalogUpdates),
}

impl CatalogStart {
    /// No polling. A closed subscription terminates the stream instead of
    /// opening a different computer or silently reusing an old snapshot.
    pub async fn next_read(
        self,
        mode: AgentCatalogMode,
    ) -> Option<impl FnOnce() -> Result<HostCatalog, SessionPortError> + Send> {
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
    ) -> Option<Result<HostCatalog, SessionPortError>> {
        let read = self.next_read(mode).await?;
        Some(
            runtime()
                .spawn_blocking(read)
                .await
                .unwrap_or_else(|_| {
                    Err(SessionPortError::unavailable(
                        "Could not read the Agent catalog.",
                    ))
                }),
        )
    }
}
