//! `shared/agent-contract`: the process-neutral Agent contract. Main and
//! the Renderer exchange the plain data these modules describe and check;
//! nothing here interprets a Harness or renders anything.
pub mod activity_semantics;
pub mod chat_directory;
pub mod chat_replay;
pub mod constants;
pub mod display_metrics;
pub mod display_schema;
pub mod display_state;
pub mod display_types;
pub mod dto;
pub mod event_content_update;
pub mod event_schema;
pub mod history_schema;
pub mod js;
pub mod local_connection_schema;
pub mod local_installation;
pub mod native_session_id;
pub mod operation_error;
pub mod protocol;
pub mod provider_catalog;
pub mod reference_identity;
pub mod reference_input;
pub mod runtime;
pub mod runtime_schema;
pub mod schema;
pub mod session_port;
pub mod session_status;
#[cfg(test)]
#[path = "../../../../../../tests/regression/agent/unit/po_contracts/contract/tests.rs"]
mod unit_tests;
pub mod types;
pub mod validation;
pub mod workspace_resource_reference;

pub use validation::ContractError;
