//! Where one Cloud CLI stands on one cloud computer, as the person sees it.
//!
//! A single pure projection of [`ProjectPersonalAgent`] read by both the
//! session menu (setup card vs model list) and the one status row under the
//! composer, so the two can never tell different stories.
//!
//! Waking the computer, installing the CLI and probing it are our work and
//! collapse into [`CloudCliReadiness::Preparing`]; signing in is the only step
//! the person takes.

use super::state::{PersonalVmState, ProjectPersonalAgent};
use crate::workspace::cloud::agent_compute_api::{
    CliAgentId, CloudCliAuthMethod, DiscoveredCloudCliAgent,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloudCliReadiness {
    /// Signed in with models listed: nothing to show.
    Ready,
    /// Signed in, but the CLI listed no models.
    NoModels,
    /// Our part is running (waking, installing, probing), or nothing is known
    /// yet about this CLI on this computer.
    Preparing,
    /// Known to need a sign-in that has not started.
    NeedsSignIn {
        expired: bool,
    },
    /// Sign-in started. `code` is the one-time device code when the CLI uses
    /// one; `url` is the page the person finishes it on, once known.
    SigningIn {
        code: Option<String>,
        url: Option<String>,
    },
    /// The CLI could not say whether it is signed in.
    CheckingSignIn,
    SigningOut,
    /// Waking, installing, probing or signing in failed.
    Failed {
        message: String,
    },
    /// This computer's catalog does not offer the CLI (an older server).
    NotOffered,
}

impl CloudCliReadiness {
    /// The session menu offers the sign-in card instead of models.
    pub fn offers_sign_in(&self) -> bool {
        matches!(
            self,
            Self::NeedsSignIn { .. } | Self::SigningIn { .. } | Self::Failed { .. }
        )
    }
}

/// Where `cli` stands on the computer `project` describes.
pub fn cloud_cli_readiness(project: &ProjectPersonalAgent, cli: CliAgentId) -> CloudCliReadiness {
    let discovered = project.discovered_cli(cli);
    if project.logging_out == Some(cli) {
        return CloudCliReadiness::SigningOut;
    }
    if let Some(agent) = discovered.filter(|a| a.is_logged_in()) {
        if !agent.models.is_empty() {
            return CloudCliReadiness::Ready;
        }
        if project.is_busy_loading() {
            return CloudCliReadiness::Preparing;
        }
        return CloudCliReadiness::NoModels;
    }
    if let Some(active) = project.auth_in_flight.as_ref().filter(|a| a.cli == cli) {
        return CloudCliReadiness::SigningIn {
            code: active
                .user_code
                .as_deref()
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .map(str::to_owned),
            url: active
                .auth_url
                .as_deref()
                .map(str::trim)
                .filter(|u| !u.is_empty())
                .map(str::to_owned),
        };
    }
    if project.installing == Some(cli) || project.is_busy_loading() {
        return CloudCliReadiness::Preparing;
    }
    if let Some(message) = project
        .last_error
        .as_deref()
        .or(match &project.vm_state {
            PersonalVmState::Error(message) => Some(message.as_str()),
            _ => None,
        })
        .map(str::trim)
        .filter(|m| !m.is_empty())
    {
        return CloudCliReadiness::Failed {
            message: message.to_owned(),
        };
    }
    match discovered {
        // Installing is part of signing in: the sign-in button installs first.
        Some(agent) if !agent.installed && agent.installable => {
            CloudCliReadiness::NeedsSignIn { expired: false }
        }
        Some(agent) if !agent.installed => CloudCliReadiness::NotOffered,
        Some(agent) if agent.is_auth_unknown() => CloudCliReadiness::CheckingSignIn,
        Some(agent) => CloudCliReadiness::NeedsSignIn {
            expired: agent.is_expired(),
        },
        None if project.discovered => CloudCliReadiness::NotOffered,
        None => CloudCliReadiness::Preparing,
    }
}

/// The account the person signs in with (`登录 ChatGPT`), read from [`provider_catalog`].
pub fn cli_account_name(cli: CliAgentId) -> String {
    crate::agent::host::provider_registry::ensure_builtin_providers_registered();
    crate::agent::contract::provider_catalog::lookup_provider(cli.as_str())
        .and_then(|spec| spec.cloud.map(|c| c.account_name.into_owned()))
        .unwrap_or_else(|| cli.as_str().to_owned())
}

/// The subscription a turn is billed to (`用你的 ChatGPT 订阅`), read from [`provider_catalog`].
pub fn cli_plan_name(cli: CliAgentId) -> String {
    crate::agent::host::provider_registry::ensure_builtin_providers_registered();
    crate::agent::contract::provider_catalog::lookup_provider(cli.as_str())
        .and_then(|spec| spec.cloud.map(|c| c.plan_name.into_owned()))
        .unwrap_or_else(|| cli.as_str().to_owned())
}

/// The sign-in that needs the least from the person: a device code when the
/// CLI offers one, else the browser round trip.
pub fn preferred_auth_method(
    cli: CliAgentId,
    discovered: Option<&DiscoveredCloudCliAgent>,
) -> CloudCliAuthMethod {
    crate::agent::host::provider_registry::ensure_builtin_providers_registered();
    let default_device_code =
        crate::agent::contract::provider_catalog::lookup_provider(cli.as_str())
            .and_then(|spec| spec.cloud)
            .is_some_and(|c| c.prefers_device_code);
    match discovered.filter(|d| !d.auth_methods.is_empty()) {
        Some(agent) if agent.supports_device_code() => CloudCliAuthMethod::DeviceCode,
        Some(_) => CloudCliAuthMethod::Loopback,
        None if default_device_code => CloudCliAuthMethod::DeviceCode,
        None => CloudCliAuthMethod::Loopback,
    }
}
