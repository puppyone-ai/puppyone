/// Shared max column width for active Agent chat (transcript, composer, docks,
/// status cards), matching the L1 New Thread launcher stage on the main canvas.
pub const CHAT_COLUMN_MAX: f32 = 680.;
/// The room between the chat column and the pane's edges when the pane is
/// narrow, the same in the transcript, the composer's dock and the first
/// screen.
pub const CHAT_GUTTER: f32 = 24.;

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
pub mod composer;
pub mod docks;
pub mod elements;
pub mod empty_state;
pub mod panel;
pub mod pickers;
pub mod provider_notices;
#[cfg(test)]
mod tests;
pub mod transcript;
