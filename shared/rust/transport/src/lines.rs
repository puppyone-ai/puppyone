use super::protocol::{Capability, MAX_LINE_BYTES};
use serde_json::Value;
use std::sync::Arc;
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    sync::mpsc,
};

/// Whether this computer still allows the folder `capability` now.
pub type Allow = Arc<dyn Fn(Capability) -> bool + Send + Sync>;

/// Reads lines of at most `MAX_LINE_BYTES`; `None` at the end or past it.
pub async fn next_line<R: AsyncRead + Unpin>(reader: &mut BufReader<R>) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    loop {
        let buffer = reader.fill_buf().await.ok()?;
        if buffer.is_empty() {
            return None;
        }
        match buffer.iter().position(|b| *b == b'\n') {
            Some(end) => {
                line.extend_from_slice(&buffer[..end]);
                reader.consume(end + 1);
                return (line.len() <= MAX_LINE_BYTES).then_some(line);
            }
            None => {
                let n = buffer.len();
                line.extend_from_slice(buffer);
                reader.consume(n);
                if line.len() > MAX_LINE_BYTES {
                    return None;
                }
            }
        }
    }
}
/// Writes each value as one line until every sender is gone.
pub fn writer<W: AsyncWrite + Unpin + Send + 'static>(mut write: W) -> mpsc::UnboundedSender<Value> {
    let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
    tokio::spawn(async move {
        while let Some(value) = rx.recv().await {
            let mut line = value.to_string();
            line.push('\n');
            if write.write_all(line.as_bytes()).await.is_err() {
                break;
            }
        }
        let _ = write.shutdown().await;
    });
    tx
}

use crate::protocol::status;

/// A failure as the editor understands it: the code, its HTTP-like status,
/// and whether a mutation may have been applied anyway (never replay it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerError {
    pub code: String,
    pub status: u16,
    pub outcome_unknown: bool,
}
impl ServerError {
    pub fn new(code: &str) -> Self {
        Self {
            code: code.to_owned(),
            status: status(code),
            outcome_unknown: false,
        }
    }
    pub fn lost(mutating: bool) -> Self {
        Self {
            outcome_unknown: mutating,
            ..Self::new("network_unavailable")
        }
    }
}
impl std::fmt::Display for ServerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.code)
    }
}
impl std::error::Error for ServerError {}
