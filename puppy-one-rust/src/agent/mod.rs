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

// Compatibility module re-exports preserving historical `crate::agent::*`
// paths while the filesystem layout stays flat and grouped.
pub use domain::{agent_error, agent_events};
pub use runtime::{sender, tasks};
pub use security::agent_reference_authorization;
pub use tooling::{connections, discovery, installation};

pub mod bootstrap {
    pub use super::host::create_agent_runtime_host;
}
pub mod cache {
    pub use super::storage::ephemeral_agent_session_cache;
}
pub mod infrastructure {
    pub mod attachments {
        pub use super::super::storage::agent_attachment_store;
    }
}
pub mod migrations {
    pub use super::storage::{legacy_file_change_evidence, legacy_session_format};
}
pub mod persistence {
    pub use super::storage::{agent_conversation_catalog, agent_session_repository};
}
