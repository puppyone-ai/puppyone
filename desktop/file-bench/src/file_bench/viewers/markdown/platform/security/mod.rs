//! Document and workspace capability identity helpers
//! (`platform/security/`, TS `capabilityPrincipal.ts`).
//!
//! Rust passes resource capabilities directly via [`DocumentAssets`]
//! (`workspace`, `document`, `read`) rather than DOM principal strings; this
//! module provides typed identity helpers over that capability.
use super::policy::asset::local_workspace_root;
use crate::file_bench::registry::DocumentAssets;
use std::{borrow::Cow, path::PathBuf};

/// Capability handle granting read access to a document's scoped workspace assets.
pub type DocumentCapability = DocumentAssets;

/// Stable workspace/document scope identity used for broker cache partitioning.
pub fn scope_identity(assets: Option<&DocumentCapability>) -> Cow<'_, str> {
    match assets {
        Some(a) => a.workspace_identity(),
        None => Cow::Borrowed("workspace:anonymous"),
    }
}

/// Returns the local workspace root directory when `assets` is backed by a
/// local folder capability, or `None` for hosted/memory providers.
pub fn local_root(assets: Option<&DocumentCapability>) -> Option<PathBuf> {
    assets.and_then(|a| local_workspace_root(&a.workspace))
}

#[cfg(test)]
#[path = "../../../../../../../../tests/regression/editor/unit/po_file_bench/viewers/markdown/platform/security/mod.rs"]
mod unit_tests;
