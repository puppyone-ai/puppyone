//! Shared Chat Session UI architecture (`features/chat_session`):
//! the single presentation shell, controller, conversation view, workbench tab,
//! status/diagnostic cards, collaboration header, read-only takeover dock, and
//! composer primitives consumed across Local (`po-agent`), Remote Host (`russh`),
//! Cloud Hosted (`cloud-pi`), and Cloud Personal BYO.
//!
//! Layout tokens live here so every chat surface and launcher stay pixel-locked.
mod composer;
mod controller;
mod conversation;
mod conversation_ingestion;
mod conversation_status;
#[cfg(feature = "dev-capture")]
mod fixture;
mod item;
mod local_compute;
mod local_host;
mod local_ingestion;
mod local_status;
mod presentation;
mod readonly_dock;
mod shell;
mod status_card;
mod task_bar;
#[cfg(test)]
mod tests;

use gpui::{App, KeyBinding, actions};

actions!(agent_panel, [SubmitPrompt]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(
        "secondary-enter",
        SubmitPrompt,
        Some("AgentChatPanel"),
    )]);
    crate::features::desktop_agent::bind_transcript_keys(cx);
}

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
pub use conversation::{
    BeforeSubmitHook, BeforeSubmitOutcome, DraftRuntimeOverride, UnifiedChatConversation,
    UnifiedChatEvent,
};
#[allow(unused_imports)]
pub use item::{
    CommitCloseFn, UnifiedChatItem, agent_chat_close_copy, present_agent_chat_workbench_item,
};
pub use presentation::AgentChatTabPresentation;
#[cfg(test)]
pub(crate) use presentation::{apply_capabilities_to_view_model, controller_state_from_snapshot};
pub use readonly_dock::ReadOnlyTaskDock;
pub use shell::ChatSessionShell;
pub use status_card::{DiagnosticsBlock, StatusCard, StatusTone, reconnecting_notice};
pub use task_bar::{TaskBar, TaskBarStatus, TaskOwner, TaskVisibility};
