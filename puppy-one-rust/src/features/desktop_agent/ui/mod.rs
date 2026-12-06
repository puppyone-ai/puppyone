pub use crate::features::chat_session::{CHAT_COLUMN_MAX, CHAT_GUTTER};

pub mod activity;
pub mod agent_chat_view_model;
pub mod agent_conversation_history;
pub mod agent_error_presentation;
pub mod agent_history_presentation;
pub mod agent_markdown;
pub mod agent_markdown_policy;
pub mod agent_panel_presentation;
pub mod agent_theme;
pub mod agent_tool_group_presentation;
pub mod chat_policy;
pub mod composer;
pub mod docks;
pub mod elements;
pub mod empty_state;
pub mod pickers;
pub mod provider_notices;
pub mod seeded;
#[cfg(test)]
pub mod tests;
pub mod transcript;
