//! Legacy runtime enum kept as a thin shell over [`ProviderId`] and
//! [`crate::agent::contract::provider_catalog`] during incremental migration.
//!
//! Display names, icons, and brand colors are never stored here; they come
//! strictly from the registered [`ProviderSpec`] table.
use crate::agent::contract::provider_catalog::{self, ProviderId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Runtime {
    PuppyOne,
    Codex,
    Claude,
    Cursor,
    Hermes,
    OpenCode,
    Pi,
    WorkBuddy,
    /// GitHub Copilot CLI. Only offered on Cloud Computers today.
    Copilot,
}

impl Runtime {
    /// Canonical string ID corresponding to this legacy enum variant.
    pub const fn canonical_id(self) -> &'static str {
        match self {
            Self::PuppyOne => "puppyone-agent",
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Cursor => "cursor",
            Self::Hermes => "hermes",
            Self::OpenCode => "opencode",
            Self::Pi => "pi",
            Self::WorkBuddy => "workbuddy",
            Self::Copilot => "github-copilot",
        }
    }

    /// Converts this legacy enum variant to a [`ProviderId`].
    pub fn to_provider_id(self) -> ProviderId {
        ProviderId::new(self.canonical_id())
    }

    /// Resolves a [`ProviderId`] (or alias) back to a legacy [`Runtime`] variant.
    pub fn from_provider_id(id: &ProviderId) -> Option<Self> {
        Self::from_icon_key(id.as_str())
    }

    /// The runtime whose product mark `key` names, resolved via
    /// [`crate::agent::contract::provider_catalog`].
    pub fn from_icon_key(key: &str) -> Option<Self> {
        crate::agent::host::provider_registry::ensure_builtin_providers_registered();
        let resolved = provider_catalog::resolve_provider_id(key)?;
        match resolved.as_str() {
            "puppyone-agent" => Some(Self::PuppyOne),
            "codex" => Some(Self::Codex),
            "claude" => Some(Self::Claude),
            "cursor" => Some(Self::Cursor),
            "opencode" => Some(Self::OpenCode),
            "pi" => Some(Self::Pi),
            "hermes" => Some(Self::Hermes),
            "workbuddy" => Some(Self::WorkBuddy),
            "github-copilot" => Some(Self::Copilot),
            _ => None,
        }
    }

    /// The product mark's `iconKey`, read from [`provider_catalog`].
    pub fn icon_key(self) -> String {
        crate::agent::host::provider_registry::ensure_builtin_providers_registered();
        provider_catalog::canonical_icon_key(self.canonical_id())
            .unwrap_or_else(|| self.canonical_id().to_owned())
    }
}
