//! Data-defined ACP products: one entry in the ACP registry's `agent.json`
//! format plus its icon becomes a registered [`ProviderSpec`] and a runtime
//! definition that chats through the generic ACP adapter, with no product code.
//!
//! The entry's fields follow the official ACP registry (`id`, `name`,
//! `version`, `description`, `repository`, `authors`, `icon`,
//! `distribution`; other fields are ignored). PuppyOne chooses its own product
//! ID; the registry's `id` is kept apart in [`ProviderSpec::registry_id`].
//!
//! The built-in entries live in `assets/agents/acp/<id>/` ([`builtin_bundles`]).
//! Installing a registry `binary` (download,
//! digest check, unpack) is a later phase, so a `binary` entry starts only from
//! an install directory the caller names; `npx` and `uvx` entries run through
//! the user's own `npx` / `uvx`.
#[cfg(all(test, unix))]
#[path = "../../../../../../tests/regression/agent/integration/po_providers/runtimes/acp_registry/tests.rs"]
mod integration_tests;
mod runtime_definition;

pub use runtime_definition::{
    builtin_bundles, create_acp_registry_runtime_definition, discover_acp_registry_product,
};

use crate::agent::contract::provider_catalog::{
    ProviderBillingMode, ProviderBrandSpec, ProviderCapabilities, ProviderId, ProviderSpec,
};
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use serde::Deserialize;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// One ACP registry entry (`agent.json`).
#[derive(Clone, Debug, Deserialize)]
pub struct AcpRegistryEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub repository: Option<String>,
    #[serde(default)]
    pub authors: Vec<String>,
    /// The icon file, relative to the entry (`./icon.svg`).
    #[serde(default)]
    pub icon: Option<String>,
    pub distribution: AcpDistribution,
}

/// `distribution`: any of `binary` (per platform), `npx` and `uvx`, plus
/// PuppyOne's `command`: the person's own installation of the agent's CLI,
/// found on `PATH`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct AcpDistribution {
    #[serde(default)]
    pub command: Option<AcpCommand>,
    /// Keyed by platform (`darwin-aarch64`, `linux-x86_64`, `windows-x86_64` …).
    #[serde(default)]
    pub binary: BTreeMap<String, AcpBinaryTarget>,
    #[serde(default)]
    pub npx: Option<AcpPackage>,
    #[serde(default)]
    pub uvx: Option<AcpPackage>,
}

/// One platform's archive and the command inside it.
#[derive(Clone, Debug, Deserialize)]
pub struct AcpBinaryTarget {
    pub archive: String,
    #[serde(default)]
    pub sha256: Option<String>,
    /// The executable's path inside the unpacked archive.
    pub cmd: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

/// The person's own CLI: a program name looked up on `PATH` and the
/// arguments that start its ACP server (`agy acp`).
#[derive(Clone, Debug, Deserialize)]
pub struct AcpCommand {
    pub cmd: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

/// An `npx` (npm) or `uvx` (PyPI) package and the agent's arguments.
#[derive(Clone, Debug, Deserialize)]
pub struct AcpPackage {
    pub package: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

/// The program that starts the agent on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchExecutable {
    /// A runner found on `PATH` (`npx`, `uvx`).
    OnPath(String),
    /// An installed `binary` distribution's command.
    Installed(PathBuf),
    /// The person's own installation of the agent, found on `PATH`.
    UserInstalled(String),
}

/// How to start the agent: `<executable> <runner_args…> <args…>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcpLaunch {
    pub executable: LaunchExecutable,
    /// The runner's own arguments (`-y <package>` for `npx`).
    pub runner_args: Vec<String>,
    /// The agent's arguments from the entry.
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

/// A data-defined ACP product: our product ID, the registry entry and the
/// resolved icon file.
#[derive(Clone, Debug)]
pub struct AcpRegistryProduct {
    pub provider_id: String,
    pub entry: AcpRegistryEntry,
    pub icon_path: Option<PathBuf>,
    /// Where the entry's `binary` distribution was unpacked, once installed.
    pub install_dir: Option<PathBuf>,
}

impl AcpRegistryProduct {
    /// Reads `agent.json` text found in `entry_dir` (its icon path is resolved
    /// there and may not leave it).
    pub fn from_agent_json(
        provider_id: &str,
        agent_json: &str,
        entry_dir: &Path,
    ) -> AgentResult<Self> {
        if !valid_provider_id(provider_id) {
            return Err(AgentError::new(format!(
                "Invalid ACP product ID: {provider_id}"
            )));
        }
        let entry: AcpRegistryEntry = serde_json::from_str(agent_json)
            .map_err(|error| AgentError::new(format!("Invalid ACP registry entry: {error}")))?;
        if entry.id.trim().is_empty() || entry.name.trim().is_empty() {
            return Err(AgentError::new(
                "Invalid ACP registry entry: id and name are required",
            ));
        }
        if let Some(command) = entry.distribution.command.as_ref()
            && !program_name(&command.cmd)
        {
            return Err(AgentError::new(format!(
                "Invalid ACP registry entry: command must be a program name ({})",
                command.cmd
            )));
        }
        let icon_path = match entry.icon.as_deref() {
            Some(icon) => Some(entry_dir.join(relative_inside(icon).ok_or_else(|| {
                AgentError::new(format!(
                    "Invalid ACP registry entry: icon must stay beside agent.json ({icon})"
                ))
            })?)),
            None => None,
        };
        Ok(Self {
            provider_id: provider_id.to_owned(),
            entry,
            icon_path,
            install_dir: None,
        })
    }

    /// Marks the entry's `binary` distribution as unpacked in `dir`.
    pub fn with_install_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.install_dir = Some(dir.into());
        self
    }

    /// The product's registered specification: a chat-only, bring-your-own
    /// product whose icon is the entry's file.
    pub fn provider_spec(&self) -> ProviderSpec {
        let icon = self
            .icon_path
            .as_ref()
            .map(|path| {
                if path.is_absolute() {
                    path.to_string_lossy().into_owned()
                } else {
                    path.components()
                        .filter_map(|c| match c {
                            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        .join("/")
                }
            })
            .unwrap_or_default();
        ProviderSpec {
            id: ProviderId::new(&self.provider_id),
            registry_id: Some(Cow::Owned(self.entry.id.clone())),
            display_name: Cow::Owned(self.entry.name.clone()),
            icon_key: Cow::Owned(self.provider_id.clone()),
            billing: ProviderBillingMode::BringOwn,
            capabilities: ProviderCapabilities {
                chat: true,
                ..Default::default()
            },
            brand: ProviderBrandSpec {
                light_asset: Cow::Owned(icon),
                brand_display_name: Some(Cow::Owned(self.entry.name.clone())),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    /// How the agent starts on `platform_key`: the installed `binary` first,
    /// then the person's own `command`, then `npx`, then `uvx`; `None` when
    /// none of them can run here.
    pub fn launch(&self, platform_key: Option<&str>) -> Option<AcpLaunch> {
        let distribution = &self.entry.distribution;
        let installed = self
            .install_dir
            .as_ref()
            .zip(platform_key.and_then(|key| distribution.binary.get(key)));
        if let Some((dir, target)) = installed
            && let Some(cmd) = relative_inside(&target.cmd)
        {
            return Some(AcpLaunch {
                executable: LaunchExecutable::Installed(dir.join(cmd)),
                runner_args: Vec::new(),
                args: target.args.clone(),
                env: target.env.clone(),
            });
        }
        if let Some(command) = distribution.command.as_ref() {
            return Some(AcpLaunch {
                executable: LaunchExecutable::UserInstalled(command.cmd.clone()),
                runner_args: Vec::new(),
                args: command.args.clone(),
                env: command.env.clone(),
            });
        }
        if let Some(npx) = distribution.npx.as_ref() {
            return Some(AcpLaunch {
                executable: LaunchExecutable::OnPath("npx".into()),
                runner_args: vec!["-y".into(), npx.package.clone()],
                args: npx.args.clone(),
                env: npx.env.clone(),
            });
        }
        distribution.uvx.as_ref().map(|uvx| AcpLaunch {
            executable: LaunchExecutable::OnPath("uvx".into()),
            runner_args: vec![uvx.package.clone()],
            args: uvx.args.clone(),
            env: uvx.env.clone(),
        })
    }
}

/// This computer's registry platform key (`darwin-aarch64` …); musl Linux is
/// not told apart yet.
pub fn current_platform_key() -> Option<String> {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        "linux" => "linux",
        "windows" => "windows",
        _ => return None,
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "aarch64",
        "x86_64" => "x86_64",
        _ => return None,
    };
    Some(format!("{os}-{arch}"))
}

/// The runtime ID rule (`^[a-z][a-z0-9-]{1,39}$`).
fn valid_provider_id(id: &str) -> bool {
    let mut chars = id.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && (2..=40).contains(&id.len())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// A bare program name for a `PATH` lookup: no directories, no spaces.
fn program_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !name.starts_with('.')
}

/// `path` as a relative path that stays inside its base (`./a/b` → `a/b`).
fn relative_inside(path: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for component in Path::new(path).components() {
        match component {
            Component::CurDir => {}
            Component::Normal(part) => out.push(part),
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}
