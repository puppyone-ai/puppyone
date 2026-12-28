//! Process-local recovery cache, durable conversation catalog/repository,
//! legacy format migrations, and staged attachment storage.
pub mod agent_attachment_store;
pub mod agent_conversation_catalog;
pub mod agent_session_repository;
pub mod chat_directory;
pub mod chat_projects;
pub mod chat_record_migrations;
pub mod chat_record_store;
pub mod remote_chat_records;
/// The Cloud's records API in memory, for tests of the records client and
/// of a Server that keeps its records in the Cloud.
#[cfg(any(test, feature = "test-support"))]
pub mod fake_records_cloud;
pub mod ephemeral_agent_session_cache;
pub mod legacy_file_change_evidence;
pub mod legacy_session_format;

#[cfg(test)]
#[path = "."]
mod integration_tests {
    #[allow(unused_imports)]
    use super::*;

    #[cfg(unix)]
    #[path = "../../../../../tests/regression/agent/integration/po_agent/storage/attachment_tests.rs"]
    mod attachment_tests;
    #[path = "../../../../../tests/regression/agent/integration/po_agent/storage/cache_tests.rs"]
    mod cache_tests;
    #[path = "../../../../../tests/regression/agent/integration/po_agent/storage/chat_record_tests.rs"]
    mod chat_record_tests;
    #[path = "../../../../../tests/regression/agent/integration/po_agent/storage/persistence_tests.rs"]
    mod persistence_tests;
}
