//! `Runtime`: a `Copy` handle on one registered provider's canonical
//! [`ProviderId`], kept for the callers that grew up with the old per-product
//! enum.
//!
//! It names no product: every product's ID, display name, icon and colour come
//! from its registered [`ProviderSpec`](provider_catalog::ProviderSpec); a
//! product folder that needs its own handle builds one with
//! [`Runtime::from_static`].
use crate::agent::contract::provider_catalog::{self, ProviderId};
use std::collections::HashSet;
use std::sync::Mutex;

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
        crate::agent::host::provider_registry::ensure_builtin_providers_registered();
        let resolved = provider_catalog::resolve_provider_id(key)?;
        Some(Self(intern(resolved.0)))
    }

    /// The product mark's `iconKey`, read from [`provider_catalog`].
    pub fn icon_key(self) -> String {
        crate::agent::host::provider_registry::ensure_builtin_providers_registered();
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

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn handles_resolve_aliases_to_one_interned_canonical_id() {
        let a = Runtime::from_icon_key("claude-code").unwrap();
        let b = Runtime::from_icon_key("claude").unwrap();
        assert_eq!(a, b);
        assert!(std::ptr::eq(a.canonical_id(), b.canonical_id()));
        assert_eq!(a, Runtime::from_static("claude"));
        assert!(Runtime::from_icon_key("not-a-provider").is_none());
        assert!(Runtime::PUPPYONE.is_built_in());
        assert_eq!(
            Runtime::from_icon_key("built-in-agent"),
            Some(Runtime::PUPPYONE)
        );
    }
}
