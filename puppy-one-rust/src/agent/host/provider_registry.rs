//! Composition root for Agent Provider specifications.
//!
//! Collects every built-in provider's [`ProviderSpec`] from its own folder
//! under `src/agent/runtimes/<product>/` and registers them into
//! [`crate::agent::contract::provider_catalog`].
use crate::agent::contract::provider_catalog::{
    ProviderSpec, install_default_provider_loader, register_providers,
};
use crate::agent::runtimes::{
    claude, codex, copilot, cursor, hermes, opencode_native, pi, puppyone_agent, workbuddy,
};
use std::sync::Once;

/// Collects the authoritative [`ProviderSpec`] list from each product folder.
pub fn builtin_provider_specs() -> Vec<ProviderSpec> {
    vec![
        puppyone_agent::spec::provider_spec(),
        codex::spec::provider_spec(),
        claude::spec::provider_spec(),
        opencode_native::spec::provider_spec(),
        pi::spec::provider_spec(),
        copilot::spec::provider_spec(),
        cursor::spec::provider_spec(),
        hermes::spec::provider_spec(),
        workbuddy::spec::provider_spec(),
    ]
}

fn install_legacy_session_hooks() {
    crate::agent::storage::legacy_session_format::register_legacy_channel_resolver(
        workbuddy::spec::CANONICAL_ID,
        workbuddy::workbuddy_channels::WORKBUDDY_INTERNATIONAL_CHANNEL.id,
        |source_scope_id, requested_runtime_id, environment, home| {
            workbuddy::workbuddy_history_source::legacy_work_buddy_runtime_id_for_source_scope(
                source_scope_id,
                environment,
                home,
            )
            .or_else(|| match requested_runtime_id {
                Some(id) if id == workbuddy::workbuddy_channels::WORKBUDDY_CHINA_CHANNEL.id => {
                    Some(workbuddy::workbuddy_channels::WORKBUDDY_CHINA_CHANNEL.id)
                }
                Some(id)
                    if id == workbuddy::workbuddy_channels::WORKBUDDY_INTERNATIONAL_CHANNEL.id =>
                {
                    Some(workbuddy::workbuddy_channels::WORKBUDDY_INTERNATIONAL_CHANNEL.id)
                }
                _ => None,
            })
            .unwrap_or(workbuddy::workbuddy_channels::WORKBUDDY_INTERNATIONAL_CHANNEL.id)
            .to_string()
        },
    );
}

/// Ensures built-in provider specs and legacy hooks are registered exactly once.
pub fn ensure_builtin_providers_registered() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        install_default_provider_loader(builtin_provider_specs);
        register_providers(builtin_provider_specs());
        install_legacy_session_hooks();
    });
}
