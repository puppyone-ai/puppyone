//! Builds the runtime registry
//! from Provider bundles. It names no product: each bundle builds its own
//! runtimes from the shared [`RuntimeBuildContext`].
use crate::agent::domain::agent_error::AgentResult;
use crate::agent::runtime::model_connection_port::ModelConnectionPort;
use crate::agent::protocols::acp::acp_runtime_adapter::Logger;
use crate::agent::protocols::acp::acp_standby::AcpStandbyPool;
use crate::agent::runtime::agent_runtime_registry::{AgentRuntimeRegistry, RuntimeDiscovery};
use crate::agent::runtime::provider_bundle::{ProviderBundle, RuntimeBuildContext};
use crate::agent::tooling::discovery::command_environment::CachedCommandEnvironment;
use crate::agent::tooling::discovery::executable_discovery_port::DiscoveryPortOptions;
use crate::agent::tooling::installation::installation_service::InstallationService;
use std::collections::HashMap;
use std::rc::Rc;

/// Options for building the Agent runtime registry.
#[derive(Clone, Default)]
pub struct RuntimeRegistryOptions {
    pub logger: Option<Logger>,
    pub app_version: Option<String>,
    pub app_path: Option<String>,
    pub user_data_path: Option<String>,
    pub executable_path: Option<String>,
    /// Shared single-flight login-shell environment cache across external CLIs
    /// (ADR-024); invalidated on explicit `discover(true, ..)`.
    pub command_environment: Option<CachedCommandEnvironment>,
    /// Discoveries to use instead of a product's own, by runtime id.
    pub discoveries: HashMap<String, Rc<dyn RuntimeDiscovery>>,
    pub model_connection_port: Option<Rc<dyn ModelConnectionPort>>,
    /// The Built-in Agent's kernel launcher (the native kernel).
    pub kernel_spawner: Option<crate::agent::transports::jsonl_rpc_connection::Spawner>,
}

impl RuntimeRegistryOptions {
    /// Uses `discovery` for the runtime `runtime_id`.
    pub fn with_discovery(mut self, runtime_id: &str, discovery: Rc<dyn RuntimeDiscovery>) -> Self {
        self.discoveries.insert(runtime_id.to_string(), discovery);
        self
    }
}

/// Build a registry from the installed built-in
/// products.
pub fn create_default_registry(
    options: RuntimeRegistryOptions,
) -> AgentResult<AgentRuntimeRegistry> {
    crate::agent::bootstrap::provider_registry::ensure_builtin_providers_registered();
    create_registry(
        crate::agent::bootstrap::provider_registry::builtin_bundles(),
        options,
    )
}

/// The runtime registry for `bundles`, in their order.
pub fn create_registry(
    bundles: Vec<ProviderBundle>,
    options: RuntimeRegistryOptions,
) -> AgentResult<AgentRuntimeRegistry> {
    let env_cache = options
        .command_environment
        .clone()
        .unwrap_or_else(|| CachedCommandEnvironment::new(None, None, None));
    let acp_standby = AcpStandbyPool::new();
    let context = RuntimeBuildContext {
        app_version: options.app_version.clone(),
        app_path: options.app_path.clone(),
        user_data_path: options.user_data_path.clone(),
        executable_path: options.executable_path.clone(),
        logger: options.logger.clone(),
        read_environment: env_cache.as_read_environment(),
        acp_standby: acp_standby.clone(),
        model_connection_port: options.model_connection_port.clone(),
        kernel_spawner: options.kernel_spawner.clone(),
        discoveries: options.discoveries.clone(),
    };
    let mut definitions = Vec::new();
    let mut refreshes = Vec::new();
    for build in bundles.iter().filter_map(|bundle| bundle.runtimes.as_ref()) {
        let runtimes = build(&context);
        definitions.extend(runtimes.definitions);
        refreshes.extend(runtimes.on_refresh);
    }
    let default_runtime_id = crate::agent::bootstrap::provider_registry::default_runtime_id();
    let registry = AgentRuntimeRegistry::new(definitions, default_runtime_id, None)?;
    let installations = InstallationService::with_port(
        DiscoveryPortOptions {
            read_environment: Some(env_cache.as_read_environment()),
            ..Default::default()
        },
        None,
    );
    registry.set_installations(installations);
    registry.set_on_refresh(Rc::new(move || {
        env_cache.invalidate();
        for refresh in &refreshes {
            refresh();
        }
        acp_standby.evict_all();
    }));
    Ok(registry)
}

#[cfg(test)]
#[path = "../../../../../tests/regression/agent/unit/po_agent/bootstrap/registry_factory_tests.rs"]
mod unit_tests;
