//! The Agent engine thread and its window bridge.
pub mod engine;
#[cfg(test)]
#[path = "../../../../../tests/regression/agent/integration/po_agent/bootstrap/tests.rs"]
mod integration_tests;
pub mod provider_registry;
pub mod registry_factory;
pub mod session_status;

pub use session_status::{ServerSessionState, SessionStatusObservation, derive_session_state};

mod installation_discovery;
pub use crate::agent::tooling::installation::executable_resolver::{
    Observation as InstallationObservation, ResolvedCandidate as InstallationCandidate,
};
pub use crate::agent::tooling::installation::installation_service::{
    ProductResult as InstallationResult, Progress as InstallationProgress,
    Snapshot as InstallationSnapshot, Status as InstallationStatus,
};
pub use installation_discovery::{
    InstallationDiscovery, InstallationEvent, resolve_installation_now,
};

pub mod terminal_launch;
pub use terminal_launch::{
    TerminalAgentLaunch, TerminalLaunchResolver, resolve_terminal_launch_now,
};
