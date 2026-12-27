//! Shared chat projection and replay. Native session adapters supply the live transport.
pub use po_contracts::agent::contract::chat_replay as replay;
pub mod personal;
#[cfg(not(target_arch = "wasm32"))]
pub mod directory;
#[cfg(not(target_arch = "wasm32"))]
pub mod domain;
#[cfg(not(target_arch = "wasm32"))]
pub mod session;

#[cfg(not(target_arch = "wasm32"))]
pub use domain::backend_routing::{list_agent_runtimes, list_enabled_agent_runtimes};
#[cfg(not(target_arch = "wasm32"))]
pub use domain::chat_policy::{ComputeSnapshot, ManagedCompute};
#[cfg(not(target_arch = "wasm32"))]
pub use domain::history_source::{
    ConversationHistorySource, ConversationHistoryState, NativeScanContinuation,
};
#[cfg(not(target_arch = "wasm32"))]
pub use domain::seeded::mime_for;
#[cfg(not(target_arch = "wasm32"))]
pub use domain::session_controls::QuestionResolution;
#[cfg(all(not(target_arch = "wasm32"), any(test, feature = "test-support")))]
pub use domain::ui_state::AgentTimelineScrollAnchor;
#[cfg(not(target_arch = "wasm32"))]
pub use domain::ui_state::AgentViewportGeometry;
#[cfg(not(target_arch = "wasm32"))]
pub use session::{HistoryLoad, PortHistory, history_row, history_state};
