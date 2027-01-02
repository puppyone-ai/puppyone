//! The Cloud's chat records API in memory, over real HTTP: the contract the
//! Cloud's `/hosts/devices/<device>/chat-records` implements (puppyone-cloud
//! `backend/src/platform/devices/sessions/chat_records.py`), for tests of the records
//! client and of a Server that keeps its records in the Cloud.
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// One request the Cloud received.
#[derive(Clone, Debug)]
pub struct ReceivedRequest {
    pub method: String,
    /// The path with its query, as sent.
    pub target: String,
    /// Header names in lower case.
    pub headers: Vec<(String, String)>,
    /// The JSON body (`Null` when there is none).
    pub body: Value,
}

impl ReceivedRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// What the Cloud keeps: each session's row and its events, and every
/// request it answered.
#[derive(Default)]
pub struct CloudRecords {
    pub sessions: BTreeMap<String, (Value, Vec<Value>)>,
    pub requests: Vec<ReceivedRequest>,
    pub drop_next_append_ack: bool,
}

pub type SharedRecords = Arc<Mutex<CloudRecords>>;

fn answer(status: u16, body: Value) -> (u16, Value) {
    (status, body)
}

fn query_of(target: &str) -> (String, BTreeMap<String, String>) {
    let url = reqwest::Url::parse(&format!("http://x{target}")).unwrap();
    let query = url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let segments: Vec<String> = url
        .path_segments()
        .unwrap()
        .map(|s| {
            url::form_urlencoded::parse(format!("x={}", s.replace('+', "%2B")).as_bytes())
                .next()
                .unwrap()
                .1
                .into_owned()
        })
        .collect();
    (segments.join("\n"), query)
}

fn visible(row: &Value) -> bool {
    row["deleted_at"].is_null()
}

fn apply_patch(row: &mut Value, patch: &Value) {
    for (key, value) in patch.as_object().into_iter().flatten() {
        if key == "sandboxed" {
            // Raised, never lowered.
            if value == &json!(true) {
                row["sandboxed"] = json!(true);
            }
            continue;
        }
        row[key] = value.clone();
    }
}

/// One request against the records, as the Cloud answers it (also for a
/// fake Cloud that serves other routes beside them).
pub fn handle(records: &SharedRecords, method: &str, target: &str, body: &[u8]) -> (u16, Value) {
    let (path, query) = query_of(target);
    let parts: Vec<&str> = path.split('\n').collect();
    let base = parts.iter().position(|p| *p == "chat-records").unwrap() + 1;
    let route: Vec<&str> = parts[base..].to_vec();
    let body: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let mut records = records.lock().unwrap();
    let rooted = |row: &Value| {
        query
            .get("workspace_root")
            .is_none_or(|root| row["workspace_root"] == json!(root))
    };
    match (method, route.as_slice()) {
        ("PUT", ["sessions", id]) => {
            records
                .sessions
                .entry(id.to_string())
                .or_insert_with(|| (body.clone(), vec![]));
            answer(200, records.sessions[*id].0.clone())
        }
        ("PATCH", ["sessions", id]) => match records.sessions.get_mut(*id) {
            Some((row, _)) => {
                apply_patch(row, &body);
                answer(200, row.clone())
            }
            None => answer(404, json!({"detail": "Unknown chat session"})),
        },
        ("POST", ["sessions", id, "events"]) => {
            let Some((row, events)) = records.sessions.get_mut(*id) else {
                return answer(404, json!({"detail": "Unknown chat session"}));
            };
            let start = body["start_sequence"].as_i64().unwrap();
            let last = row["last_sequence"].as_i64().unwrap();
            let incoming = body["events"].as_array().cloned().unwrap_or_default();
            if start < 1 || (!incoming.is_empty() && start > last + 1) {
                return answer(409, json!({"detail": format!("expected {}, got {start}", last + 1)}));
            }
            let mut new_last = last;
            for (offset, event) in incoming.iter().enumerate() {
                let sequence = start + offset as i64;
                let mut stored = event.clone();
                stored["sequence"] = json!(sequence);
                if sequence <= last {
                    if events[(sequence - 1) as usize] != stored {
                        return answer(409, json!({"detail": format!("sequence {sequence} differs")}));
                    }
                    continue;
                }
                row["updated_at"] = event["emitted_at"].clone();
                events.push(stored);
                new_last = sequence;
            }
            row["last_sequence"] = json!(new_last);
            if let Some(patch) = body.get("session_patch").filter(|p| p.is_object()) {
                apply_patch(row, patch);
            }
            answer(200, json!({"last_sequence": new_last}))
        }
        ("GET", ["sessions", id]) => match records.sessions.get(*id) {
            Some((row, _)) if visible(row) && rooted(row) => answer(200, row.clone()),
            _ => answer(404, json!({"detail": "not found"})),
        },
        ("GET", ["sessions", id, "events"]) => match records.sessions.get(*id) {
            Some((row, events)) if visible(row) && rooted(row) => {
                answer(200, json!({"session": row, "events": events}))
            }
            _ => answer(404, json!({"detail": "not found"})),
        },
        ("GET", ["sessions"]) => {
            let flag = |name: &str| query.get(name).is_some_and(|v| v == "true");
            let mut rows: Vec<Value> = records
                .sessions
                .values()
                .map(|(row, _)| row.clone())
                .filter(|row| flag("include_deleted") || visible(row))
                .filter(|row| flag("include_archived") || row["archived_at"].is_null())
                .filter(|row| rooted(row))
                .filter(|row| {
                    query
                        .get("provider_id")
                        .is_none_or(|p| row["provider_id"] == json!(p))
                })
                .collect();
            rows.sort_by(|a, b| b["updated_at"].as_str().cmp(&a["updated_at"].as_str()));
            let offset: usize = query.get("offset").map_or(0, |v| v.parse().unwrap());
            let limit: usize = query.get("limit").map_or(usize::MAX, |v| v.parse().unwrap());
            let rows: Vec<Value> = rows.into_iter().skip(offset).take(limit).collect();
            answer(200, json!({"sessions": rows}))
        }
        ("GET", ["provider-sessions", provider, native]) => records
            .sessions
            .values()
            .map(|(row, _)| row)
            .find(|row| {
                visible(row)
                    && row["provider_id"] == json!(provider)
                    && row["provider_session_id"] == json!(native)
            })
            .map_or(answer(404, json!({"detail": "not found"})), |row| {
                answer(200, row.clone())
            }),
        ("POST", ["sessions", id, "archive"]) | ("POST", ["sessions", id, "delete"]) => {
            let column = if route[2] == "archive" { "archived_at" } else { "deleted_at" };
            match records.sessions.get_mut(*id) {
                Some((row, _)) => {
                    row[column] = body[column].clone();
                    answer(200, json!({}))
                }
                None => answer(404, json!({"detail": "not found"})),
            }
        }
        ("DELETE", ["sessions", id]) => {
            records.sessions.remove(*id);
            answer(204, Value::Null)
        }
        _ => answer(400, json!({"detail": format!("no route {method} {path}")})),
    }
}

/// Serves the records on a loopback port (on the current Tokio runtime);
/// returns the origin, `http://127.0.0.1:<port>`. Any path whose segments
/// include `chat-records` is a records request.
pub async fn serve(records: SharedRecords) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let records = records.clone();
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
                records.lock().unwrap().requests.push(ReceivedRequest {
                    method: method.clone(),
                    target: target.clone(),
                    headers,
                    body: serde_json::from_slice(body).unwrap_or(Value::Null),
                });
                let (status, answer) = if target.split('?').next().unwrap_or("").contains("/chat-records/") {
                    handle(&records, &method, &target, body)
                } else {
                    (404, json!({"detail": "not a records route"}))
                };
                if target.ends_with("/events") && method == "POST" && status == 200
                    && std::mem::take(&mut records.lock().unwrap().drop_next_append_ack)
                {
                    return;
                }
                let text = if answer.is_null() { String::new() } else { answer.to_string() };
                let response = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                    text.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}
