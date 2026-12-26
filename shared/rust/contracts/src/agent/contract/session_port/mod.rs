//! Unified Channel 1 (`AgentSessionPort`) contract shared across all three
//! execution locations: Local (`This Computer`), remote computer (`russh`), and
//! Cloud (`HTTP/SSE`).
//!
//! Lives in `po-contracts` so `po-client` (`workspace/hosts`,
//! `workspace/cloud`), `po-agent`, and `po-app` (`features/chat_session`,
//! `features/desktop_agent`, `features/cloud`, `app/agent_bench`) speak one
//! typed vocabulary with zero reverse dependencies.
mod activities;
pub mod artifact_policy;
mod capabilities;
#[cfg(any(test, feature = "test-support"))]
pub mod conformance;
mod controls;
mod display_feed;
mod interaction;
pub mod permission;
mod port;
mod session_state;
mod stream;
mod types;
#[cfg(test)]
#[path = "../../../../../../../tests/regression/agent/unit/po_contracts/contract/session_port/tests.rs"]
mod unit_tests;
mod wake;

pub use crate::agent::contract::provider_catalog::{
    ChatRecipeVariant, CliVersionRange, CloudCliMeta, LocalChatRecipeEntry, ProviderBillingMode,
    ProviderBrandSpec, ProviderCapabilities, ProviderId, ProviderSpec, all_providers,
    canonical_display_name, canonical_icon_key, cloud_providers, is_billed_provider,
    is_registered_provider, local_chat_recipes, lookup_provider, provider_billing_mode,
    register_provider, register_providers, resolve_provider_id, resolve_provider_id_or_keep,
};
pub use activities::turn_activities;
pub use artifact_policy::{
    ArtifactCategory, ArtifactPolicy, ChatBlockPresentation, ChatInlinePresentation,
    ClickTargetSurface, CsvPreviewSummary, extract_csv_preview,
    extract_explicit_markdown_artifact_paths, extract_html_title_fast, extract_markdown_excerpt,
    is_ignored_directory_segment, is_ignored_workspace_artifact_path, normalize_artifact_rel_path,
    policy_for_artifact_kind, policy_for_path, policy_for_url,
};
pub use capabilities::{
    AgentAvailability, AgentCatalogMode, AgentListing, AttachmentCapabilities,
    CHANNEL1_PROTOCOL_VERSION, CHANNEL1_PROTOCOL_VERSION_V1, CollaborationCapabilities,
    DEFAULT_MAX_IMAGE_BYTES, DEFAULT_MAX_IMAGES_PER_TURN, MachineCapabilities, MachineKind,
    ProviderCapability, ProviderModelInfo,
};
pub use controls::{
    SessionBindingMode, SessionClosePolicy, SessionControlChoice, SessionControlKind,
    SessionControlSpec, SessionRouteSelection, SlashCommandSpec,
};
pub use display_feed::{
    DisplayRead, FollowedDisplay, KEPT_DISPLAY_PATCHES, RunSessions, RunSource, SnapshotDisplayFeed,
};
pub use interaction::{QuestionAnswerEntry, SessionDiagnostic};
pub use port::{
    AgentSessionPort, CommandReply, DraftOverride, ObservedRun, SessionStatus, apply_run_event,
    project_durable_runs,
};
pub use session_state::{
    AgentControllerPhase, AgentControllerState, AgentDisplayRecovery, AgentDisplayRecoveryCause,
    AgentDisplayRecoveryPolicy, AgentDisplayRecoveryStage, AgentSessionPreparation,
    AgentSubmissionStage, ErrorDescriptor, ReplicaStatus, StateName, StopRequest,
    StopRequestStatus,
};
pub use stream::{
    IncrementalRunProjector, IncrementalStep, MESSAGE_GAP, text_offset_before, turn_assistant_text,
    turn_failure_reason, turn_reply_phase,
};
pub use types::{
    ALLOWED_IMAGE_MIMES, ArtifactKind, ArtifactSource, AttachmentKind, BackgroundProcessInfo,
    BackgroundProcessOutput, BackgroundProcessState, ChatComputer, ChatComputerUpdate,
    ComputerIntent, ComputerReference, ComputerReferences, ComputerShell, DurableActivity,
    DurableRun, DurableRunState, DurableToolCall, ServerManagedComputeInfo, ServerModelConnectionInfo,
    InlineAttachment, InputPart, MAX_CHAT_COMPUTERS, ModelConnectionsRead, ProviderAccountStatus,
    ReplyPhase, RunArtifact, RunEvent, RunEventKind, SessionCommand, SessionCommandOutcome,
    SessionControlAction, SessionPortError, SessionPortErrorCode, SessionSummary,
    SessionVisibility, StageReferenceInput, SubmitTurn, ToolOrigin,
};
pub use wake::{ComputeWakeState, TeamSessionMeta};
