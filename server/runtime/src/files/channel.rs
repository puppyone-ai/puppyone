//! The `puppyone-files` channel (`transport.files_subsystem`): one JSON
//! object per line in both directions — numbered requests and replies, and
//! watches whose events carry the watch's number. The Server serves it
//! (`serve`); the access side multiplexes requests over it (`FilesClient`).
use crate::{
    files::{FilesServer, Watch},
    protocol::{Capability, MAX_REQUESTS_IN_FLIGHT, MAX_WATCHES_PER_CHANNEL, Request},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio::{
    io::{AsyncRead, AsyncWrite, BufReader},
};

/// Error codes passed to the client as they are; anything else is
/// `file_operation_failed`.
const FILE_ERRORS: [&str; 15] = [
    "invalid_path",
    "not_found",
    "already_exists",
    "not_empty",
    "folder_unavailable",
    "root_changed",
    "unsupported_file",
    "too_many_entries",
    "invalid_content",
    "revision_required",
    "conflict",
    "not_allowed",
    "too_large",
    "unsupported",
    "file_operation_failed",
];

use crate::CapabilityCheck;
use po_transport::lines::{next_line, writer};

/// Only the direction of a successful remote file operation reaches the UI.
pub(crate) type FileActivity = Arc<dyn Fn(bool) + Send + Sync>;

/// Serves the files protocol on `stream` for `folder` until it closes.
pub async fn serve<S>(
    stream: S,
    files: Arc<dyn FilesServer>,
    git: Option<Arc<dyn crate::git::GitServer>>,
    folder: String,
    allow: CapabilityCheck,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    serve_files(stream, files, git, folder, allow, false, None).await
}

/// A delegated channel serves exactly one list or read, never a watch, Git or a mutation.
pub(crate) async fn serve_files<S>(
    stream: S,
    files: Arc<dyn FilesServer>,
    git: Option<Arc<dyn crate::git::GitServer>>,
    folder: String,
    allow: CapabilityCheck,
    read_once: bool,
    activity: Option<FileActivity>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (read, write) = tokio::io::split(stream);
    let mut reader = BufReader::new(read);
    let send = writer(write);
    let inflight = Arc::new(AtomicUsize::new(0));
    let mut watches: HashMap<u64, Watch> = HashMap::new();
    while let Some(line) = next_line(&mut reader).await {
        let Ok(message) = serde_json::from_slice::<Value>(&line) else {
            break;
        };
        let Some(id) = message["id"].as_u64() else {
            break;
        };
        if read_once && message["op"] != "request" {
            break;
        }
        match message["op"].as_str() {
            Some("unwatch") => {
                watches.remove(&id);
            }
            Some("watch") => {
                let ended = json!({"watch": id, "paths": [], "reset": true, "ended": true});
                if watches.len() >= MAX_WATCHES_PER_CHANNEL || !allow(Capability::Read) {
                    let _ = send.send(ended);
                    continue;
                }
                let events = send.clone();
                match files.watch(
                    &folder,
                    Box::new(move |paths, reset| {
                        let _ = events.send(json!({"watch": id, "paths": paths, "reset": reset}));
                    }),
                ) {
                    Ok(watch) => {
                        watches.insert(id, watch);
                        let _ = send.send(json!({"id": id, "result": {"watching": true}}));
                    }
                    Err(_) => {
                        let _ = send.send(ended);
                    }
                }
            }
            Some("request") => {
                if inflight.load(Ordering::SeqCst) >= MAX_REQUESTS_IN_FLIGHT {
                    let _ = send.send(json!({"id": id, "error": "too_large"}));
                    continue;
                }
                let Ok(request) = serde_json::from_value::<Request>(message["request"].clone())
                else {
                    let _ = send.send(json!({"id": id, "error": "unsupported"}));
                    continue;
                };
                if read_once && !matches!(request, Request::List { .. } | Request::Read { .. }) {
                    let _ = send.send(json!({"id": id, "error": "folder_unavailable"}));
                    break;
                }
                inflight.fetch_add(1, Ordering::SeqCst);
                let (files, git, folder, allow, send, inflight) = (
                    files.clone(),
                    git.clone(),
                    folder.clone(),
                    allow.clone(),
                    send.clone(),
                    inflight.clone(),
                );
                let activity = activity.clone();
                tokio::spawn(async move {
                    let outcome = tokio::task::spawn_blocking(move || {
                        // This computer's consent, read again for each request.
                        if !allow(Capability::Read) {
                            return Err("folder_unavailable");
                        }
                        if let Request::Git(operation) = &request {
                            // Git runs code: it needs this computer's own
                            // consent for the folder, and editing.
                            let git = git
                                .filter(|_| allow(Capability::Git) && allow(Capability::Write))
                                .ok_or("folder_unavailable")?;
                            let result =
                                git.run(&files.root(&folder, Capability::Git)?, operation)?;
                            if !(allow(Capability::Read)
                                && allow(Capability::Write)
                                && allow(Capability::Git))
                            {
                                return Err("folder_unavailable");
                            }
                            return Ok(result);
                        }
                        if request.mutating() && !allow(Capability::Write) {
                            return Err("folder_unavailable");
                        }
                        let result = files.run(&folder, &request)?;
                        if let Some(notify) = activity {
                            match request {
                                Request::Read { .. } => notify(false),
                                Request::Write { .. } => notify(true),
                                _ => {}
                            }
                        }
                        Ok(result)
                    })
                    .await
                    .unwrap_or(Err("file_operation_failed"));
                    let reply = match outcome {
                        Ok(result) => json!({"id": id, "result": result}),
                        Err(code) => json!({"id": id, "error":
                            if FILE_ERRORS.contains(&code) { code } else { "file_operation_failed" }}),
                    };
                    let _ = send.send(reply);
                    inflight.fetch_sub(1, Ordering::SeqCst);
                });
                if read_once {
                    break;
                }
            }
            _ => {
                let _ = send.send(json!({"id": id, "error": "unsupported"}));
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/server/integration/po_server_runtime/files/channel.rs"]
mod integration_tests;
