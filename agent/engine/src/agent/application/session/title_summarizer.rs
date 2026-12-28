//! Asynchronous, provider-neutral conversation title summarization port.
//! The production implementation (over the Built-in Agent's model
//! connections) lives with that product.
use crate::agent::domain::session_title::TitleSummaryInput;
use futures_util::future::LocalBoxFuture;

/// Port used by [`super::agent_session_runtime::AgentSessionRuntime`] to
/// request an asynchronous conversation title summary without coupling to HTTP
/// or model-connection internals.
pub trait SessionTitleSummarizer {
    fn summarize(&self, input: TitleSummaryInput) -> LocalBoxFuture<'static, Option<String>>;
}
