//! `connections/tools/local-agent-tool-registry.mjs`: validated local
//! Agent tool descriptors over the installation definitions.
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::tooling::discovery::command_environment::EnvMap;
use crate::agent::tooling::installation::executable_resolver::ResolvedCandidate;
#[cfg(any(test, feature = "test-support"))]
use crate::agent::tooling::installation::installation_definition::NameSpec;
use crate::agent::tooling::installation::installation_registry::{
    DEFAULT_LOCAL_AGENT_INSTALLATION_REGISTRY, get_local_agent_installation_definition,
};
use crate::agent::runtime::tasks::CancelSignal;
use futures_util::future::LocalBoxFuture;
use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::LazyLock;

static TOOL_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9._-]{0,79}$").expect("pattern"));

/// `probe({ candidate, appVersion, workspaceRoot, env, signal })`.
pub struct LocalToolProbeRequest {
    pub candidate: Option<ResolvedCandidate>,
    pub app_version: String,
    pub workspace_root: Option<String>,
    pub env: EnvMap,
    pub signal: CancelSignal,
}

/// A tool's probe: its evidence for `deriveLocalConnection`.
pub type LocalToolProbe =
    Rc<dyn Fn(LocalToolProbeRequest) -> LocalBoxFuture<'static, AgentResult<Value>>>;

/// A local Agent tool descriptor.
#[derive(Clone)]
pub struct LocalAgentToolDescriptor {
    pub id: String,
    pub installation_id: Option<String>,
    pub display_name: String,
    /// A custom installation's executable names (no installation definition).
    pub executable_names: Option<Vec<String>>,
    pub probe: Option<LocalToolProbe>,
    pub unavailable_message: String,
}

/// A registered tool.
#[derive(Clone)]
pub struct LocalAgentTool {
    pub id: String,
    pub installation_id: String,
    pub display_name: String,
    /// The executables a test candidate is invoked as.
    #[cfg(any(test, feature = "test-support"))]
    pub executable_names: Vec<String>,
    pub probe: LocalToolProbe,
    pub unavailable_message: String,
}

static DEFAULT_TOOLS: std::sync::OnceLock<fn() -> Vec<LocalAgentToolDescriptor>> =
    std::sync::OnceLock::new();
/// Installs the composition root's tool list (each product declares its own).
pub fn install_default_local_agent_tools(loader: fn() -> Vec<LocalAgentToolDescriptor>) {
    let _ = DEFAULT_TOOLS.set(loader);
}
/// `DEFAULT_LOCAL_AGENT_TOOLS`.
pub fn local_agent_tool_registry_defaults() -> Vec<LocalAgentToolDescriptor> {
    crate::agent::bootstrap::provider_registry::ensure_builtin_providers_registered();
    DEFAULT_TOOLS.get().map(|load| load()).unwrap_or_default()
}

#[cfg(any(test, feature = "test-support"))]
fn name_of(spec: &NameSpec) -> String {
    let NameSpec::Text(name) = spec;
    name.clone()
}

/// `createLocalAgentToolRegistry(descriptors)`.
pub fn create_local_agent_tool_registry(
    descriptors: Option<Vec<LocalAgentToolDescriptor>>,
) -> AgentResult<Vec<LocalAgentTool>> {
    let descriptors = descriptors.unwrap_or_else(local_agent_tool_registry_defaults);
    let mut seen = HashSet::new();
    descriptors
        .into_iter()
        .map(|descriptor| {
            let probe = validate_descriptor(&descriptor)?;
            if !seen.insert(descriptor.id.clone()) {
                return Err(AgentError::new(format!(
                    "Duplicate local Agent tool descriptor: {}",
                    descriptor.id
                )));
            }
            let installation_id = descriptor
                .installation_id
                .clone()
                .unwrap_or_else(|| descriptor.id.clone());
            let definition = get_local_agent_installation_definition(
                &installation_id,
                &DEFAULT_LOCAL_AGENT_INSTALLATION_REGISTRY,
            );
            // A tool without an installation definition names its executables.
            if definition.is_none()
                && descriptor
                    .executable_names
                    .as_ref()
                    .is_none_or(Vec::is_empty)
            {
                return Err(AgentError::new(format!(
                    "Unknown Local Agent installation definition: {installation_id}"
                )));
            }
            Ok(LocalAgentTool {
                #[cfg(any(test, feature = "test-support"))]
                executable_names: match definition {
                    Some(definition) => definition.executable_names.iter().map(name_of).collect(),
                    None => descriptor.executable_names.clone().unwrap_or_default(),
                },
                id: descriptor.id,
                installation_id,
                display_name: descriptor.display_name,
                probe,
                unavailable_message: descriptor.unavailable_message,
            })
        })
        .collect()
}

fn validate_descriptor(descriptor: &LocalAgentToolDescriptor) -> AgentResult<LocalToolProbe> {
    let type_error = |message: String| AgentError::new(message).with_name("TypeError");
    if !TOOL_ID.is_match(&descriptor.id) {
        return Err(type_error(
            "Local Agent tool descriptor id is invalid.".into(),
        ));
    }
    if descriptor.display_name.trim().is_empty() {
        return Err(type_error(format!(
            "Local Agent tool {} requires a display name.",
            descriptor.id
        )));
    }
    let Some(probe) = descriptor.probe.clone() else {
        return Err(type_error(format!(
            "Local Agent tool {} requires a probe.",
            descriptor.id
        )));
    };
    if descriptor.unavailable_message.trim().is_empty() {
        return Err(type_error(format!(
            "Local Agent tool {} requires an unavailable-state message.",
            descriptor.id
        )));
    }
    Ok(probe)
}
