//! Composition root for Agent Provider specifications.
//!
//! The one place that lists every built-in Agent product. Each product keeps
//! its own spec, install definition, setup route and Hook tables in
//! `src/agent/runtimes/<product>/`; this file collects them and hands them to
//! the product-free layers below (`provider_catalog`, installation discovery,
//! `platform::local_agent_setup`, `platform::agent_activity`).
use crate::agent::contract::provider_catalog::{
    ProviderSpec, install_default_provider_loader, register_providers,
};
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

/// Local installation discovery, in the catalog's order.
pub fn builtin_installation_definitions() -> Vec<InstallationDefinition> {
    vec![
        codex::installation::codex_installation_definition(),
        claude::installation::claude_installation_definition(),
        cursor::installation::cursor_installation_definition(),
        opencode_native::installation::opencode_installation_definition(),
        pi::installation::pi_installation_definition(),
        workbuddy::installation::work_buddy_china_installation_definition(),
        workbuddy::installation::work_buddy_international_installation_definition(),
        hermes::installation::hermes_installation_definition(),
    ]
}

/// The local chat inventory: where each product's CLI is found.
pub fn builtin_local_agents() -> Vec<LocalAgent> {
    vec![
        claude::installation::LOCAL_AGENT,
        codex::installation::LOCAL_AGENT,
        cursor::installation::LOCAL_AGENT,
        hermes::installation::LOCAL_AGENT,
        opencode_native::installation::LOCAL_AGENT,
        pi::installation::LOCAL_AGENT,
        workbuddy::installation::CHINA_LOCAL_AGENT,
        workbuddy::installation::INTERNATIONAL_LOCAL_AGENT,
    ]
}

/// Terminal-launched local tools and their readiness probes.
pub fn builtin_local_agent_tools() -> Vec<LocalAgentToolDescriptor> {
    vec![
        codex::codex_tool::codex_local_tool(),
        claude::claude_tool::claude_local_tool(),
        cursor::cursor_tool::cursor_local_tool(),
        opencode_native::opencode_tool::opencode_local_tool(),
    ]
}

/// Official setup guides and reviewed install recipes.
pub fn builtin_setup_routes() -> Vec<Route> {
    vec![
        claude::setup::ROUTE,
        codex::setup::ROUTE,
        cursor::setup::ROUTE,
        hermes::setup::ROUTE,
        opencode_native::setup::ROUTE,
        pi::setup::ROUTE,
        workbuddy::setup::CHINA_ROUTE,
        workbuddy::setup::INTERNATIONAL_ROUTE,
    ]
}

/// Terminal activity: how each CLI's Hook events map to phases.
pub fn builtin_activity_adapters() -> Vec<ActivityAdapterSpec> {
    vec![
        codex::hooks::ACTIVITY,
        claude::hooks::ACTIVITY,
        cursor::hooks::ACTIVITY,
        opencode_native::hooks::ACTIVITY,
        pi::hooks::ACTIVITY,
        hermes::hooks::ACTIVITY,
    ]
}

/// Where each CLI keeps its Hook config, and whether PuppyOne manages it.
pub fn builtin_hook_registrations() -> Vec<HookRegistrationSpec> {
    vec![
        codex::hooks::REGISTRATION,
        claude::hooks::REGISTRATION,
        cursor::hooks::REGISTRATION,
        opencode_native::hooks::REGISTRATION,
        pi::hooks::REGISTRATION,
        hermes::hooks::REGISTRATION,
    ]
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
