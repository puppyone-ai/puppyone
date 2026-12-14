//! Conversation titles from the Built-in Agent's model connections: the
//! production [`SessionTitleSummarizer`].
use crate::agent::domain::session_title::{
    TitleSummaryInput, build_title_prompt, sanitize_generated_title,
};
use crate::agent::model_connections::{
    ComputeAccount, ComputeAccountRef, ModelConnectionService, ServiceComputeAccount,
    configuration::{self, ModelConnection},
    schema::parse_model_route,
};
use crate::agent::application::session::title_summarizer::SessionTitleSummarizer;
use crate::agent::runtimes::puppyone_agent::{model_client, native_model_connections};
use futures_util::future::LocalBoxFuture;
use std::sync::Arc;
use std::time::Duration;

/// Strict wall-clock timeout for background title summarization requests so a
/// sluggish endpoint never leaks tasks or stalls shutdown.
const TITLE_SUMMARY_TIMEOUT: Duration = Duration::from_secs(12);

/// Returns `true` when a model identifier looks like a lightweight/fast tier
/// suited for sub-second title generation.
pub fn is_fast_title_model(model_id: &str) -> bool {
    let lower = model_id.to_lowercase();
    [
        "nano", "mini", "flash", "haiku", "lite", "small", "fast", "instant", "3.5", "8b", "7b",
        "4b", "3b", "1.5b",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
}

/// Picks the best available ready [`ModelConnection`] for lightweight title
/// summarization:
/// 1. When `preferred_route` (`mc_<conn>/<model>`) matches an active connection,
///    prefers a fast/mini model on that same connection, otherwise the active
///    session's exact model.
/// 2. Otherwise prefers any fast/mini ready connection (favouring PuppyOne
///    managed compute when multiple fast models are ready, then BYOK/local).
/// 3. Falls back to the first ready connection, or `None` when none are ready.
pub fn select_title_model(
    connections: &[ModelConnection],
    preferred_route: Option<&str>,
) -> Option<ModelConnection> {
    if connections.is_empty() {
        return None;
    }
    if let Some(route) = preferred_route.filter(|r| !r.is_empty())
        && let Ok(parsed) = parse_model_route(Some(route))
    {
        let same_conn: Vec<&ModelConnection> = connections
            .iter()
            .filter(|c| native_model_connections::product_connection_id(&c.id) == parsed.connection_id)
            .collect();
        if !same_conn.is_empty() {
            if let Some(fast) = same_conn.iter().find(|c| is_fast_title_model(&c.model)) {
                return Some((*fast).clone());
            }
            if let Some(exact) = same_conn.iter().find(|c| c.model == parsed.model_id) {
                return Some((*exact).clone());
            }
            return Some(same_conn[0].clone());
        }
    }
    // Prefer managed fast model -> any fast model -> managed default -> first ready.
    if let Some(managed_fast) = connections
        .iter()
        .find(|c| c.managed && is_fast_title_model(&c.model))
    {
        return Some(managed_fast.clone());
    }
    if let Some(any_fast) = connections.iter().find(|c| is_fast_title_model(&c.model)) {
        return Some(any_fast.clone());
    }
    if let Some(managed) = connections.iter().find(|c| c.managed) {
        return Some(managed.clone());
    }
    connections.first().cloned()
}

/// Production [`SessionTitleSummarizer`] backed by [`ModelConnectionService`]
/// (or a standalone [`ComputeAccountRef`] fallback).
pub struct ModelConnectionTitleSummarizer {
    backend: Backend,
    timeout: Duration,
}

enum Backend {
    Service {
        service: Arc<ModelConnectionService>,
        account: Arc<ServiceComputeAccount>,
    },
    Account(ComputeAccountRef),
}

impl ModelConnectionTitleSummarizer {
    pub fn from_service(service: Arc<ModelConnectionService>) -> Self {
        let account = Arc::new(ServiceComputeAccount(service.clone()));
        Self {
            backend: Backend::Service { service, account },
            timeout: TITLE_SUMMARY_TIMEOUT,
        }
    }

    pub fn from_account(account: ComputeAccountRef) -> Self {
        Self {
            backend: Backend::Account(account),
            timeout: TITLE_SUMMARY_TIMEOUT,
        }
    }
}

impl SessionTitleSummarizer for ModelConnectionTitleSummarizer {
    fn summarize(&self, input: TitleSummaryInput) -> LocalBoxFuture<'static, Option<String>> {
        let timeout = self.timeout;
        let runtime_display_name = input.runtime_display_name.clone();
        let preferred_route = input.preferred_model_route.clone();
        let messages = build_title_prompt(&input);
        match &self.backend {
            Backend::Service { service, account } => {
                let connections = service.snapshot().agent_connections();
                let selected = select_title_model(&connections, preferred_route.as_deref());
                let account = account.clone();
                Box::pin(async move {
                    let connection = selected?;
                    summarize_with_connection(&connection, account.as_ref(), &messages, &runtime_display_name, timeout).await
                })
            }
            Backend::Account(account) => {
                let account = account.clone();
                Box::pin(async move {
                    let reader = account.clone();
                    let connections = tokio::task::spawn_blocking(move || {
                        configuration::agent_connections(reader.as_ref()).unwrap_or_default()
                    })
                    .await
                    .ok()?;
                    let connection = select_title_model(&connections, preferred_route.as_deref())?;
                    summarize_with_connection(&connection, account.as_ref(), &messages, &runtime_display_name, timeout).await
                })
            }
        }
    }
}

async fn summarize_with_connection(
    connection: &ModelConnection,
    account: &dyn ComputeAccount,
    messages: &[serde_json::Value],
    runtime_display_name: &str,
    timeout: Duration,
) -> Option<String> {
    let completion = model_client::complete_text(connection, account, messages, timeout)
        .await
        .ok()?;
    sanitize_generated_title(&completion.text, runtime_display_name)
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/agent/integration/po_providers/runtimes/puppyone_agent/title_summarizer.rs"]
mod integration_tests;
