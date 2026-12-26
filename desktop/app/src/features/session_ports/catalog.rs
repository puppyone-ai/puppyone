//! One cancellable subscription per live picker target. The Server coalesces
//! invalidations. Idle pickers do no polling and never wake a sleeping VM.
use crate::agent::contract::session_port::{
    AgentCatalogMode, MachineCapabilities, SessionPortError,
};
use gpui::{Context, Task};
pub(crate) use po_client::server_access::agent::channel::CatalogStart;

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
            let Some(read) = next.next_read(mode).await else {
                break;
            };
            let response = cx.background_executor().spawn(async move { read() }).await;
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
