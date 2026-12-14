//! `Runtime`: a `Copy` handle on one registered provider's canonical
//! [`ProviderId`], kept for callers that need a lightweight handle without
//! linking the Agent engine.
//!
//! It names no product: every product's ID, display name, icon and colour come
//! from its registered [`ProviderSpec`](super::provider_catalog::ProviderSpec);
//! a product folder that needs its own handle builds one with
//! [`Runtime::from_static`].
use super::provider_catalog::{self, ProviderId};
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

static ENSURE_REGISTERED: OnceLock<fn()> = OnceLock::new();

/// Optional bootstrap hook installed by `po-agent` so `Runtime::from_icon_key`
/// and `Runtime::icon_key` can trigger full engine registration when linked.
pub fn register_default_runtime_ensure(ensure: fn()) {
    let _ = ENSURE_REGISTERED.set(ensure);
}

fn ensure_registered() {
    if let Some(ensure) = ENSURE_REGISTERED.get() {
        ensure();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Runtime(&'static str);

impl Runtime {
    /// The bundled Built-in Agent.
    pub const PUPPYONE: Self = Self(BUILT_IN_ID);

    /// A product's own handle, from its canonical ID.
    pub const fn from_static(canonical_id: &'static str) -> Self {
        Self(canonical_id)
    }

    /// Canonical string ID of this provider.
    pub const fn canonical_id(self) -> &'static str {
        self.0
    }

    /// Converts this handle to a [`ProviderId`].
    pub fn to_provider_id(self) -> ProviderId {
        ProviderId::new(self.0)
    }

    /// Resolves a [`ProviderId`] (or alias) to a registered provider's handle.
    pub fn from_provider_id(id: &ProviderId) -> Option<Self> {
        Self::from_icon_key(id.as_str())
    }

    /// The registered provider whose ID, alias or product mark `key` names.
    pub fn from_icon_key(key: &str) -> Option<Self> {
        ensure_registered();
        let resolved = provider_catalog::resolve_provider_id(key)?;
        Some(Self(intern(resolved.0)))
    }

    /// The product mark's `iconKey`, read from [`provider_catalog`].
    pub fn icon_key(self) -> String {
        ensure_registered();
        provider_catalog::canonical_icon_key(self.0).unwrap_or_else(|| self.0.to_owned())
    }

    /// Whether this is the bundled Built-in Agent.
    pub fn is_built_in(self) -> bool {
        self == Self::PUPPYONE
    }
}

const BUILT_IN_ID: &str = "puppyone-agent";

/// One `'static` copy per registered canonical ID: the registry is a small,
/// fixed set, so the interned strings stay bounded.
fn intern(id: String) -> &'static str {
    static IDS: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut ids = IDS.lock().unwrap_or_else(|e| e.into_inner());
    let ids = ids.get_or_insert_with(HashSet::new);
    if let Some(known) = ids.get(id.as_str()) {
        return known;
    }
    let leaked: &'static str = Box::leak(id.into_boxed_str());
    ids.insert(leaked);
    leaked
}
