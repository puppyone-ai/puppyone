//! Agent first-paint gate: a Shell prompt alone must not reveal the terminal.
use std::time::Duration;
const DEFAULT_TIMEOUT_MS: f64 = 2_400.;
const READY: [&str; 3] = ["\x1b[?1049h", "\x1b[?25l", "\x1b[2J"];
#[derive(Default)]
pub(super) struct Startup {
    pending: bool,
    started: bool,
    timeout: Duration,
    text: String,
    utf8_tail: Vec<u8>,
}
impl Startup {
    pub fn pending(timeout_ms: f64) -> Self {
        let milliseconds = if timeout_ms.is_finite() {
            timeout_ms.round().clamp(0., 5_000.)
        } else {
            DEFAULT_TIMEOUT_MS
        };
        Self {
            pending: true,
            timeout: Duration::from_millis(milliseconds as u64),
            ..Default::default()
        }
    }
    pub fn agent() -> Self {
        Self::pending(DEFAULT_TIMEOUT_MS)
    }
    pub fn covered(&self) -> bool {
        self.pending
    }
    /// Returns the single timer to install, only after a PTY has started.
    pub fn begin(&mut self) -> Option<Duration> {
        if !self.pending || self.started {
            return None;
        }
        self.started = true;
        if self.timeout.is_zero() {
            self.settle();
            None
        } else {
            Some(self.timeout)
        }
    }
    pub fn observe(&mut self, bytes: &[u8]) {
        if !self.pending || !self.started {
            return;
        }
        self.utf8_tail.extend_from_slice(bytes);
        let mut cursor = 0;
        while cursor < self.utf8_tail.len() {
            match std::str::from_utf8(&self.utf8_tail[cursor..]) {
                Ok(text) => {
                    self.text.push_str(text);
                    cursor = self.utf8_tail.len();
                }
                Err(error) => {
                    let valid_end = cursor + error.valid_up_to();
                    self.text.push_str(
                        std::str::from_utf8(&self.utf8_tail[cursor..valid_end])
                            .expect("validated UTF-8 prefix"),
                    );
                    cursor = valid_end;
                    if let Some(length) = error.error_len() {
                        self.text.push('\u{fffd}');
                        cursor += length;
                    } else {
                        break;
                    }
                }
            }
        }
        self.utf8_tail.drain(..cursor);
        // A pending buffer cannot exceed 383 UTF-16 units: the first substantial
        // paint settles it, releasing both buffers rather than retaining output.
        if self.text.encode_utf16().count() >= 384
            || READY.iter().any(|sequence| self.text.contains(sequence))
        {
            self.settle();
        }
    }
    pub fn settle(&mut self) {
        self.pending = false;
        self.text.clear();
        self.utf8_tail.clear();
    }
}
#[cfg(test)]
#[path = "../../../../../tests/regression/terminal/unit/po_app/terminal/startup.rs"]
mod unit_tests;
