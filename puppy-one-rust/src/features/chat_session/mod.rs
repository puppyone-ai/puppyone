//! Shared Chat Session UI architecture (`features/chat_session`):
//! the single presentation shell, status/diagnostic cards, collaboration header,
//! read-only takeover dock, and composer primitives consumed by BOTH Local Agent
//! (`features/desktop_agent`), Cloud Agent (`features/cloud/agent`), and the
//! New Chat Launcher (`app/agent_bench`).
//!
//! Layout tokens live here so Local, Cloud, and Launcher cannot drift apart.
mod composer;
mod controller;
mod conversation;
mod item;
mod presentation;
mod readonly_dock;
mod shell;
mod status_card;
mod task_bar;
#[cfg(test)]
mod tests;

/// Shared max column width for every chat surface (transcript, composer, docks,
/// status cards, task bar, and the L1 New Thread launcher stage).
pub const CHAT_COLUMN_MAX: f32 = 680.;

/// Horizontal gutter between the centered chat column and pane edges when
/// narrow — identical across transcript, status cards, task bar, dock, and
/// launcher.
pub const CHAT_GUTTER: f32 = 24.;

/// Top padding of the status / banner region above the conversation.
pub const STATUS_TOP_PADDING: f32 = 10.;

/// Top padding above the bottom dock region.
pub const DOCK_TOP_PADDING: f32 = 8.;

/// Bottom breathing room beneath the composer or read-only dock.
pub const DOCK_BOTTOM_PADDING: f32 = 20.;

pub use composer::{
    PrimaryActionState, VisibilityToggle, composer_primary_button, composer_runtime_badge,
};
#[allow(unused_imports)]
pub use controller::{UnifiedSessionController, UnifiedSessionState};
#[allow(unused_imports)]
pub use conversation::{UnifiedChatConversation, UnifiedChatEvent};
#[allow(unused_imports)]
pub use item::UnifiedChatItem;
pub use readonly_dock::ReadOnlyTaskDock;
pub use shell::ChatSessionShell;
pub use status_card::{DiagnosticsBlock, StatusCard, StatusTone, reconnecting_notice};
pub use task_bar::{TaskBar, TaskBarStatus, TaskOwner, TaskVisibility};
