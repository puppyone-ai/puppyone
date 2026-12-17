//! `desktop-agent/workbench`: the Agent chat's AgentBench contribution. Its
//! chats return unified [`crate::features::chat_session::UnifiedChatItem`]s;
//! the shell's launcher creates them through [`AgentChats`].
mod chats;
#[cfg(feature = "dev-capture")]
mod lab;
#[cfg(test)]
#[path = "../../../../../../tests/regression/agent/component/po_app/desktop_agent/workbench/tests.rs"]
mod component_tests;

pub use chats::{AgentChats, OpenFailure};
#[cfg(feature = "dev-capture")]
pub use lab::lab_history_browser;
