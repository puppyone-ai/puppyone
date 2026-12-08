//! Canonical Agent Provider catalog — single source of truth across Local
//! (`po-agent`), Remote Host (`russh`), Cloud Hosted (`cloud-pi`), and Cloud
//! Personal BYO (`execd`).
//!
//! Enforces two orthogonal axes:
//! - **Execution Host (Where)**: Local / RemoteHost / Cloud
//! - **Agent Provider (Who & Billing)**:
//!   - [`ProviderBillingMode::ManagedBilled`]: PuppyOne's Built-in Agent
//!     Provider (`puppyone-agent` / `cloud-pi`), billed through PuppyOne's
//!     compute/model-connections layer regardless of whether it runs locally,
//!     remotely, or in the cloud.
//!   - [`ProviderBillingMode::BringOwn`]: Third-party CLI providers (Codex,
//!     Claude Code, GitHub Copilot, OpenCode, Pi, Cursor, Hermes, WorkBuddy), using the user's
//!     own credentials/billing regardless of host.
use serde::{Deserialize, Serialize};

/// Whether an Agent Provider is billed through PuppyOne's Built-in compute
/// system or uses the user's own third-party credentials.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderBillingMode {
    /// PuppyOne Built-in Agent Provider — billed across Local, Remote, and Cloud.
    ManagedBilled,
    /// Third-party BYO Provider — never billed by PuppyOne regardless of host.
    #[default]
    BringOwn,
}

impl ProviderBillingMode {
    pub const fn is_billed(self) -> bool {
        matches!(self, Self::ManagedBilled)
    }
}

/// Static authoritative metadata for one product Agent Provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CanonicalProvider {
    pub canonical_id: &'static str,
    pub display_name: &'static str,
    pub icon_key: &'static str,
    pub billing: ProviderBillingMode,
    pub cloud_byo_id: Option<&'static str>,
    pub aliases: &'static [&'static str],
}

/// All product Agent Providers recognized by PuppyOne across every host.
pub const CANONICAL_PROVIDERS: &[CanonicalProvider] = &[
    CanonicalProvider {
        canonical_id: "puppyone-agent",
        display_name: "PuppyOne Agent",
        icon_key: "puppyone-agent",
        billing: ProviderBillingMode::ManagedBilled,
        cloud_byo_id: None,
        aliases: &["puppyone-agent", "cloud-pi", "built-in-agent", "puppyone"],
    },
    CanonicalProvider {
        canonical_id: "codex",
        display_name: "Codex",
        icon_key: "codex",
        billing: ProviderBillingMode::BringOwn,
        cloud_byo_id: Some("cloud-byo-codex"),
        aliases: &["codex", "cloud-byo-codex"],
    },
    CanonicalProvider {
        canonical_id: "claude",
        display_name: "Claude Code",
        icon_key: "claude",
        billing: ProviderBillingMode::BringOwn,
        cloud_byo_id: Some("cloud-byo-claude"),
        aliases: &["claude", "claude-code", "cloud-byo-claude"],
    },
    CanonicalProvider {
        canonical_id: "opencode-native",
        display_name: "OpenCode",
        icon_key: "opencode",
        billing: ProviderBillingMode::BringOwn,
        cloud_byo_id: None,
        aliases: &["opencode-native", "opencode"],
    },
    CanonicalProvider {
        canonical_id: "pi",
        display_name: "Pi",
        icon_key: "pi",
        billing: ProviderBillingMode::BringOwn,
        cloud_byo_id: None,
        aliases: &["pi"],
    },
    CanonicalProvider {
        canonical_id: "github-copilot",
        display_name: "GitHub Copilot",
        icon_key: "github-copilot",
        billing: ProviderBillingMode::BringOwn,
        cloud_byo_id: Some("cloud-byo-copilot"),
        aliases: &["github-copilot", "copilot", "cloud-byo-copilot"],
    },
    CanonicalProvider {
        canonical_id: "cursor",
        display_name: "Cursor",
        icon_key: "cursor",
        billing: ProviderBillingMode::BringOwn,
        cloud_byo_id: None,
        aliases: &["cursor", "cursor-cli"],
    },
    CanonicalProvider {
        canonical_id: "hermes",
        display_name: "Hermes",
        icon_key: "hermes",
        billing: ProviderBillingMode::BringOwn,
        cloud_byo_id: None,
        aliases: &["hermes"],
    },
    CanonicalProvider {
        canonical_id: "workbuddy",
        display_name: "WorkBuddy",
        icon_key: "workbuddy",
        billing: ProviderBillingMode::BringOwn,
        cloud_byo_id: None,
        aliases: &["workbuddy", "workbuddy-china", "workbuddy-international"],
    },
];

/// Resolves any runtime id, Cloud BYO installation id, or icon key to its
/// canonical [`CanonicalProvider`] descriptor.
pub fn lookup_provider(id_or_icon: &str) -> Option<&'static CanonicalProvider> {
    let needle = id_or_icon.trim();
    if needle.is_empty() {
        return None;
    }
    CANONICAL_PROVIDERS.iter().find(|entry| {
        entry.canonical_id.eq_ignore_ascii_case(needle)
            || entry.icon_key.eq_ignore_ascii_case(needle)
            || entry
                .cloud_byo_id
                .is_some_and(|id| id.eq_ignore_ascii_case(needle))
            || entry
                .aliases
                .iter()
                .any(|alias| alias.eq_ignore_ascii_case(needle))
    })
}

/// Returns the billing mode for `id_or_icon` (defaults to [`ProviderBillingMode::BringOwn`]
/// for unknown third-party providers).
pub fn provider_billing_mode(id_or_icon: &str) -> ProviderBillingMode {
    lookup_provider(id_or_icon)
        .map(|entry| entry.billing)
        .unwrap_or(ProviderBillingMode::BringOwn)
}

/// Whether `id_or_icon` is PuppyOne's own Managed-Billed Built-in Provider
/// (independent of Local, Remote Host, or Cloud execution).
pub fn is_billed_provider(id_or_icon: &str) -> bool {
    provider_billing_mode(id_or_icon).is_billed()
}

/// Canonical brand-mark icon key for `id_or_icon`.
pub fn canonical_icon_key(id_or_icon: &str) -> Option<&'static str> {
    lookup_provider(id_or_icon).map(|entry| entry.icon_key)
}

/// Canonical display name for `id_or_icon`.
pub fn canonical_display_name(id_or_icon: &str) -> Option<&'static str> {
    lookup_provider(id_or_icon).map(|entry| entry.display_name)
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn billing_follows_builtin_provider_across_all_hosts_never_third_party() {
        for builtin in ["puppyone-agent", "cloud-pi", "built-in-agent"] {
            assert_eq!(
                provider_billing_mode(builtin),
                ProviderBillingMode::ManagedBilled,
                "{builtin}"
            );
            assert!(is_billed_provider(builtin), "{builtin}");
            assert_eq!(canonical_icon_key(builtin), Some("puppyone-agent"));
        }
        for third_party in [
            "codex",
            "cloud-byo-codex",
            "claude",
            "cloud-byo-claude",
            "opencode-native",
            "opencode",
            "pi",
            "github-copilot",
            "copilot",
            "cloud-byo-copilot",
            "cursor",
            "hermes",
            "workbuddy-china",
            "workbuddy-international",
        ] {
            assert_eq!(
                provider_billing_mode(third_party),
                ProviderBillingMode::BringOwn,
                "{third_party}"
            );
            assert!(!is_billed_provider(third_party), "{third_party}");
            assert!(canonical_icon_key(third_party).is_some(), "{third_party}");
            assert!(
                canonical_display_name(third_party).is_some(),
                "{third_party}"
            );
        }
    }
}
