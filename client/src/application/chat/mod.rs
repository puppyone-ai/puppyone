pub mod domain;
pub mod session;

pub use domain::backend_routing::{list_agent_runtimes, list_enabled_agent_runtimes};
pub use domain::chat_policy::{ComputeSnapshot, ManagedCompute};
pub use domain::history_source::{
    ConversationHistorySource, ConversationHistoryState, NativeScanContinuation,
};
pub use domain::seeded::mime_for;
pub use domain::session_controls::QuestionResolution;
#[cfg(any(test, feature = "test-support"))]
pub use domain::ui_state::AgentTimelineScrollAnchor;
pub use domain::ui_state::AgentViewportGeometry;
pub use session::{HistoryLoad, PortHistory, history_row, history_state};
