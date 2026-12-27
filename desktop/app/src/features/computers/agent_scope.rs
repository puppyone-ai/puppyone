use gpui::{App, Global};
pub(super) use po_client::application::computers::session_status::SharedAgentScope;

struct ScopeGlobal(SharedAgentScope);
impl Global for ScopeGlobal {}

/// Process-wide [`SharedAgentScope`] synced by [`LocalServerConnection`].
pub fn shared_agent_scope(cx: &mut App) -> SharedAgentScope {
    if let Some(existing) = cx.try_global::<ScopeGlobal>() {
        return existing.0.clone();
    }
    let scope = SharedAgentScope::default();
    cx.set_global(ScopeGlobal(scope.clone()));
    scope
}
