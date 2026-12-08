//! OS adapters (processes, files, Git, storage, telemetry, PDF, Office,
//! themes, Agent CLI activity) and localization; no product layer above them.
#[path = "../../src/localization.rs"]
pub mod localization;
#[path = "../../src/platform/mod.rs"]
pub mod platform;

// The modules below this crate, under the names the sources use.
pub(crate) use po_contracts::wake;

/// Re-exported bundled SQLite binding so downstream crates (`po-agent`) share
/// the single workspace `rusqlite` dependency without touching `Cargo.lock`.
pub use rusqlite;
