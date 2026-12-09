pub mod application;
pub use po_contracts::agent::contract;
pub mod domain;
pub mod host;
/// The Built-in Agent's model connections: their configuration and
/// credentials (`electron/main/model-connections`).
pub mod model_connections;
pub mod protocols;
pub mod runtime;
pub mod runtimes;
pub mod security;
pub mod storage;
pub mod tooling;
pub mod transports;

// Public crate facade re-exports for presentation/app callers (`agent_surface`).
pub use domain::agent_error;
pub use runtime::tasks;
pub use tooling::connections;
