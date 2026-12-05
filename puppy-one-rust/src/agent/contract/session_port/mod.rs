//! Unified Channel 1 (`AgentSessionPort`) contract shared across all three
//! execution locations: Local (`This Computer`), Remote Host (`russh`), and
//! Cloud (`HTTP/SSE`).
//!
//! Lives in `po-contracts` so `po-workspace` (`workspace/hosts`,
//! `workspace/cloud`), `po-agent`, and `po-app` (`features/chat_session`,
//! `features/desktop_agent`, `features/cloud`, `app/agent_bench`) speak one
//! typed vocabulary with zero reverse dependencies.
mod capabilities;
mod port;
mod stream;
mod types;
#[cfg(test)]
mod tests;

pub use capabilities::{
    AttachmentCapabilities, CollaborationCapabilities, DEFAULT_MAX_IMAGE_BYTES,
    DEFAULT_MAX_IMAGES_PER_TURN, MachineCapabilities, MachineKind, ProviderCapability,
};
pub use port::{AgentSessionPort, apply_run_event, project_durable_runs};
pub use stream::{IncrementalRunProjector, IncrementalStep};
pub use types::{
    ArtifactKind, ArtifactSource, AttachmentKind, DurableRun, DurableRunState, DurableToolCall,
    InlineAttachment, InputPart, RunArtifact, RunEvent, RunEventKind, SessionControlAction,
    SessionPortError, SessionPortErrorCode, SessionSummary, SessionVisibility, SubmitTurn,
};
