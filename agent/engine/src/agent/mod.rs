pub mod application;
pub use po_contracts::agent::contract;
pub mod bootstrap;
pub mod domain;
pub mod protocols;
pub mod runtime;
pub mod security;
pub mod storage;
pub mod tooling;
pub mod transports;

// Public crate facade re-exports for presentation/app callers (`agent_surface`).
pub use domain::agent_error;
pub use runtime::tasks;
pub use tooling::connections;
