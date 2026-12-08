//! `desktop-agent`: this computer's Agent chats as the window offers them —
//! which local Agents there are, the one a new chat uses, and the chat tabs
//! (`AgentChats`): each tab's session runs on this computer's engine and
//! reaches the chat through its session port (`features/session_ports`,
//! `local`). All chat UI lives in `features/chat_session`.
mod workbench;

#[cfg(feature = "dev-capture")]
pub use workbench::lab_history_browser;
pub use workbench::{AgentChats, OpenFailure};
