//! The Cloud's PuppyOne compute for a Server, in memory over real HTTP: the
//! public directory, model tokens (a person's and a device's), and the
//! token routes a Server spends them on (puppyone-cloud
//! `backend/src/platform/managed_ai/router.py`, `hosts/model_token.py`).
//! For tests of a Server's managed compute.
use crate::agent::storage::fake_records_cloud::{self, ReceivedRequest, SharedRecords};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The one model the directory lists.
pub const MODEL: &str = "puppyone/host-model";
/// The reservation every completion streams under.
pub const RESERVATION: &str = "5b0f7c4e-1d2a-4f3b-8c9d-0e1f2a3b4c5d";
/// What every completion answers.
pub const REPLY: &str = "Hello from PuppyOne compute.";

/// What the Cloud knows and every request it answered.
pub struct ManagedCloud {
    pub requests: Vec<ReceivedRequest>,
    /// Tokens issued, in order.
    pub issued: Vec<String>,
    /// Tokens it no longer accepts (an expired or revoked one).
    pub refused: Vec<String>,
    /// The billed account's spendable credit.
    pub available_micro_usd: i64,
    /// How long an issued token is good for, in seconds.
    pub ttl: u64,
    /// The time tokens are issued at (unix seconds); real time when unset.
    pub now: Option<u64>,
    /// The chat records API beside it (a cloud computer keeps its chats
    /// in the Cloud), when a test needs one.
    pub records: Option<SharedRecords>,
    /// A new cloud computer's one-time enrollment code, when a test hands
    /// one out (`POST /hosts/devices/enroll`).
    pub enrollment: Option<Enrollment>,
}

/// What a cloud computer's enrollment code makes its Server: the device of
/// `account`. Spent by the first key that proves it; the same key replaying
/// it gets the same answer.
#[derive(Clone, Debug, Default)]
pub struct Enrollment {
    pub code: String,
    pub account: String,
    pub device: String,
    /// The key and shared folder it was spent with.
    pub spent: Option<(String, String)>,
}
impl Default for ManagedCloud {
    fn default() -> Self {
        Self {
            requests: Vec::new(),
            issued: Vec::new(),
            refused: Vec::new(),
            available_micro_usd: 5_000_000,
            ttl: 900,
            now: None,
            records: None,
            enrollment: None,
        }
    }
}
impl ManagedCloud {
    /// The requests to `path` (without its query).
    pub fn to(&self, method: &str, path: &str) -> Vec<&ReceivedRequest> {
        self.requests
            .iter()
            .filter(|r| r.method == method && r.target.split('?').next() == Some(path))
            .collect()
    }
}

pub type SharedCloud = Arc<Mutex<ManagedCloud>>;

fn issue(cloud: &mut ManagedCloud) -> (u16, Value, Vec<(String, String)>) {
    let token = format!("pmt1.fake-{}", cloud.issued.len() + 1);
    cloud.issued.push(token.clone());
    let now = cloud.now.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
    });
    (
        200,
        json!({"token": token, "expires_at": now + cloud.ttl}),
        vec![("Cache-Control".into(), "no-store".into())],
    )
}

fn accepted(cloud: &ManagedCloud, request: &ReceivedRequest) -> bool {
    request
        .header("authorization")
        .and_then(|value| value.strip_prefix("Bearer "))
        .is_some_and(|token| {
            cloud.issued.iter().any(|t| t == token) && !cloud.refused.iter().any(|t| t == token)
        })
}

fn unauthorized() -> (u16, Value, Vec<(String, String)>) {
    (401, json!({"detail": "Invalid model token"}), vec![])
}

/// One answer: status, JSON body (or an event stream as a string), extra headers.
fn handle(cloud: &SharedCloud, request: &ReceivedRequest) -> (u16, Value, Vec<(String, String)>) {
    let mut cloud = cloud.lock().unwrap();
    let path = request
        .target
        .split('?')
        .next()
        .unwrap_or_default()
        .to_owned();
    let segments: Vec<&str> = path.trim_start_matches("/api/v1/").split('/').collect();
    match (request.method.as_str(), segments.as_slice()) {
        ("GET", ["ai", "catalog"]) => (
            200,
            json!({
                "sandbox": true,
                "trial_credit_micro_usd": 0,
                "packs": [],
                "models": [{"id": MODEL, "name": "Host model", "context_window": 200_000}],
            }),
            vec![],
        ),
        // A person's, from the App.
        ("POST", ["ai", "model-tokens"]) => {
            let person = request
                .header("authorization")
                .is_some_and(|value| value.starts_with("Bearer ") && !value.contains("pmt1."));
            if person {
                issue(&mut cloud)
            } else {
                unauthorized()
            }
        }
        // A cloud computer's own, signed with its device key.
        ("POST", ["hosts", "devices", device, "model-token"]) => {
            let signed = request.header("x-puppyone-device-id") == Some(*device)
                && request.header("x-puppyone-device-signature").is_some()
                && request.header("x-puppyone-device-owner").is_some();
            if signed {
                issue(&mut cloud)
            } else {
                unauthorized()
            }
        }
        ("GET", ["ai", "host", "balance"]) => {
            if !accepted(&cloud, request) {
                return unauthorized();
            }
            let available = cloud.available_micro_usd;
            (
                200,
                json!({
                    "balance_micro_usd": available,
                    "reserved_micro_usd": 0,
                    "available_micro_usd": available,
                    "trial_granted_micro_usd": 0,
                }),
                vec![],
            )
        }
        ("POST", ["ai", "host", "chat", "completions"]) => {
            if !accepted(&cloud, request) {
                return unauthorized();
            }
            if cloud.available_micro_usd <= 0 {
                return (
                    402,
                    json!({"error": {"code": "ai_balance_insufficient", "request_id": "req-fake"}}),
                    vec![],
                );
            }
            let chunk = json!({"choices": [{"delta": {"content": REPLY}}]});
            let done = json!({"choices": [{"delta": {}, "finish_reason": "stop"}]});
            (
                200,
                Value::String(format!("data: {chunk}\n\ndata: {done}\n\ndata: [DONE]\n\n")),
                vec![("x-puppyone-reservation-id".into(), RESERVATION.into())],
            )
        }
        // A new cloud computer's Server, proving its one-time code.
        ("POST", ["hosts", "devices", "enroll"]) => {
            let body = &request.body;
            let key = body["public_key"].as_str().unwrap_or_default().to_owned();
            let folder = body["folder_id"].as_str().unwrap_or_default().to_owned();
            match cloud.enrollment.as_mut() {
                Some(e)
                    if body["code"].as_str() == Some(e.code.as_str())
                        && e.spent.as_ref().is_none_or(|(spent, _)| *spent == key) =>
                {
                    let (_, folder) = e.spent.get_or_insert((key, folder)).clone();
                    (
                        201,
                        json!({"device_id": e.device, "owner_user_id": e.account, "folder_id": folder}),
                        vec![],
                    )
                }
                _ => (403, json!({"detail": "Host access denied"}), vec![]),
            }
        }
        _ => (
            404,
            json!({"detail": format!("no route {} {path}", request.method)}),
            vec![],
        ),
    }
}

/// Serves `cloud` on loopback; returns its origin (`http://127.0.0.1:<port>`).
pub async fn serve(cloud: SharedCloud) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let cloud = cloud.clone();
            tokio::spawn(async move {
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 4096];
                let header_end = loop {
                    let read = stream.read(&mut chunk).await.unwrap_or(0);
                    if read == 0 {
                        return;
                    }
                    buffer.extend_from_slice(&chunk[..read]);
                    if let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                        break end + 4;
                    }
                };
                let head = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
                let mut lines = head.split("\r\n");
                let mut request_line = lines.next().unwrap_or_default().split(' ');
                let method = request_line.next().unwrap_or_default().to_string();
                let target = request_line.next().unwrap_or_default().to_string();
                let mut length = 0usize;
                let mut headers = Vec::new();
                for line in lines {
                    if let Some((name, value)) = line.split_once(':') {
                        let name = name.trim().to_ascii_lowercase();
                        if name == "content-length" {
                            length = value.trim().parse().unwrap_or(0);
                        }
                        headers.push((name, value.trim().to_string()));
                    }
                }
                while buffer.len() < header_end + length {
                    let read = stream.read(&mut chunk).await.unwrap_or(0);
                    if read == 0 {
                        break;
                    }
                    buffer.extend_from_slice(&chunk[..read]);
                }
                let body = &buffer[header_end..(header_end + length).min(buffer.len())];
                let request = ReceivedRequest {
                    method,
                    target,
                    headers,
                    body: serde_json::from_slice(body).unwrap_or(Value::Null),
                };
                let records = cloud.lock().unwrap().records.clone();
                cloud.lock().unwrap().requests.push(request.clone());
                let records_route = request
                    .target
                    .split('?')
                    .next()
                    .unwrap_or("")
                    .contains("/chat-records/");
                let (status, answer, extra) = match records {
                    Some(records) if records_route => {
                        let (status, answer) = fake_records_cloud::handle(
                            &records,
                            &request.method,
                            &request.target,
                            body,
                        );
                        (status, answer, vec![])
                    }
                    _ => handle(&cloud, &request),
                };
                let (content_type, text) = match &answer {
                    Value::String(events) => ("text/event-stream", events.clone()),
                    Value::Null => ("application/json", String::new()),
                    other => ("application/json", other.to_string()),
                };
                let mut response = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
                    text.len()
                );
                for (name, value) in extra {
                    response.push_str(&format!("{name}: {value}\r\n"));
                }
                response.push_str("\r\n");
                response.push_str(&text);
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}
