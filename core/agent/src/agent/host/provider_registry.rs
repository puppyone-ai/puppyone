//! The built-in Agent products: the one list that names them.
//!
//! Each product keeps everything about itself in
//! `src/agent/runtimes/<product>/` and exports it as one
//! [`ProviderBundle`]. This file lists the bundles; every per-layer list
//! below is derived from them and handed to the product-free layers
//! (`provider_catalog`, installation discovery, `platform::local_agent_setup`,
//! `platform::agent_activity`, the runtime registry). Adding a product with code is its
//! folder plus one line in [`builtin_bundles`]; adding a plain ACP product is
//! a directory of data under `assets/agents/acp/` (no code).
use crate::agent::contract::provider_catalog::{
    ProviderSpec, install_default_provider_loader, register_providers,
};
use crate::agent::runtime::provider_bundle::ProviderBundle;
use crate::agent::runtimes::{
    claude, codex, copilot, cursor, hermes, opencode_native, pi, puppyone_agent, workbuddy,
};
use crate::agent::tooling::connections::legacy_local_agent_inventory::{
    LocalAgent, install_default_local_agent_loader,
};
use crate::agent::tooling::connections::tools::local_agent_tool_registry::{
    LocalAgentToolDescriptor, install_default_local_agent_tools,
};
use crate::agent::tooling::installation::installation_definition::InstallationDefinition;
use crate::agent::tooling::installation::installation_registry::install_default_installation_loader;
use crate::platform::agent_activity::adapters::{
    ActivityAdapterSpec, install_default_adapter_loader,
};
use crate::platform::agent_activity::registration::{
    HookRegistrationSpec, install_default_hook_loader,
};
use crate::platform::local_agent_setup::{Route, install_default_route_loader};
use std::sync::Once;

/// Every built-in product, in catalog order: the products with code, then
/// the data-defined ACP products shipped in `assets/agents/acp/`.
pub fn builtin_bundles() -> Vec<ProviderBundle> {
    let mut bundles = vec![
        puppyone_agent::bundle::bundle(),
        codex::bundle::bundle(),
        claude::bundle::bundle(),
        opencode_native::bundle::bundle(),
        pi::bundle::bundle(),
        copilot::bundle::bundle(),
        cursor::bundle::bundle(),
        hermes::bundle::bundle(),
        workbuddy::bundle::bundle(),
    ];
    bundles.extend(crate::agent::runtimes::acp_registry::builtin_bundles());
    bundles
}

fn each<T>(part: impl FnMut(ProviderBundle) -> Vec<T>) -> Vec<T> {
    builtin_bundles().into_iter().flat_map(part).collect()
}

/// The catalog: every product's [`ProviderSpec`].
pub fn builtin_provider_specs() -> Vec<ProviderSpec> {
    each(|bundle| vec![bundle.spec])
}

/// Local installation discovery.
pub fn builtin_installation_definitions() -> Vec<InstallationDefinition> {
    each(|bundle| bundle.installations)
}

/// The local chat inventory: where each product's CLI is found.
pub fn builtin_local_agents() -> Vec<LocalAgent> {
    each(|bundle| bundle.local_agents)
}

/// Terminal-launched local tools and their readiness probes.
pub fn builtin_local_agent_tools() -> Vec<LocalAgentToolDescriptor> {
    each(|bundle| bundle.local_tools)
}

/// Official setup guides and reviewed install recipes.
pub fn builtin_setup_routes() -> Vec<Route> {
    each(|bundle| bundle.setup_routes)
}

/// Terminal activity: how each CLI's Hook events map to phases.
pub fn builtin_activity_adapters() -> Vec<ActivityAdapterSpec> {
    each(|bundle| bundle.activity_adapters)
}

/// Where each CLI keeps its Hook config, and whether PuppyOne manages it.
pub fn builtin_hook_registrations() -> Vec<HookRegistrationSpec> {
    each(|bundle| bundle.hook_registrations)
}

fn install_legacy_session_hooks() {
    // Session journal v1 predated runtime selection: its records ran on Codex.
    // Before ADR-005, `opencode` meant PuppyOne's managed product runtime;
    // user-owned OpenCode sessions carry the distinct `opencode-native` id and
    // never pass through this rename.
    crate::agent::storage::legacy_session_format::register_legacy_runtime_ids(
        codex::spec::CANONICAL_ID,
        &[("opencode", puppyone_agent::spec::CANONICAL_ID)],
    );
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
        install_default_installation_loader(builtin_installation_definitions);
        install_default_local_agent_loader(builtin_local_agents);
        install_default_local_agent_tools(builtin_local_agent_tools);
        install_default_route_loader(builtin_setup_routes);
        install_default_adapter_loader(builtin_activity_adapters);
        install_default_hook_loader(builtin_hook_registrations);
        install_legacy_session_hooks();
        // A host Agent session whose request names no provider runs Pi.
        crate::workspace::hosts::protocol::install_default_agent_launcher(pi::spec::CANONICAL_ID);
    });
}

#[cfg(test)]
#[path = "provider_registry_tests.rs"]
mod unit_tests;
