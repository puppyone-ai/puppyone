//! Unified Chat Session UI architecture (`features/chat_session`):
//! the sole chat presentation layer (UI views, pure presentation domain,
//! controller, conversation shell, workbench tab, Provider-scoped
//! billing/compute dock, status/diagnostic cards, collaboration header,
//! read-only takeover dock, history browser, markdown, transcript, and
//! composer primitives) shared across ALL execution hosts:
//! Local (`po-agent`), Remote Host (`russh`), Cloud Hosted (`cloud-pi`), and
//! a cloud computer's own CLIs (through its Host).
//!
//! Layout tokens live here so every chat surface and launcher stay pixel-locked.
mod compute_dock;
mod conversation;
pub(crate) use conversation::computers;
#[cfg(feature = "dev-capture")]
mod fixture;
mod item;
mod presentation;
#[cfg(test)]
#[path = "../../../../../tests/regression/chat/integration/po_app/tests/mod.rs"]
mod integration_tests;
mod ui;

// The chat's logic (domain, session controller) lives in po-client; the
// views here render it.
use po_client::features::chat_session::{domain, session};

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

/// Fixed reference for the native geometry regression tests only.
#[cfg(test)]
pub(crate) const CHAT_COLUMN_MAX: f32 = 680.;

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
#[allow(unused_imports)]
pub use domain::chat_policy::{
    AgentRouting, ChatPolicy, ComputeView, chat_view_model,
    derive_compute, pending_preferences,
};
pub use domain::error_presentation::{present_agent_error, present_turn_ending};
pub use domain::history_source::ConversationHistorySource;
#[cfg(any(test, feature = "dev-capture"))]
pub use domain::history_source::ConversationHistoryState;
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
    AgentSessionControl, AgentSessionControlId, AgentSessionControlSelection,
    derive_agent_session_controls,
};
pub use domain::view_model::{AgentChatRuntime, AgentChatViewModel, derive_agent_chat_runtime};

// Reusable GPUI chat UI primitives
pub(crate) use ui::composer::{ComposerSlots, prompt_content, prompt_document};
pub use ui::composer::{
    ComposerEvent, ComposerInput, ComposerView, CustomSessionPicker, attachment_thumbnail,
    can_submit, mime_for,
};
#[allow(unused_imports)]
pub use ui::docks::{DockEvent, DocksInput, DocksView};
pub use ui::elements::{ButtonTone, agent_button, mention_chip};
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

/// Only local paths may be interpreted with this computer's path conventions.
pub(crate) fn local_prompt(root: &std::path::Path) -> Option<String> {
    use crate::localization::{t, tf};
    if !root.is_absolute() {
        return None;
    }
    if root == crate::platform::paths::home_dir() {
        let name = t(crate::platform::conventions::Conventions::current().this_computer_label_key);
        return Some(tf("hosts.paths.askMachine", &[("machine", name.to_string().into())]));
    }
    let name = root.file_name()?.to_string_lossy().into_owned();
    Some(tf("hosts.paths.askIn", &[("folder", name.into())]))
}
