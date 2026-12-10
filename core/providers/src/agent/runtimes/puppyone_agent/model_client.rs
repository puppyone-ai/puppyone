//! Bounded OpenAI-compatible Chat Completions stream, with no redirect or hidden retry.
use super::configuration::ModelConnection;
use super::wire::{ChatCompletionChunk, StreamErrorPayload};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::collections::BTreeMap;
#[derive(Default)]
pub struct Completion {
    pub text: String,
    pub reasoning: String,
    /// Structured provider reasoning entries (e.g. OpenRouter `reasoning_details`),
    /// preserved for multi-turn tool-call replay alongside `reasoning`.
    pub reasoning_details: Option<Vec<Value>>,
    pub calls: Vec<Value>,
    pub usage: Value,
}
impl Completion {
    pub fn message(&self) -> Value {
        let mut v = json!({"role":"assistant","content":self.text});
        if !self.calls.is_empty() {
            v["tool_calls"] = json!(self.calls);
        }
        if let Some(details) = &self.reasoning_details
            && !details.is_empty()
        {
            v["reasoning_details"] = Value::Array(details.clone());
        } else if !self.reasoning.is_empty() {
            v["reasoning_content"] = Value::from(self.reasoning.clone());
        }
        v
    }
}
pub async fn complete(
    connection: &ModelConnection,
    account: &dyn crate::agent::model_connections::ComputeAccount,
    context: &[Value],
    tool_schema: Value,
    delta: impl FnMut(&str, &str),
) -> Result<Completion, String> {
    complete_with_cancel(connection, account, context, tool_schema, None, delta).await
}

pub async fn complete_with_cancel(
    connection: &ModelConnection,
    account: &dyn crate::agent::model_connections::ComputeAccount,
    context: &[Value],
    tool_schema: Value,
    lease_cancel: Option<crate::cloud::auth::Cancellation>,
    delta: impl FnMut(&str, &str),
) -> Result<Completion, String> {
    let body = json!({"model":connection.model,"messages":context,"tools":tool_schema,"stream":true,"stream_options":{"include_usage":true}});
    stream_body(
        connection,
        account,
        body,
        std::time::Duration::from_secs(300),
        lease_cancel,
        delta,
    )
    .await
}

/// Lightweight zero-tool bounded text completion (used by background tasks
/// such as conversation title summarization) with a strict request timeout.
/// Omits `tools`, `temperature`, and `max_tokens` so every OpenAI-compatible
/// and reasoning-family endpoint (GPT-5/o3/DeepSeek/Ollama/Managed) accepts it.
pub async fn complete_text(
    connection: &ModelConnection,
    account: &dyn crate::agent::model_connections::ComputeAccount,
    context: &[Value],
    timeout: std::time::Duration,
) -> Result<Completion, String> {
    let body = json!({
        "model": connection.model,
        "messages": context,
        "stream": true,
    });
    tokio::time::timeout(
        timeout,
        stream_body(connection, account, body, timeout, None, |_, _| {}),
    )
    .await
    .map_err(|_| "Model text completion timed out.".to_owned())?
}

async fn stream_body(
    connection: &ModelConnection,
    account: &dyn crate::agent::model_connections::ComputeAccount,
    body: Value,
    timeout: std::time::Duration,
    lease_cancel: Option<crate::cloud::auth::Cancellation>,
    mut delta: impl FnMut(&str, &str),
) -> Result<Completion, String> {
    if lease_cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
        return Err("Model connection: LEASE_REVOKED".into());
    }
    connection.validate()?;
    if connection.managed {
        return complete_managed(account, body, lease_cancel, delta).await;
    }
    let mut request = crate::platform::proxy::system(reqwest::Client::builder())
        .redirect_policy(reqwest::redirect::Policy::none())
        .connect_timeout(std::time::Duration::from_secs(15).min(timeout))
        .timeout(timeout)
        .build()
        .map_err(|_| "Cannot initialize model client")?
        .post(format!(
            "{}/chat/completions",
            connection.endpoint.trim_end_matches('/')
        ));
    let secret = connection.credential()?;
    if let Some(secret) = &secret {
        request = request.bearer_auth(secret);
    }
    let response = match lease_cancel.as_ref() {
        Some(cancel) => tokio::select! {
            _ = cancel.cancelled() => return Err("Model connection: LEASE_REVOKED".into()),
            res = request.json(&body).send() => res,
        },
        None => request.json(&body).send().await,
    }
    .map_err(
        |_| "Model request failed before a response. Check the configured endpoint and connection.",
    )?;
    if !response.status().is_success() {
        return Err(format!(
            "Model endpoint returned HTTP {}. Check its availability, model and credential.",
            response.status().as_u16()
        ));
    }
    let mut stream = response.bytes_stream();
    let mut parser = Parser::default();
    let mut redactor = Redactor::new(secret.as_deref());
    let mut done = false;
    loop {
        let next = match lease_cancel.as_ref() {
            Some(cancel) => tokio::select! {
                _ = cancel.cancelled() => return Err("Model connection: LEASE_REVOKED".into()),
                item = stream.next() => item,
            },
            None => stream.next().await,
        };
        let Some(chunk) = next else {
            break;
        };
        let chunk =
            chunk.map_err(|_| "Model stream was interrupted; the request was not replayed")?;
        if parser.feed(&redactor.feed(&chunk), &mut delta)? {
            done = true;
            break;
        }
    }
    if !done {
        parser.feed(&redactor.finish(), &mut delta)?;
    }
    parser.finish()
}

/// `redactModelResponse`: the connection's own key, echoed by a provider,
/// is replaced before the stream is parsed, shown or kept — also when the
/// echo is split across network chunks. Bytes that could begin the key wait
/// for the next chunk.
struct Redactor {
    secret: Vec<u8>,
    held: Vec<u8>,
}
impl Redactor {
    fn new(secret: Option<&str>) -> Self {
        Self {
            secret: secret.unwrap_or_default().as_bytes().to_vec(),
            held: Vec::new(),
        }
    }
    fn feed(&mut self, chunk: &[u8]) -> Vec<u8> {
        if self.secret.is_empty() {
            return chunk.to_vec();
        }
        self.held.extend_from_slice(chunk);
        let mut out = Vec::with_capacity(self.held.len());
        let mut at = 0;
        while let Some(found) = self.held[at..]
            .windows(self.secret.len())
            .position(|w| w == self.secret.as_slice())
        {
            out.extend_from_slice(&self.held[at..at + found]);
            out.extend_from_slice(b"[redacted]");
            at += found + self.secret.len();
        }
        let keep = (self.secret.len() - 1).min(self.held.len() - at);
        let end = self.held.len() - keep;
        out.extend_from_slice(&self.held[at..end]);
        self.held.drain(..end);
        out
    }
    fn finish(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.held)
    }
}

/// PuppyOne compute (`openAgentStream`): the signed-in account's broker
/// sends the request once; its stream feeds the same parser. A lost
/// response is not replayed — it may already have been charged.
/// The largest managed request sent (`512 KiB`, the product's proxy).
const MANAGED_REQUEST_LIMIT: usize = 512 * 1024;

async fn complete_managed(
    account: &dyn crate::agent::model_connections::ComputeAccount,
    body: Value,
    lease_cancel: Option<crate::cloud::auth::Cancellation>,
    mut delta: impl FnMut(&str, &str),
) -> Result<Completion, String> {
    let request_id = uuid::Uuid::new_v4().to_string();
    // `ai_request_too_large`: answered here, never sent.
    if serde_json::to_vec(&body).map_or(true, |b| b.len() > MANAGED_REQUEST_LIMIT) {
        return Err(format!(
            "This conversation is too large. Start a new conversation. Reference: {request_id}"
        ));
    }
    if let Some((access, binding)) = account.host() {
        return complete_host(account, access, binding, body, request_id, lease_cancel, delta).await;
    }
    let (broker, binding) = account.current().ok_or_else(|| {
        crate::localization::t("settings.account.signedOutDetailCompute").to_owned()
    })?;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Result<ManagedStreamItem, String>>();
    let cancel = crate::cloud::auth::Cancellation::default();
    let guard = cancel.clone();
    let lease_for_worker = lease_cancel.clone();
    let binding_for_reservation = binding.clone();
    std::thread::spawn(move || {
        let sink_tx = tx.clone();
        let model = body["model"].as_str().unwrap_or_default().to_owned();
        if lease_for_worker.as_ref().is_some_and(|c| c.is_cancelled()) {
            let _ = tx.send(Err("Model connection: LEASE_REVOKED".to_owned()));
            return;
        }
        let result = broker.completion(&binding, &body, &request_id, &cancel, &mut |event| {
            if lease_for_worker.as_ref().is_some_and(|c| c.is_cancelled()) {
                return Err(crate::cloud::auth::Error::Cancelled);
            }
            match event {
                // Its receipt is read after the wallet refreshes.
                crate::cloud::auth::StreamEvent::Reservation(id) => {
                    crate::cloud::auth::reservation::note(&binding, id, &model);
                    let _ = sink_tx.send(Ok(ManagedStreamItem::Reservation(
                        id.to_owned(),
                        model.clone(),
                    )));
                }
                crate::cloud::auth::StreamEvent::Data(bytes) => {
                    if sink_tx
                        .send(Ok(ManagedStreamItem::Data(bytes.to_vec())))
                        .is_err()
                    {
                        return Err(crate::cloud::auth::Error::Cancelled);
                    }
                }
                crate::cloud::auth::StreamEvent::Connected => {}
            }
            Ok(())
        });
        if let Err(error) = result {
            let msg = if lease_for_worker.as_ref().is_some_and(|c| c.is_cancelled()) {
                "Model connection: LEASE_REVOKED".to_owned()
            } else {
                managed_refusal(error)
            };
            let _ = tx.send(Err(msg));
        }
    });
    // Dropping the turn cancels the request and notifies the wallet to refresh
    // balance & settled usage receipt.
    struct Stop<'a> {
        cancel: crate::cloud::auth::Cancellation,
        account: &'a dyn crate::agent::model_connections::ComputeAccount,
    }
    impl Drop for Stop<'_> {
        fn drop(&mut self) {
            self.cancel.cancel();
            self.account.on_inference_finished();
        }
    }
    let _stop = Stop {
        cancel: guard.clone(),
        account,
    };
    let mut parser = Parser::default();
    loop {
        let next = match lease_cancel.as_ref() {
            Some(lease) => tokio::select! {
                _ = lease.cancelled() => {
                    guard.cancel();
                    return Err("Model connection: LEASE_REVOKED".into());
                }
                item = rx.recv() => item,
            },
            None => rx.recv().await,
        };
        let Some(item) = next else {
            break;
        };
        match item? {
            ManagedStreamItem::Reservation(id, model) => {
                account.note_reservation(&binding_for_reservation, &id, &model);
            }
            ManagedStreamItem::Data(chunk) => {
                if parser.feed(&chunk, &mut delta)? {
                    break;
                }
            }
        }
    }
    parser.finish()
}

/// The most of a refusal's body that is read.
const REFUSAL_BYTES: usize = 64 * 1024;

/// A PuppyOne Host's turn (ADR-025 C): the same request on the token
/// route, sent with the Host's model token, never a person's credential. A
/// refused token is replaced once (a request refused for its token was
/// never charged); nothing else is replayed.
async fn complete_host(
    account: &dyn crate::agent::model_connections::ComputeAccount,
    access: std::sync::Arc<crate::agent::model_connections::host_access::HostAccess>,
    binding: crate::cloud::auth::model::Binding,
    body: Value,
    request_id: String,
    lease_cancel: Option<crate::cloud::auth::Cancellation>,
    mut delta: impl FnMut(&str, &str),
) -> Result<Completion, String> {
    use std::time::Duration;
    // However the turn ends, the wallet reads the balance and receipt again.
    struct Finished<'a>(&'a dyn crate::agent::model_connections::ComputeAccount);
    impl Drop for Finished<'_> {
        fn drop(&mut self) {
            self.0.on_inference_finished();
        }
    }
    let revoked = || "Model connection: LEASE_REVOKED".to_owned();
    let unfinished =
        || "PuppyOne compute did not complete the request; it was not replayed".to_owned();
    let url = format!("{}/ai/host/chat/completions", binding.environment.api());
    let model = body["model"].as_str().unwrap_or_default().to_owned();
    let _finished = Finished(account);
    let send = async {
        let mut renewed = false;
        loop {
            let token = access.token(&binding).await.map_err(|_| {
                crate::localization::t("settings.account.signedOutDetailCompute").to_owned()
            })?;
            let request = access
                .client()
                .post(&url)
                .bearer_auth(&token)
                .header("Idempotency-Key", &request_id)
                .header("X-Request-Id", &request_id)
                .json(&body)
                .timeout(Duration::from_secs(210));
            let response = tokio::time::timeout(Duration::from_secs(30), request.send())
                .await
                .map_err(|_| unfinished())?
                .map_err(|_| unfinished())?;
            if response.status() == reqwest::StatusCode::UNAUTHORIZED && !renewed {
                access.forget(&token).await;
                renewed = true;
                continue;
            }
            return Ok::<_, String>(response);
        }
    };
    let response = match lease_cancel.as_ref() {
        Some(lease) => tokio::select! {
            _ = lease.cancelled() => return Err(revoked()),
            response = send => response,
        },
        None => send.await,
    }?;
    let status = response.status().as_u16();
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .filter(|v| v.len() <= 128)
            .map(str::to_owned)
    };
    let (reference, reservation) = (header("x-request-id"), header("x-puppyone-reservation-id"));
    let mut stream = response.bytes_stream();
    if status != 200 {
        // The refusal's reviewed code and reference say why.
        let mut bytes = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(Ok(part)) = stream.next().await {
                bytes.extend_from_slice(&part);
                if bytes.len() > REFUSAL_BYTES {
                    bytes.clear();
                    break;
                }
            }
        })
        .await;
        let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        return Err(managed_refusal(crate::cloud::auth::completion_refusal(
            status,
            &value,
            reference.as_deref(),
        )));
    }
    if let Some(reservation) = reservation {
        account.note_reservation(&binding, &reservation, &model);
    }
    let mut parser = Parser::default();
    loop {
        let next = tokio::time::timeout(Duration::from_secs(120), stream.next());
        let item = match lease_cancel.as_ref() {
            Some(lease) => tokio::select! {
                _ = lease.cancelled() => return Err(revoked()),
                item = next => item,
            },
            None => next.await,
        };
        let Some(chunk) = item.map_err(|_| unfinished())? else {
            break;
        };
        if parser.feed(&chunk.map_err(|_| unfinished())?, &mut delta)? {
            break;
        }
    }
    parser.finish()
}

enum ManagedStreamItem {
    Reservation(String, String),
    Data(Vec<u8>),
}

/// What a refused managed request says: the service's reviewed code as
/// words, and its reference, never the service's own prose.
fn managed_refusal(error: crate::cloud::auth::Error) -> String {
    use crate::cloud::auth::Error;
    let (code, reference) = match error {
        Error::Cancelled => return "Turn stopped".to_owned(),
        Error::Response(_, Some(code), diagnostic) if code.starts_with("ai_") => {
            (code, diagnostic.request_id)
        }
        Error::Http(402) | Error::Response(402, _, _) => {
            return crate::localization::t("agent.compute.paymentUnavailable").to_owned();
        }
        _ => {
            return "PuppyOne compute did not complete the request; it was not replayed".to_owned();
        }
    };
    let words = match code {
        "ai_request_invalid" => "The Agent request is not valid.",
        "ai_request_too_large" => "This conversation is too large. Start a new conversation.",
        "ai_context_limit" => {
            "This conversation is longer than the model can read. Start a new conversation."
        }
        "ai_model_unavailable" | "ai_route_unavailable" => "Select an available Agent model.",
        "ai_balance_insufficient" => "Add credit to use this model.",
        "ai_rate_limited" => "PuppyOne compute is busy. Try again shortly.",
        "ai_access_denied" | "ai_authentication_required" => {
            "Sign in again to use PuppyOne compute."
        }
        "ai_provider_unavailable" | "ai_provider_unconfigured" => {
            "The model provider is temporarily unavailable. Try again shortly."
        }
        _ => "PuppyOne compute could not answer the request.",
    };
    match reference {
        Some(reference) => format!("{words} Reference: {}", reference.as_str()),
        None => words.to_owned(),
    }
}

/// The bounded OpenAI Chat Completions event stream.
#[derive(Default)]
struct Parser {
    buffer: Vec<u8>,
    result: Completion,
    calls: BTreeMap<usize, Value>,
    done: bool,
    total: usize,
}
impl Parser {
    /// `Ok(true)` once the stream sent `[DONE]`.
    fn feed(&mut self, chunk: &[u8], delta: &mut impl FnMut(&str, &str)) -> Result<bool, String> {
        self.total += chunk.len();
        if self.total > 16 * 1024 * 1024 {
            return Err("Model output exceeded the turn limit".into());
        }
        self.buffer.extend_from_slice(chunk);
        if self.buffer.len() > 2 * 1024 * 1024 {
            return Err("Model event exceeded its frame limit".into());
        }
        while let Some(end) = self.buffer.iter().position(|c| *c == b'\n') {
            let line = self.buffer.drain(..=end).collect::<Vec<_>>();
            let line = std::str::from_utf8(&line)
                .map_err(|_| "Invalid UTF-8 model stream")?
                .trim();
            let Some(data) = line.strip_prefix("data:").map(str::trim) else {
                continue;
            };
            if data == "[DONE]" {
                self.done = true;
                return Ok(true);
            }
            if data.is_empty() {
                continue;
            }
            let mut chunk = ChatCompletionChunk::from_sse_json(data)
                .map_err(|_| "Malformed model stream event")?;
            if let Some(error) = chunk.error.as_ref() {
                return Err(stream_error_message(error));
            }
            if let Some(usage) = chunk.usage.take() {
                self.result.usage = usage;
            }
            let Some(d) = chunk.first_delta() else {
                continue;
            };
            if let Some(content) = d.content.as_ref() {
                for segment in content.text_segments() {
                    self.result.text.push_str(segment);
                    delta("text", segment);
                }
            }
            let mut streamed_reasoning = false;
            if let Some(t) = d.reasoning_text() {
                self.result.reasoning.push_str(t);
                delta("reasoning", t);
                streamed_reasoning = true;
            }
            if let Some(details) = d.reasoning_details.as_deref() {
                let target = self.result.reasoning_details.get_or_insert_with(Vec::new);
                for item in details {
                    merge_reasoning_detail(target, item);
                    if !streamed_reasoning
                        && let Some(t) = item["text"]
                            .as_str()
                            .or_else(|| item["summary"].as_str())
                            .filter(|t| !t.is_empty())
                    {
                        self.result.reasoning.push_str(t);
                        delta("reasoning", t);
                    }
                }
            }
            for call in d.tool_calls.as_deref().into_iter().flatten() {
                let index = call.index.ok_or("Tool call has no stream index")? as usize;
                if index >= 32 {
                    return Err("Too many tool calls in one model response".into());
                }
                let entry = self.calls.entry(index).or_insert_with(
                    || json!({"id":"","type":"function","function":{"name":"","arguments":""}}),
                );
                if let Some(t) = call.id.as_deref() {
                    let mut value = entry["id"].as_str().unwrap_or("").to_owned();
                    value.push_str(t);
                    entry["id"] = json!(value);
                }
                if let Some(function) = call.function.as_ref() {
                    if let Some(t) = function.name.as_deref() {
                        let mut value = entry["function"]["name"].as_str().unwrap_or("").to_owned();
                        value.push_str(t);
                        entry["function"]["name"] = json!(value);
                    }
                    if let Some(t) = function.arguments.as_deref() {
                        let mut value = entry["function"]["arguments"]
                            .as_str()
                            .unwrap_or("")
                            .to_owned();
                        value.push_str(t);
                        entry["function"]["arguments"] = json!(value);
                    }
                }
            }
        }
        Ok(false)
    }
    fn finish(mut self) -> Result<Completion, String> {
        if !self.done {
            return Err(
                "Model stream ended without a completion receipt; nothing was replayed".into(),
            );
        }
        self.result.calls = std::mem::take(&mut self.calls).into_values().collect();
        let mut ids = std::collections::HashSet::new();
        for call in &self.result.calls {
            let id = call["id"].as_str().unwrap_or("");
            if id.is_empty() || !ids.insert(id) {
                return Err("Model returned ambiguous tool identities".into());
            }
        }
        Ok(self.result)
    }
}

/// Formats an SSE `{"error": ...}` payload into a bounded user-readable error.
fn stream_error_message(error: &StreamErrorPayload) -> String {
    if let Some(code) = error.code() {
        let words = match code {
            "ai_usage_pending" => {
                "The model request was interrupted. Balance will refresh after usage is reconciled."
            }
            "ai_provider_unavailable" => {
                "The model provider is temporarily unavailable. Try again shortly."
            }
            "ai_balance_insufficient" => "Add credit to use this model.",
            "ai_rate_limited" => "PuppyOne compute is busy. Try again shortly.",
            _ => "",
        };
        if !words.is_empty() {
            return words.to_owned();
        }
    }
    if let Some(msg) = error.message().map(str::trim).filter(|s| !s.is_empty()) {
        return crate::text::head16(msg, 300).to_owned();
    }
    "The model endpoint reported an inference error".into()
}

/// Accumulates streamed OpenRouter `reasoning_details` chunks by `(type, id, index)`.
fn merge_reasoning_detail(target: &mut Vec<Value>, item: &Value) {
    let kind = item["type"].as_str().unwrap_or_default();
    let id = item.get("id").and_then(Value::as_str);
    let index = item.get("index").and_then(Value::as_u64);
    if let Some(existing) = target.iter_mut().find(|entry| {
        entry["type"].as_str().unwrap_or_default() == kind
            && entry.get("id").and_then(Value::as_str) == id
            && entry.get("index").and_then(Value::as_u64) == index
    }) {
        match kind {
            "reasoning.text" => {
                if let Some(t) = item["text"].as_str() {
                    let mut s = existing["text"].as_str().unwrap_or("").to_owned();
                    s.push_str(t);
                    existing["text"] = Value::from(s);
                }
                if let Some(sig) = item["signature"].as_str() {
                    existing["signature"] = Value::from(sig);
                }
                return;
            }
            "reasoning.summary" => {
                if let Some(t) = item["summary"].as_str() {
                    let mut s = existing["summary"].as_str().unwrap_or("").to_owned();
                    s.push_str(t);
                    existing["summary"] = Value::from(s);
                }
                return;
            }
            "reasoning.encrypted" => {
                if let Some(d) = item["data"].as_str() {
                    let mut s = existing["data"].as_str().unwrap_or("").to_owned();
                    s.push_str(d);
                    existing["data"] = Value::from(s);
                }
                return;
            }
            _ => {}
        }
    }
    target.push(item.clone());
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn the_stream_parser_assembles_text_and_tool_calls_across_chunks() {
        let mut parser = Parser::default();
        let mut deltas = vec![];
        let mut sink = |kind: &str, text: &str| deltas.push((kind.to_owned(), text.to_owned()));
        let events = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"lo\",\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"read\",\"arguments\":\"{}\"}}]}}]}\n",
            "data: [DONE]\n"
        );
        let (a, b) = events.split_at(30);
        assert!(!parser.feed(a.as_bytes(), &mut sink).unwrap());
        assert!(parser.feed(b.as_bytes(), &mut sink).unwrap());
        let completion = parser.finish().unwrap();
        assert_eq!(completion.text, "Hello");
        assert_eq!(completion.calls.len(), 1);
        assert_eq!(deltas.len(), 2);
        // No receipt: nothing is assumed.
        assert!(Parser::default().finish().is_err());
    }

    /// `managedConnection.test.mjs` #17 (`returns a readable local protocol
    /// error for invalid input`, the oversized body): a managed request
    /// over 512 KiB is answered here with its reference, before any
    /// account or network is asked.
    #[test]
    fn an_oversized_managed_request_is_refused_before_it_is_sent() {
        struct Asked(std::sync::atomic::AtomicBool);
        impl crate::agent::model_connections::ComputeAccount for Asked {
            fn current(
                &self,
            ) -> Option<(
                std::sync::Arc<crate::cloud::auth::Broker>,
                crate::cloud::auth::model::Binding,
            )> {
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
                None
            }
        }
        let asked = Asked(Default::default());
        let body = json!({"model": "test/model", "messages": [{"role": "user", "content": "x".repeat(524_289)}]});
        let error =
            futures_util::FutureExt::now_or_never(complete_managed(&asked, body, None, |_, _| {}))
                .unwrap()
                .err()
                .unwrap();
        let reference = error
            .strip_prefix("This conversation is too large. Start a new conversation. Reference: ")
            .unwrap();
        assert!(uuid::Uuid::parse_str(reference).is_ok(), "{error}");
        assert!(
            !asked.0.load(std::sync::atomic::Ordering::SeqCst),
            "nothing asked"
        );
        // Within the limit, the account is asked.
        let small = json!({"model": "test/model", "messages": []});
        let _ =
            futures_util::FutureExt::now_or_never(complete_managed(&asked, small, None, |_, _| {}));
        assert!(asked.0.load(std::sync::atomic::Ordering::SeqCst));
    }

    /// #15 at the model client: the reviewed refusal reads as words with
    /// its reference; prose and unknown codes never surface.
    #[test]
    fn a_reviewed_refusal_reads_as_words_with_its_reference() {
        use crate::cloud::auth::{
            Error,
            model::{Diagnostic, RequestId},
        };
        let refused = |code, reference: Option<&str>| {
            managed_refusal(Error::Response(
                422,
                Some(code),
                Diagnostic {
                    retryable: None,
                    request_id: reference.and_then(RequestId::parse),
                    stage: None,
                },
            ))
        };
        assert_eq!(
            refused("ai_request_invalid", Some("reference-123")),
            "The Agent request is not valid. Reference: reference-123"
        );
        assert_eq!(
            refused("ai_model_unavailable", None),
            "Select an available Agent model."
        );
        assert_eq!(
            refused("ai_usage_pending", Some("r-1")),
            "PuppyOne compute could not answer the request. Reference: r-1"
        );
        // HTTP 402 with an explicit `ai_*` code (such as `ai_balance_insufficient`)
        // must surface the reviewed AI message and reference, never the generic 402 fallback.
        assert_eq!(
            managed_refusal(Error::Response(
                402,
                Some("ai_balance_insufficient"),
                Diagnostic {
                    retryable: None,
                    request_id: RequestId::parse("ref-402"),
                    stage: None,
                },
            )),
            "Add credit to use this model. Reference: ref-402"
        );
        assert_eq!(
            managed_refusal(Error::Unavailable),
            "PuppyOne compute did not complete the request; it was not replayed"
        );
    }

    /// `redacts split provider echoes before native persistence, preserving
    /// Unicode`: one byte at a time, the key never reaches the parser.
    #[test]
    fn an_echoed_key_is_redacted_even_one_byte_at_a_time() {
        let text = "data: {\"choices\":[{\"delta\":{\"content\":\"中文😀 synthetic-private-key done\"}}]}\n\ndata: [DONE]\n";
        let mut redactor = Redactor::new(Some("synthetic-private-key"));
        let mut out = Vec::new();
        for byte in text.as_bytes() {
            out.extend(redactor.feed(std::slice::from_ref(byte)));
        }
        out.extend(redactor.finish());
        assert_eq!(
            String::from_utf8(out.clone()).unwrap(),
            text.replace("synthetic-private-key", "[redacted]")
        );
        let mut parser = Parser::default();
        let mut shown = String::new();
        let mut sink = |_: &str, text: &str| shown.push_str(text);
        assert!(parser.feed(&out, &mut sink).unwrap());
        assert_eq!(shown, "中文😀 [redacted] done");
        assert_eq!(parser.finish().unwrap().text, "中文😀 [redacted] done");
        // Without a key the stream passes through untouched.
        assert_eq!(Redactor::new(None).feed(b"abc"), b"abc");
    }

    #[test]
    fn parser_ignores_null_error_surfaces_stream_error_and_parses_reasoning_dialects() {
        let mut parser = Parser::default();
        let mut deltas = vec![];
        let mut sink = |kind: &str, text: &str| deltas.push((kind.to_owned(), text.to_owned()));
        let events = concat!(
            "data: {\"error\":null,\"choices\":[{\"delta\":{\"reasoning\":\"step 1 \"}}]}\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_details\":[{\"type\":\"reasoning.text\",\"id\":\"r1\",\"index\":0,\"text\":\"step 2\"}]}}]}\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_details\":[{\"type\":\"reasoning.text\",\"id\":\"r1\",\"index\":0,\"text\":\" done\",\"signature\":\"sig1\"}]}}]}\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Answer\"}}]}\n",
            "data: [DONE]\n"
        );
        assert!(parser.feed(events.as_bytes(), &mut sink).unwrap());
        let completion = parser.finish().unwrap();
        assert_eq!(completion.text, "Answer");
        assert_eq!(completion.reasoning, "step 1 step 2 done");
        let details = completion.reasoning_details.as_ref().unwrap();
        assert_eq!(details.len(), 1);
        assert_eq!(details[0]["text"], "step 2 done");
        assert_eq!(details[0]["signature"], "sig1");
        assert_eq!(
            completion.message()["reasoning_details"][0]["signature"],
            "sig1"
        );

        let mut err_parser = Parser::default();
        let err = err_parser
            .feed(
                b"data: {\"error\":{\"code\":\"ai_usage_pending\",\"message\":\"interrupted\"}}\n",
                &mut |_, _| {},
            )
            .unwrap_err();
        assert!(
            err.contains("interrupted") || err.contains("reconciled"),
            "{err}"
        );
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;

    #[test]
    fn complete_with_cancel_aborts_active_http_stream_immediately() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let (hold_tx, hold_rx) = tokio::sync::oneshot::channel::<()>();
            let server = tokio::spawn(async move {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let head = concat!(
                    "HTTP/1.1 200 OK\r\n",
                    "content-type: text/event-stream\r\n",
                    "transfer-encoding: chunked\r\n",
                    "connection: keep-alive\r\n\r\n"
                );
                let chunk = "data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n";
                let framed = format!("{:x}\r\n{chunk}\r\n", chunk.len());
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(framed.as_bytes()).await;
                let _ = sock.flush().await;
                // Keep stream open indefinitely until the test finishes.
                let _ = hold_rx.await;
            });

            let conn = ModelConnection {
                id: uuid::Uuid::new_v4().to_string(),
                name: "Loopback".into(),
                endpoint: format!("http://127.0.0.1:{port}/v1"),
                model: "test-model".into(),
                ..Default::default()
            };
            let cancel = crate::cloud::auth::Cancellation::default();
            let trigger = cancel.clone();
            let mut seen = String::new();
            let started = std::time::Instant::now();
            let result = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                complete_with_cancel(
                    &conn,
                    &crate::agent::model_connections::NoComputeAccount,
                    &[json!({"role": "user", "content": "hi"})],
                    json!([]),
                    Some(cancel),
                    |kind, text| {
                        if kind == "text" {
                            seen.push_str(text);
                            trigger.cancel();
                        }
                    },
                ),
            )
            .await
            .expect("cancelled stream must abort promptly, not wait for HTTP timeout");
            let err = match result {
                Ok(_) => panic!("expected LEASE_REVOKED error"),
                Err(err) => err,
            };
            assert_eq!(seen, "partial");
            assert!(err.contains("LEASE_REVOKED"), "{err}");
            assert!(started.elapsed() < std::time::Duration::from_secs(3));
            let _ = hold_tx.send(());
            let _ = server.await;
        });
    }
}
