//! `runtimes/puppyone-agent/puppyone-agent-environment.mjs`: the narrow
//! environment the product-owned worker inherits.
use super::puppyone_agent_public_identity::BUILT_IN_AGENT_DISPLAY_NAME;
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::tooling::discovery::command_environment::EnvMap;
use crate::platform::paths;

pub use crate::agent::security::sandbox_environment::{
    EXACT_ENVIRONMENT_KEYS, PUPPYONE_PROVIDER_ENVIRONMENT_KEYS,
};

/// `buildPuppyOneAgentEnvironment(baseEnv, { profilePath, platform })`.
pub fn build_puppyone_agent_environment(
    base: &EnvMap,
    profile_path: &str,
    platform: &str,
) -> AgentResult<EnvMap> {
    if !paths::is_absolute(profile_path) {
        return Err(AgentError::new(format!(
            "{BUILT_IN_AGENT_DISPLAY_NAME} requires an absolute managed profile path."
        ))
        .with_name("TypeError"));
    }
    let mut environment: EnvMap = base
        .iter()
        .filter(|(key, _)| {
            EXACT_ENVIRONMENT_KEYS.contains(&key.as_str())
                || key.starts_with("LC_")
                || PUPPYONE_PROVIDER_ENVIRONMENT_KEYS.contains(&key.as_str())
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let home = paths::absolute(profile_path);
    environment.insert("TERM".into(), "dumb".into());
    environment.insert("PUPPYONE_AGENT".into(), "1".into());
    environment.insert(
        "PUPPYONE_AGENT_HOME".into(),
        home.to_string_lossy().into_owned(),
    );
    environment.insert(
        "PI_CODING_AGENT_DIR".into(),
        paths::resolve(&home, "pi").to_string_lossy().into_owned(),
    );
    environment.insert(
        "PI_CODING_AGENT_SESSION_DIR".into(),
        paths::resolve(&home, "sessions")
            .to_string_lossy()
            .into_owned(),
    );
    environment.insert("ELECTRON_RUN_AS_NODE".into(), "1".into());
    if platform == "win32" {
        environment.insert(
            "PATHEXT".into(),
            base.get("PATHEXT")
                .cloned()
                .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into()),
        );
    }
    Ok(environment)
}

/// `stripPuppyOneProviderCredentials(environment)`: provider credentials
/// reach the model runtime, never model-callable shell subprocesses.
pub fn strip_puppyone_provider_credentials(environment: &EnvMap) -> EnvMap {
    environment
        .iter()
        .filter(|(key, _)| !PUPPYONE_PROVIDER_ENVIRONMENT_KEYS.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}
