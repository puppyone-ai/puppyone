//! Process-local recovery cache, durable conversation catalog/repository,
//! legacy format migrations, and staged attachment storage.
pub mod agent_attachment_store;
pub mod agent_conversation_catalog;
pub mod agent_session_repository;
pub mod ephemeral_agent_session_cache;
pub mod legacy_file_change_evidence;
pub mod legacy_session_format;

#[cfg(all(test, unix))]
mod attachment_tests;
#[cfg(test)]
mod cache_tests;
#[cfg(test)]
mod persistence_tests;
