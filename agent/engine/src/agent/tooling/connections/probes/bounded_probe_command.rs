//! `connections/probes/bounded-probe-command.mjs`: a minimal probe
//! environment that never forwards credential-shaped variables.
use crate::agent::domain::agent_error::AgentResult;
use crate::agent::tooling::discovery::command_environment::EnvMap;
use crate::agent::transports::bounded_process_probe::{
    ProbeOptions, ProbeResult, node_platform, run_bounded_process_probe,
};
use crate::text;

const ENVIRONMENT_ALLOWLIST: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "PATH",
    "TMPDIR",
    "TMP",
    "TEMP",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
];

const WINDOWS_ENVIRONMENT_ALLOWLIST: &[&str] = &[
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ComSpec",
    "PATHEXT",
];

/// `createProbeEnvironment(baseEnv)`.
pub fn create_probe_environment(base: &EnvMap) -> EnvMap {
    create_probe_environment_for_platform(base, node_platform())
}

pub fn create_probe_environment_for_platform(base: &EnvMap, platform: &str) -> EnvMap {
    let windows = platform == "win32";
    let mut environment: EnvMap = ENVIRONMENT_ALLOWLIST
        .iter()
        .chain(WINDOWS_ENVIRONMENT_ALLOWLIST.iter().filter(|_| windows))
        .filter_map(|key| {
            base.get(*key)
                .or_else(|| {
                    // Windows name matching is case-insensitive. Emit one spelling
                    // per key even when a snapshot contains both Path and PATH.
                    if !windows {
                        return None;
                    }
                    base.iter()
                        .find(|(name, _)| name.eq_ignore_ascii_case(key))
                        .map(|(_, value)| value)
                })
                .filter(|value| text::len16(value) <= 8_192 && !value.contains('\0'))
                .map(|value| (key.to_string(), value.clone()))
        })
        .collect();
    environment.insert("TERM".into(), "dumb".into());
    environment.insert("NO_COLOR".into(), "1".into());
    environment.insert("PUPPYONE_AGENT_PROBE".into(), "1".into());
    environment
}

/// Limit both inherited and explicitly supplied connection probe environments.
pub async fn run_bounded_probe_command(
    executable_path: &str,
    args: &[String],
    mut options: ProbeOptions,
) -> AgentResult<ProbeResult> {
    let base = options
        .env
        .take()
        .unwrap_or_else(|| std::env::vars().collect());
    options.env = Some(create_probe_environment_for_platform(
        &base,
        &options.platform,
    ));
    run_bounded_process_probe(executable_path, args, options).await
}

#[cfg(test)]
#[path = "../../../../../../../tests/regression/agent/unit/po_agent/tooling/connections/bounded_probe_command.rs"]
mod unit_tests;
