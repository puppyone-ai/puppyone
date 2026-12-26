//! `local-agent-installation/installation-registry.mjs`: installation
//! discovery consumes a projection, never setup or runtime work.
use super::installation_definition::{InstallationDefinition, define_local_agent_installation};
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use std::sync::{Arc, LazyLock, OnceLock};

/// A validated registry.
pub type InstallationRegistry = Arc<Vec<InstallationDefinition>>;

static INSTALLATION_LOADER: OnceLock<fn() -> Vec<InstallationDefinition>> = OnceLock::new();

/// Installs the composition root's loader for built-in installation definitions.
pub fn install_default_installation_loader(loader: fn() -> Vec<InstallationDefinition>) {
    let _ = INSTALLATION_LOADER.set(loader);
}

/// `createLocalAgentInstallationRegistry(definitions)`.
pub fn create_local_agent_installation_registry(
    definitions: Vec<InstallationDefinition>,
) -> AgentResult<InstallationRegistry> {
    let mut registry: Vec<InstallationDefinition> = Vec::new();
    for definition in definitions {
        let installation = define_local_agent_installation(definition)?;
        if registry.iter().any(|entry| entry.id == installation.id) {
            return Err(AgentError::new(format!(
                "Duplicate Local Agent installation id: {}",
                installation.id
            )));
        }
        registry.push(installation);
    }
    Ok(Arc::new(registry))
}

/// The catalog's installation projection, supplied by the composition root.
pub fn default_installation_definitions() -> Vec<InstallationDefinition> {
    crate::agent::bootstrap::provider_registry::ensure_builtin_providers_registered();
    INSTALLATION_LOADER
        .get()
        .map(|loader| loader())
        .unwrap_or_default()
}

/// `defaultLocalAgentInstallationRegistry`.
pub static DEFAULT_LOCAL_AGENT_INSTALLATION_REGISTRY: LazyLock<InstallationRegistry> =
    LazyLock::new(|| {
        create_local_agent_installation_registry(default_installation_definitions())
            .expect("the product installation definitions are valid")
    });

/// `getLocalAgentInstallationDefinition(agentId, registry)`.
pub fn get_local_agent_installation_definition<'a>(
    agent_id: &str,
    registry: &'a [InstallationDefinition],
) -> Option<&'a InstallationDefinition> {
    registry.iter().find(|definition| definition.id == agent_id)
}
