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
    pub async fn next_target(self) -> Option<(HostClient, bool)> {
        match self {
            Self::Load(client, refresh) => Some((client, refresh)),
            Self::Follow(mut updates) => {
                if !updates.changed().await {
                    return None;
                }
                Some((updates.client(), false))
            }
        }
    }

    pub async fn next(
        self,
        mode: AgentCatalogMode,
    ) -> Option<Result<HostCatalog, SessionPortError>> {
        let (client, refresh) = self.next_target().await?;
        Some(
            runtime()
                .spawn_blocking(move || client.agent_catalog(mode, refresh))
                .await
                .unwrap_or_else(|_| {
                    Err(SessionPortError::unavailable(
                        "Could not read the Agent catalog.",
                    ))
                }),
        )
    }
}
