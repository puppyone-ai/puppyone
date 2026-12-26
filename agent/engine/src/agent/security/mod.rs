//! `electron/main/agent/security`: Main-owned workspace boundaries for what
//! a native runtime may read, write or be told about.
pub mod acp_workspace_files;
pub mod agent_reference_authorization;
pub mod authorized_project_instructions;
pub mod authorized_workspace_reference_prompt;
pub mod sandbox_environment;
#[cfg(all(test, unix))]
#[path = "../../../../../tests/regression/agent/integration/po_agent/security/tests.rs"]
mod integration_tests;
