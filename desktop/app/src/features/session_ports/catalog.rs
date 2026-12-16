//! One cancellable subscription per live picker target. The Host coalesces
//! invalidations. Idle pickers do no polling and never wake a sleeping VM.
use super::{CatalogUpdates, HostClient};
use crate::agent::contract::session_port::{
    AgentCatalogMode, MachineCapabilities, SessionPortError,
};
use gpui::{Context, Task};

pub(crate) enum CatalogStart {
    Load(HostClient, bool),
    Follow(CatalogUpdates),
}

pub(crate) fn follow_catalog<T: 'static>(
    cx: &mut Context<T>,
    mode: AgentCatalogMode,
    start: CatalogStart,
    accept: impl Fn(&mut T, Result<MachineCapabilities, SessionPortError>, &mut Context<T>) -> bool
    + 'static,
) -> Task<()> {
    cx.spawn(async move |this, cx| {
        let mut next = start;
        loop {
            let (client, refresh) = match next {
                CatalogStart::Load(client, refresh) => (client, refresh),
                CatalogStart::Follow(mut updates) => {
                    if !updates.changed().await {
                        break;
                    }
                    (updates.client(), false)
                }
            };
            let response = cx
                .background_executor()
                .spawn(async move { client.agent_catalog(mode, refresh) })
                .await;
            let (result, updates) = match response {
                Ok(snapshot) => (Ok(snapshot.capabilities), Some(snapshot.updates)),
                Err(error) => (Err(error), None),
            };
            if !this
                .update(cx, |state, cx| accept(state, result, cx))
                .unwrap_or(false)
            {
                break;
            }
            let Some(updates) = updates else { break };
            next = CatalogStart::Follow(updates);
        }
    })
}
