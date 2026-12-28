//! `electron/main/platform/common`: platform-owned inputs for executable
//! discovery. Product definitions never read process globals directly.
//! Failures and cancellation use the Agent engine's `Error`/`CancelSignal`
//! types (`agent::agent_error`, `agent::tasks`).
pub mod bounded_process_probe;
pub mod command_environment;
pub mod discovery_io_budget;
pub mod executable_discovery_port;
pub mod executable_fingerprint_cache;
pub mod windows;
