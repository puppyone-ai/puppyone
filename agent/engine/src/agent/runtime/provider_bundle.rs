//! One Agent product, whole: everything the product-free layers need from
//! it, in one value. A product folder exports `bundle()`; the registry is a
//! list of bundles; every per-layer list (the catalog, installation
//! discovery, the chat inventory, terminal tools, setup routes, Hook
//! activity and registration, runtime definitions) is derived from it.
//! Adding a product is its folder plus one line in the registry.
use crate::agent::contract::provider_catalog::ProviderSpec;
use crate::agent::runtime::model_connection_port::ModelConnectionPort;
use crate::agent::protocols::acp::acp_runtime_adapter::Logger;
use crate::agent::protocols::acp::acp_standby::AcpStandbyPool;
use crate::agent::runtime::agent_runtime_registry::{RuntimeDefinition, RuntimeDiscovery};
use crate::agent::tooling::connections::legacy_local_agent_inventory::LocalAgent;
use crate::agent::tooling::connections::tools::local_agent_tool_registry::LocalAgentToolDescriptor;
use crate::agent::tooling::discovery::executable_discovery_port::ReadEnvironment;
use crate::agent::tooling::installation::installation_definition::InstallationDefinition;
use crate::agent::transports::jsonl_rpc_connection::Spawner;
use crate::platform::agent_activity::adapters::ActivityAdapterSpec;
use crate::platform::agent_activity::registration::HookRegistrationSpec;
use crate::platform::local_agent_setup::Route;
use serde_json::Value;
use std::collections::HashMap;
use std::rc::Rc;

/// Builds a product's runtimes for one Server.
pub type RuntimeBuilder = Rc<dyn Fn(&RuntimeBuildContext) -> ProviderRuntimes>;

/// One Agent product.
#[derive(Clone)]
pub struct ProviderBundle {
    /// Its catalog entry (identity, brand, capabilities, cloud CLI facts).
    pub spec: ProviderSpec,
    /// Where its CLI is found on this computer.
    pub installations: Vec<InstallationDefinition>,
    /// Its entries in the local chat inventory.
    pub local_agents: Vec<LocalAgent>,
    /// Its terminal-launched tools and their readiness probes.
    pub local_tools: Vec<LocalAgentToolDescriptor>,
    /// Its official setup guides and reviewed install recipes.
    pub setup_routes: Vec<Route>,
    /// How its CLI's Hook events map to activity phases.
    pub activity_adapters: Vec<ActivityAdapterSpec>,
    /// Where its CLI keeps Hook config.
    pub hook_registrations: Vec<HookRegistrationSpec>,
    /// Its chat runtimes; `None` for a product the catalog only describes
    /// (a CLI offered on cloud computers only).
    pub runtimes: Option<RuntimeBuilder>,
}

impl ProviderBundle {
    /// A bundle with only its catalog entry; fill in the rest.
    pub fn new(spec: ProviderSpec) -> Self {
        Self {
            spec,
            installations: Vec::new(),
            local_agents: Vec::new(),
            local_tools: Vec::new(),
            setup_routes: Vec::new(),
            activity_adapters: Vec::new(),
            hook_registrations: Vec::new(),
            runtimes: None,
        }
    }
}

/// What a product's runtime builder returns.
#[derive(Default)]
pub struct ProviderRuntimes {
    pub definitions: Vec<RuntimeDefinition>,
    /// Drops the product's warm processes and caches when the person asks
    /// the Server to look again.
    pub on_refresh: Option<Rc<dyn Fn()>>,
}

impl ProviderRuntimes {
    pub fn of(definitions: Vec<RuntimeDefinition>) -> Self {
        Self {
            definitions,
            on_refresh: None,
        }
    }
}

/// What the Server hands every product's runtime builder.
#[derive(Clone)]
pub struct RuntimeBuildContext {
    pub app_version: Option<String>,
    pub app_path: Option<String>,
    pub user_data_path: Option<String>,
    pub executable_path: Option<String>,
    pub logger: Option<Logger>,
    /// The shared, single-flight login-shell environment (ADR-024).
    pub read_environment: ReadEnvironment,
    /// Warm ACP processes, shared by every ACP product.
    pub acp_standby: AcpStandbyPool,
    /// The model-connection authority (the model gateway).
    pub model_connection_port: Option<Rc<dyn ModelConnectionPort>>,
    /// Launches the Server's own Agent kernel.
    pub kernel_spawner: Option<Spawner>,
    /// Discoveries the Server supplies instead of a product's own, by
    /// runtime id.
    pub discoveries: HashMap<String, Rc<dyn RuntimeDiscovery>>,
}

impl RuntimeBuildContext {
    /// The discovery for the runtime `manifest` describes: the Server's
    /// override, else the product's own.
    pub fn discovery(
        &self,
        manifest: &Value,
        own: impl FnOnce() -> Rc<dyn RuntimeDiscovery>,
    ) -> Rc<dyn RuntimeDiscovery> {
        manifest
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| self.discoveries.get(id).cloned())
            .unwrap_or_else(own)
    }

    /// The Server's override for `manifest`'s runtime, if any.
    pub fn discovery_override(&self, manifest: &Value) -> Option<Rc<dyn RuntimeDiscovery>> {
        manifest
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| self.discoveries.get(id).cloned())
    }

    /// `app_version` as the definitions take it.
    pub fn app_version(&self) -> Option<&str> {
        self.app_version.as_deref()
    }
}
