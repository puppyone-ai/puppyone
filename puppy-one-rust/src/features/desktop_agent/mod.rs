//! `desktop-agent`: Local Agent session application layer (`po-agent` client
//! port, typed controller state, history browser) and reusable shared chat UI
//! primitives (transcript, markdown, composer, pickers, docks, activity views).
//!
//! All chat conversation rendering & Workbench tabs live in
//! `features/chat_session` (`UnifiedChatConversation` / `UnifiedChatItem`).
mod application;
mod domain;
#[cfg(any(test, feature = "dev-capture"))]
mod fixtures;
mod infrastructure;
mod ui;
mod workbench;

pub use application::agent_client_port::{AgentFile, AgentFileSource};
#[cfg(feature = "dev-capture")]
pub use application::agent_client_port::{AgentClientPort, Cleanup};
pub use application::agent_controller_state::{
    AgentControllerPhase, AgentControllerState, AgentDisplayRecoveryPolicy,
    AgentDisplayRecoveryStage, AgentSessionPreparation, ReplicaStatus,
};
#[cfg(all(test, feature = "dev-capture"))]
pub use application::agent_controller_state::{
    AgentDisplayRecovery, AgentDisplayRecoveryCause, StatePatch,
};
#[cfg(all(test, feature = "dev-capture"))]
pub use application::agent_error::create_agent_error;
pub use application::agent_reference_preview_store::create_agent_file_visual_preview;
pub use application::agent_session_controller::AgentSessionController;
#[cfg(feature = "dev-capture")]
pub use application::agent_session_controller::DisplayDraft;
pub use application::conversation_history_controller::ConversationHistoryState;
pub use application::conversation_history_source::ConversationHistorySource;
#[allow(unused_imports)]
pub use application::session_port_adapter::{
    LocalAgentSessionPort, LocalExecutionMode, LocalRunSink, LocalSessionBackend, LocalTurnPayload,
    derive_local_machine_capabilities,
};
pub use application::ui_runtime::UiRuntime;
#[cfg(test)]
pub use domain::agent_chat_history_target::AgentChatHistoryPayload;
pub use domain::agent_chat_history_target::{
    AuxiliaryWorkbenchHistoryTarget as HistoryTarget, create_agent_chat_history_target,
};
pub use domain::agent_prompt_mentions::{agent_prompt_mention_text, is_agent_media_reference};
pub use domain::agent_session_controls::{
    AgentSessionControl, AgentSessionControlId, AgentSessionControlOption,
    AgentSessionControlSelection, derive_agent_session_controls,
};
pub use domain::agent_workspace_path::resolve_agent_workspace_provider_path;
#[cfg(feature = "dev-capture")]
pub use fixtures::{JsonAgent, JsonAnswer, JsonPort};
#[cfg(feature = "dev-capture")]
pub use infrastructure::host::window_runtime::WindowUiRuntime;
pub use ui::agent_chat_view_model::{
    AgentChatRuntime, AgentChatViewModel, derive_agent_chat_runtime,
};
pub use ui::agent_conversation_history::{
    HistoryBrowser, HistoryBrowserEvent, format_history_date,
};
pub use ui::agent_error_presentation::present_agent_error;
pub use ui::agent_markdown::{WorkspaceMediaSource, reference::strip_file_line_anchor};
pub use ui::agent_panel_presentation::present_runtime_readiness;
pub use ui::agent_theme::AgentTheme;
pub use ui::chat_policy::{
    AgentRouting, ChatPolicy, ComputeView, chat_view_model, default_chat_view_model,
    derive_compute, filter_launcher_inspection, pending_preferences,
};
pub(crate) use ui::chat_policy::{ComputeSnapshot, ManagedCompute, current_compute_snapshot};
pub use ui::composer::{
    ComposerEvent, ComposerInput, ComposerView, CustomSessionPicker, can_submit, mime_for,
};
pub use ui::docks::{DockEvent, DocksInput, DocksView};
pub use ui::elements::{ButtonTone, agent_button, effort_label, mention_chip};
pub use ui::empty_state::EmptyStateView;
pub use ui::pickers::session_menu;
pub use ui::pickers::{PickerEvent, SessionPickers};
pub use ui::provider_notices::ProviderNoticesView;
pub use ui::seeded::{SeededAttachment, SeededPromptSegment, SeededSubmission};
pub use ui::transcript::{
    TranscriptEvent, TranscriptInput, TranscriptView, bind_keys as bind_transcript_keys,
};
pub use ui::{CHAT_COLUMN_MAX, CHAT_GUTTER};
#[cfg(feature = "dev-capture")]
pub use workbench::lab_history_browser;
pub use workbench::{AgentChats, OpenFailure};

// Unified chat session facade re-exports for backwards-compatible call sites.
pub use crate::features::chat_session::bind_keys;
#[allow(unused_imports)]
pub use crate::features::chat_session::{
    AgentChatTabPresentation, SubmitPrompt, agent_chat_close_copy,
    present_agent_chat_workbench_item,
};
