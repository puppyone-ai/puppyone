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

pub use po_contracts::server::ServerError;
