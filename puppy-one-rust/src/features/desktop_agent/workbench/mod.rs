//! `desktop-agent/workbench`: the Agent chat's AgentBench contribution. Its
//! items implement the AgentBench's [`AgentBenchItem`]; the shell's launcher
//! creates them through [`AgentChats`].
//!
//! [`AgentBenchItem`]: crate::features::agent_bench::AgentBenchItem
mod chats;
mod item;
#[cfg(feature = "dev-capture")]
mod lab;

pub use chats::{AgentChats, OpenFailure};
#[cfg(feature = "dev-capture")]
pub use item::AgentChatItem;
pub use item::{agent_chat_close_copy, present_agent_chat_workbench_item};
#[cfg(feature = "dev-capture")]
pub use lab::lab_history_browser;
