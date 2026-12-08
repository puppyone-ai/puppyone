//! Asynchronous, provider-neutral conversation title summarization port and
//! production model-connection implementation.
use crate::agent::domain::session_title::{
    TitleSummaryInput, build_title_prompt, sanitize_generated_title,
};
use crate::agent::model_connections::{
    ComputeAccount, ComputeAccountRef, ModelConnectionService, ServiceComputeAccount,
    configuration::{self, ModelConnection},
    schema::parse_model_route,
};
use crate::agent::runtimes::puppyone_agent::{model_client, native_model_connections};
use futures_util::future::LocalBoxFuture;
use std::sync::Arc;
use std::time::Duration;

/// Strict wall-clock timeout for background title summarization requests so a
/// sluggish endpoint never leaks tasks or stalls shutdown.
const TITLE_SUMMARY_TIMEOUT: Duration = Duration::from_secs(12);

/// Port used by [`super::agent_session_runtime::AgentSessionRuntime`] to
/// request an asynchronous conversation title summary without coupling to HTTP
/// or model-connection internals.
pub trait SessionTitleSummarizer {
    fn summarize(&self, input: TitleSummaryInput) -> LocalBoxFuture<'static, Option<String>>;
}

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
mod integration_tests {
    use super::*;
    use crate::agent::model_connections::{NoComputeAccount, configuration::Auth};
    use std::io::{Read, Write};

    fn conn(id: &str, model: &str, managed: bool, endpoint: &str) -> ModelConnection {
        ModelConnection {
            id: id.into(),
            name: id.into(),
            endpoint: endpoint.into(),
            model: model.into(),
            auth: Auth::None,
            managed,
            ..ModelConnection::default()
        }
    }

    #[test]
    fn select_title_model_prefers_same_connection_fast_then_managed_fast_then_fallback() {
        let byok_id = "11111111-1111-4111-8111-111111111111";
        let managed_id = "22222222-2222-4222-8222-222222222222";
        let connections = vec![
            conn(byok_id, "claude-sonnet-4-5", false, "http://127.0.0.1:1/v1"),
            conn(byok_id, "claude-haiku-4-5", false, "http://127.0.0.1:1/v1"),
            conn(managed_id, "gpt-5.4", true, "https://api.example/v1"),
            conn(managed_id, "gpt-5-mini", true, "https://api.example/v1"),
        ];

        // Built-in Agent using `mc_<byok_id>/claude-sonnet-4-5` picks the fast tier on that same connection.
        let same_conn_fast = select_title_model(
            &connections,
            Some(&format!("mc_{byok_id}/claude-sonnet-4-5")),
        )
        .unwrap();
        assert_eq!(same_conn_fast.id, byok_id);
        assert_eq!(same_conn_fast.model, "claude-haiku-4-5");

        // External runtime (no preferred route) picks managed fast model first.
        let external = select_title_model(&connections, None).unwrap();
        assert!(external.managed);
        assert_eq!(external.model, "gpt-5-mini");

        // Only heavy BYOK model available -> falls back cleanly to it.
        let single = vec![conn(
            "33333333-3333-4333-8333-333333333333",
            "deepseek-r1",
            false,
            "http://127.0.0.1:1/v1",
        )];
        assert_eq!(
            select_title_model(&single, None).unwrap().model,
            "deepseek-r1"
        );

        // No ready connections -> None.
        assert!(select_title_model(&[], None).is_none());
    }

    #[test]
    fn summarize_with_connection_parses_sse_and_sanitizes_generated_title() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://127.0.0.1:{}/v1", listener.local_addr().unwrap().port());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&request);
                if let Some(split) = text.find("\r\n\r\n") {
                    let content_len = text[..split]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|v| v.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if request.len() >= split + 4 + content_len {
                        break;
                    }
                }
            }
            let sse = concat!(
                "data: {\"choices\":[{\"delta\":{\"content\":\"<think>ok</think>\\n标题：「\"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"修复深色输入框背景」\"}}]}\n\n",
                "data: [DONE]\n\n"
            );
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{sse}",
                sse.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
            stream.flush().unwrap();
        });

        let connection = conn(
            &uuid::Uuid::new_v4().to_string(),
            "qwen2.5-7b",
            false,
            &endpoint,
        );
        connection.validate().expect("test connection must validate");
        let input = TitleSummaryInput::from_turns(
            "puppyone-agent",
            "PuppyOne Agent",
            None,
            &[(
                "深色模式下输入框底色太暗了".into(),
                "我调整了 agent_theme.rs 里的 composer_surface".into(),
            )],
        );
        let messages = build_title_prompt(&input);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let title = rt.block_on(summarize_with_connection(
            &connection,
            &NoComputeAccount,
            &messages,
            "PuppyOne Agent",
            Duration::from_secs(5),
        ));
        assert_eq!(title.as_deref(), Some("修复深色输入框背景"));
        server.join().unwrap();
    }
}
