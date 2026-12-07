//! Unified Chat Session UI architecture (`features/chat_session`):
//! the single presentation shell, controller, conversation view, workbench tab,
//! Provider-scoped billing/compute dock, status/diagnostic cards, collaboration
//! header, read-only takeover dock, and composer primitives consumed across
//! Local (`po-agent`), Remote Host (`russh`), Cloud Hosted (`cloud-pi`), and
//! Cloud Personal BYO.
//!
//! Layout tokens live here so every chat surface and launcher stay pixel-locked.
mod compute_dock;
mod controller;
mod conversation;
#[cfg(feature = "dev-capture")]
mod fixture;
mod item;
mod local_bridge;
mod presentation;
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

pub(crate) use compute_dock::{ComputeSnapshot, ManagedCompute, current_compute_snapshot};
#[allow(unused_imports)]
pub use controller::{UnifiedSessionController, UnifiedSessionState};
#[allow(unused_imports)]
pub use conversation::{
    BeforeSubmitHook, BeforeSubmitOutcome, ChatSessionShell, DiagnosticsBlock,
    DraftRuntimeOverride, PrimaryActionState, ReadOnlyTaskDock, StatusCard, StatusTone, TaskBar,
    TaskBarStatus, TaskOwner, TaskVisibility, UnifiedChatConversation, UnifiedChatEvent,
    VisibilityToggle, composer_primary_button, composer_runtime_badge, reconnecting_notice,
};
#[allow(unused_imports)]
pub use item::{
    CommitCloseFn, UnifiedChatItem, agent_chat_close_copy, present_agent_chat_workbench_item,
};
pub use presentation::AgentChatTabPresentation;
#[cfg(test)]
pub(crate) use presentation::{apply_capabilities_to_view_model, controller_state_from_snapshot};
