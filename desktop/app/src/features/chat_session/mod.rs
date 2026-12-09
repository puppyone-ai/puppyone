//! Unified Chat Session UI architecture (`features/chat_session`):
//! the sole chat presentation layer (UI views, pure presentation domain,
//! controller, conversation shell, workbench tab, Provider-scoped
//! billing/compute dock, status/diagnostic cards, collaboration header,
//! read-only takeover dock, history browser, markdown, transcript, and
//! composer primitives) shared across ALL execution hosts:
//! Local (`po-agent`), Remote Host (`russh`), Cloud Hosted (`cloud-pi`), and
//! Cloud Personal BYO.
//!
//! Layout tokens live here so every chat surface and launcher stay pixel-locked.
mod compute_dock;
mod conversation;
#[cfg(feature = "dev-capture")]
mod fixture;
mod item;
mod presentation;
#[cfg(test)]
#[path = "tests/mod.rs"]
mod integration_tests;
mod ui;

// The chat's logic (domain, session controller) lives in po-session; the
// views here render it.
use po_session::features::chat_session::{domain, session};

use gpui::{App, KeyBinding, actions};

actions!(agent_panel, [SubmitPrompt]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(
        "secondary-enter",
        SubmitPrompt,
        Some("AgentChatPanel"),
    )]);
    ui::transcript::bind_keys(cx);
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

// Provider-scoped compute / billing dock & snapshot helpers
pub use compute_dock::filter_launcher_inspection;
pub(crate) use domain::chat_policy::{ComputeSnapshot, ManagedCompute};

// Unified Session Controller, Conversation Shell & Workbench Item
#[allow(unused_imports)]
pub use session::{
    HISTORY_LIMIT, HistoryLoad, PortHistory, UnifiedSessionController, UnifiedSessionState,
    history_row, history_state,
};
#[allow(unused_imports)]
pub use conversation::{
    BeforeSubmitHook, BeforeSubmitOutcome, ChatSessionShell, ChatSyncProvider, ChatSyncState,
    ChatSyncToggle, ChatSyncToggleHook, DiagnosticsBlock, DraftRuntimeOverride,
    PrimaryActionState, ReadOnlyTaskDock, StatusCard, StatusTone, TaskBar, TaskBarStatus,
    TaskOwner, TaskVisibility, UnifiedChatConversation, UnifiedChatEvent, VisibilityToggle,
    composer_primary_button, composer_runtime_badge, reconnecting_notice,
};
#[allow(unused_imports)]
pub use item::{
    CommitCloseFn, UnifiedChatItem, agent_chat_close_copy, present_agent_chat_workbench_item,
};
#[allow(unused_imports)]
pub use presentation::AgentChatTabPresentation;
#[cfg(test)]
pub(crate) use presentation::{agent_state, chat_view};

// Pure presentation domain exports
pub use domain::backend_routing::{list_agent_runtimes, list_enabled_agent_runtimes};
#[allow(unused_imports)]
pub use domain::chat_policy::{
    AgentRouting, ChatPolicy, ComputeView, chat_view_model,
    derive_compute, pending_preferences,
};
pub use domain::error_presentation::present_agent_error;
pub use domain::history_source::{
    ConversationHistorySource, ConversationHistoryState, NativeScanContinuation,
};
#[cfg(test)]
pub use domain::history_target::AgentChatHistoryPayload;
pub use domain::history_target::{
    AuxiliaryWorkbenchHistoryTarget as HistoryTarget, create_agent_chat_history_target,
    parse_agent_chat_history_target,
};
pub use domain::panel_presentation::present_runtime_readiness;
pub use domain::prompt_mentions::{agent_prompt_mention_text, is_agent_media_reference};
pub use domain::seeded::{SeededAttachment, SeededPromptSegment, SeededSubmission};
pub use domain::session_controls::{
    AgentSessionControl, AgentSessionControlId, AgentSessionControlOption,
    AgentSessionControlSelection, QuestionResolution, derive_agent_session_controls,
};
#[cfg(test)]
pub use domain::ui_state::AgentTimelineScrollAnchor;
pub use domain::ui_state::AgentViewportGeometry;
pub use domain::view_model::{AgentChatRuntime, AgentChatViewModel, derive_agent_chat_runtime};

// Reusable GPUI chat UI primitives
pub use ui::composer::{
    ComposerEvent, ComposerInput, ComposerView, CustomSessionPicker, attachment_thumbnail,
    can_submit, mime_for,
};
#[allow(unused_imports)]
pub use ui::docks::{DockEvent, DocksInput, DocksView};
pub use ui::elements::{ButtonTone, agent_button, effort_label, mention_chip};
#[allow(unused_imports)]
pub use ui::empty_state::EmptyStateView;
pub use ui::history::{HistoryBrowser, HistoryBrowserEvent, format_history_date};
pub use ui::markdown::{WorkspaceMediaSource, reference::strip_file_line_anchor};
pub use ui::pickers::session_menu;
pub use ui::pickers::{PickerEvent, SessionPickers};
#[allow(unused_imports)]
pub use ui::provider_notices::ProviderNoticesView;
pub use ui::theme::AgentTheme;
#[allow(unused_imports)]
pub use ui::transcript::{ChatMessageOrigin, TranscriptEvent, TranscriptInput, TranscriptView};
