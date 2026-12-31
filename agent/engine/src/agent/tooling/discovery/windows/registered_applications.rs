//! `platform/windows/registered-applications.mjs`: resolve Windows desktop
//! applications from OS-owned registration instead of install-directory
//! guesses.
use crate::agent::tooling::discovery::command_environment::EnvMap;
use crate::agent::runtime::tasks::CancelSignal;
use crate::agent::tooling::discovery::discovery_io_budget::run_discovery_io;
use crate::platform::environment::windows_registry_string;
use crate::platform::paths::flavor::{win32_basename, win32_is_absolute};
use crate::text;
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

/// `windowsRegisteredApplicationLimits`.
pub mod limits {
    pub const MAX_APPLICATION_NAMES: usize = 8;
    pub const REGISTRY_QUERY_TIMEOUT_MS: u64 = 1_500;
}

static APPLICATION_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9 ._-]+\.exe$").expect("application name pattern"));
static QUOTED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)^"([^"]+\.exe)"(?:\s|$)"#).expect("quoted pattern"));
static UNQUOTED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(.+?\.exe)(?:\s|$)").expect("unquoted pattern"));
static VARIABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"%([^%]+)%").expect("variable pattern"));

/// One registered application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegisteredApplication {
    pub application_name: String,
    pub executable_path: String,
    pub source: String,
}

/// `createWindowsRegisteredApplicationLocator({ nodePlatform, environment }).find`.
pub async fn find_registered_applications(
    node_platform: &str,
    environment: &EnvMap,
    application_names: &[String],
    signal: Option<&CancelSignal>,
) -> crate::agent::domain::agent_error::AgentResult<Vec<RegisteredApplication>> {
    if node_platform != "win32" {
        return Ok(Vec::new());
    }
    let names = normalize_application_names(application_names);
    let mut observations = Vec::new();
    let mut seen = HashSet::new();
    for application_name in names {
        if let Some(signal) = signal {
            signal.check()?;
        }
        let keys = registration_keys(&application_name);
        let values = run_discovery_io(
            move || Ok(keys.map(|key| windows_registry_string(&key, ""))),
            signal,
            Some(limits::REGISTRY_QUERY_TIMEOUT_MS),
        )
        .await?;
        if let Some(signal) = signal {
            signal.check()?;
        }
        for value in values {
            let Some(executable_path) = registered_executable_path(value.as_deref(), environment)
            else {
                continue;
            };
            if win32_basename(&executable_path).to_lowercase() != application_name.to_lowercase() {
                continue;
            }
            if !seen.insert(executable_path.to_lowercase()) {
                continue;
            }
            observations.push(RegisteredApplication {
                application_name: application_name.clone(),
                executable_path,
                source: "windows-application-registration".into(),
            });
        }
    }
    Ok(observations)
}

fn registration_keys(application_name: &str) -> [String; 4] {
    [
        format!("HKCU\\Software\\Classes\\Applications\\{application_name}\\shell\\open\\command"),
        format!("HKLM\\Software\\Classes\\Applications\\{application_name}\\shell\\open\\command"),
        format!(
            "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{application_name}"
        ),
        format!(
            "HKLM\\Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{application_name}"
        ),
    ]
}

/// `registeredExecutablePath(value, environment)`.
pub fn registered_executable_path(value: Option<&str>, environment: &EnvMap) -> Option<String> {
    let value = value.filter(|v| !v.contains(['\r', '\n', '\0']))?;
    let expanded = expand_windows_environment(value.trim(), environment);
    let executable_path = QUOTED
        .captures(&expanded)
        .or_else(|| UNQUOTED.captures(&expanded))
        .and_then(|captures| captures.get(1))
        .map(|m| m.as_str().trim().to_string())
        .unwrap_or_default();
    (text::len16(&executable_path) <= 4_096 && win32_is_absolute(&executable_path))
        .then_some(executable_path)
}

fn expand_windows_environment(value: &str, environment: &EnvMap) -> String {
    VARIABLE
        .replace_all(value, |captures: &regex::Captures<'_>| {
            let name = captures[1].to_lowercase();
            environment
                .iter()
                .rev()
                .find(|(key, _)| key.to_lowercase() == name)
                .map(|(_, entry)| entry.clone())
                .filter(|entry| !entry.is_empty())
                .unwrap_or_else(|| captures[0].to_string())
        })
        .into_owned()
}

fn normalize_application_names(values: &[String]) -> Vec<String> {
    values
        .iter()
        .take(limits::MAX_APPLICATION_NAMES)
        .filter(|value| APPLICATION_NAME.is_match(value) && value.len() <= 120)
        .cloned()
        .collect()
}

#[cfg(test)]
#[path = "../../../../../../../tests/regression/agent/unit/po_agent/tooling/discovery/windows/registered_applications.rs"]
mod unit_tests;
