//! Read persistent machine and user paths directly. A new child would
//! inherit the host's stale PATH and can cause a visible console window.
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::runtime::tasks::CancelSignal;
use crate::agent::tooling::discovery::command_environment::EnvMap;
use crate::agent::tooling::discovery::discovery_io_budget::run_discovery_io;
use crate::platform::environment::windows_registry_string;
use regex::Regex;
use std::sync::LazyLock;

const MACHINE: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
const USER: &str = r"HKCU\Environment";

pub async fn read_windows_command_environment(
    env: &EnvMap,
    signal: Option<&CancelSignal>,
    timeout_ms: u64,
) -> AgentResult<EnvMap> {
    let inherited = env.clone();
    run_discovery_io(
        move || persistent_environment(inherited, windows_registry_string),
        signal,
        Some(timeout_ms),
    )
    .await
}

pub(super) fn persistent_environment(
    mut env: EnvMap,
    read: impl Fn(&str, &str) -> Option<String>,
) -> AgentResult<EnvMap> {
    static VARIABLE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"%([^%]{1,255})%").expect("environment reference"));
    let invalid = || AgentError::new("Windows PATH unavailable.");
    let path = [read(MACHINE, "Path"), read(USER, "Path")]
        .into_iter()
        .flatten()
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>()
        .join(";");
    if path.is_empty() {
        return Err(invalid());
    }
    // A recently installed tool can add both a variable and a PATH entry
    // using it. Read only referenced values, never enumerate user secrets.
    let mut expanded = String::new();
    let mut offset = 0;
    for (index, captures) in VARIABLE.captures_iter(&path).enumerate() {
        if index >= 64 || expanded.len() > 128 * 1024 {
            return Err(invalid());
        }
        let matched = captures.get(0).expect("whole match");
        let name = &captures[1];
        expanded.push_str(&path[offset..matched.start()]);
        let variable = read(USER, name).or_else(|| read(MACHINE, name));
        let value = variable.as_deref().or_else(|| {
            env.iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.as_str())
        });
        expanded.push_str(value.unwrap_or(matched.as_str()));
        offset = matched.end();
    }
    expanded.push_str(&path[offset..]);
    if expanded.encode_utf16().count() > 32_767 {
        return Err(invalid());
    }
    env.insert("PATH".into(), expanded);
    if let Some(extensions) = read(USER, "PATHEXT").or_else(|| read(MACHINE, "PATHEXT")) {
        env.insert("PATHEXT".into(), extensions);
    }
    Ok(env)
}

#[cfg(test)]
#[path = "../../../../../../../tests/regression/agent/unit/po_agent/tooling/discovery/windows/command_environment.rs"]
mod unit_tests;
