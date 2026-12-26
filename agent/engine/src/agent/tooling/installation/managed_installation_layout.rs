//! `local-agent-installation/managed-installation-layout.mjs`: shared by
//! discovery and the installer. Only our own stable public entrypoints are
//! registered here; vendor artifact internals stay in activation recipes.
use super::installation_definition::CandidateSpec;
use std::path::{Path, PathBuf};

use crate::platform::local_agent_setup::installer;

/// `managedInstallationRoot(homedir, installationId)`: only products whose
/// setup route carries a reviewed install recipe have one.
pub fn managed_installation_root(homedir: &Path, installation_id: &str) -> Option<PathBuf> {
    crate::agent::bootstrap::provider_registry::ensure_builtin_providers_registered();
    installer::managed_root(homedir, installation_id)
}

/// `managedInstallationCandidate({ homedir, platform }, installationId)`.
pub fn managed_installation_candidate(
    homedir: &Path,
    platform: &str,
    installation_id: &str,
) -> Vec<CandidateSpec> {
    crate::agent::bootstrap::provider_registry::ensure_builtin_providers_registered();
    match installer::managed_entry(homedir, installation_id) {
        Some(entry) if platform == "darwin" => vec![CandidateSpec::new(
            entry.to_string_lossy(),
            "product-fallback",
        )],
        _ => Vec::new(),
    }
}
