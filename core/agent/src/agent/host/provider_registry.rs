//! The installed Agent products, and every per-layer list derived from them.
//!
//! The engine names no product. The products crate (`po-providers`) hands
//! its bundles over once with [`install_builtin_providers`]; every per-layer
//! list below is derived from them and handed to the product-free layers
//! (`provider_catalog`, installation discovery, `platform::local_agent_setup`,
//! `platform::agent_activity`, the runtime registry). Until the products are
//! installed every list is empty and [`ensure_builtin_providers_registered`]
//! registers nothing (and can still register later).
use crate::agent::contract::provider_catalog::{
    ProviderSpec, install_default_provider_loader, register_providers,
};
use crate::agent::runtime::provider_bundle::ProviderBundle;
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
use std::sync::{Once, OnceLock};

/// What the products crate installs.
#[derive(Clone, Copy)]
pub struct BuiltinProviders {
    /// Every built-in product, in catalog order.
    pub bundles: fn() -> Vec<ProviderBundle>,
    /// The runtime a session runs when it names none.
    pub default_runtime_id: &'static str,
    /// The products' hooks into product-free layers that predate bundles
    /// (legacy session records, the host's default launcher).
    pub legacy_hooks: fn(),
}

static INSTALLED: OnceLock<BuiltinProviders> = OnceLock::new();

/// Installs the built-in products (the first installation wins) and
/// registers them.
pub fn install_builtin_providers(providers: BuiltinProviders) {
    let _ = INSTALLED.set(providers);
    crate::agent::contract::runtime::register_default_runtime_ensure(
        ensure_builtin_providers_registered,
    );
    crate::agent::contract::local_installation::register_default_local_agents_ensure(
        ensure_builtin_providers_registered,
    );
    ensure_builtin_providers_registered();
}

/// Every built-in product, in catalog order (none until installed).
pub fn builtin_bundles() -> Vec<ProviderBundle> {
    INSTALLED
        .get()
        .map(|providers| (providers.bundles)())
        .unwrap_or_default()
}

/// The runtime a session runs when it names none (none until installed).
pub fn default_runtime_id() -> Option<&'static str> {
    INSTALLED.get().map(|providers| providers.default_runtime_id)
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

/// Ensures the installed providers' specs and legacy hooks are registered
/// exactly once (nothing happens before they are installed).
pub fn ensure_builtin_providers_registered() {
    static INIT: Once = Once::new();
    let Some(providers) = INSTALLED.get().copied() else {
        return;
    };
    INIT.call_once(|| {
        install_default_provider_loader(builtin_provider_specs);
        register_providers(builtin_provider_specs());
        install_default_installation_loader(builtin_installation_definitions);
        install_default_local_agent_loader(builtin_local_agents);
        install_default_local_agent_tools(builtin_local_agent_tools);
        install_default_route_loader(builtin_setup_routes);
        install_default_adapter_loader(builtin_activity_adapters);
        install_default_hook_loader(builtin_hook_registrations);
        (providers.legacy_hooks)();
    });
}
