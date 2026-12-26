//! `transports/jsonl-stream.mjs`: byte framing only; native RPC schemas and
//! command outcomes stay with each client.

/// `createJsonlFramer({ maxLineBytes, onLine, onFailure, isClosed })`: feed
/// it chunks; it calls back with each complete line.
pub struct JsonlFramer {
    max_line_bytes: usize,
    buffer: Vec<u8>,
}

/// What a chunk produced.
pub enum Framed {
    Line(String),
    /// A line (or its unfinished tail) exceeded the limit.
    Overflow,
}

impl JsonlFramer {
    pub fn new(max_line_bytes: usize) -> Self {
        Self {
            max_line_bytes,
            buffer: Vec::new(),
        }
    }

    /// Splits `chunk` into complete lines. After an overflow the buffer is
    /// cleared and no further lines from this chunk are produced.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<Framed> {
        self.buffer.extend_from_slice(chunk);
        let mut out = Vec::new();
        while let Some(newline) = self.buffer.iter().position(|b| *b == b'\n') {
            let mut line: Vec<u8> = self.buffer.drain(..=newline).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if line.len() > self.max_line_bytes {
                self.buffer.clear();
                out.push(Framed::Overflow);
                return out;
            }
            let text = String::from_utf8_lossy(&line).into_owned();
            if !text.trim().is_empty() {
                out.push(Framed::Line(text));
            }
        }
        // Check the unfinished tail even when this chunk also contained valid lines.
        if self.buffer.len() > self.max_line_bytes {
            self.buffer.clear();
            out.push(Framed::Overflow);
        }
        out
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/agent/unit/po_agent/transports/jsonl_stream.rs"]
mod unit_tests;
