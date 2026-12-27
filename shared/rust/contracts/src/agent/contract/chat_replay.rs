//! Pure Server history rules shared with the browser binding in web/wasm.
//! Keep this module independent of native I/O, executors and wire envelopes.

/// Sequence is a session cursor. For overlapping pages keep the first record
/// at a given position, even when the server returned records out of order.
pub fn order_history<T>(events: &mut Vec<T>, sequence: impl Fn(&T) -> u64) {
    events.sort_by_key(&sequence);
    events.dedup_by_key(|e| sequence(e));
}

/// Canonical Server spelling. The caller owns the fallback for missing states.
pub fn history_state(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "queued" => Some("queued"),
        "running" | "in_progress" | "active" => Some("running"),
        "waiting_approval" | "needs_approval" => Some("waiting_approval"),
        "publishing" => Some("publishing"),
        "completed" | "finished" | "succeeded" | "done" | "idle" => Some("succeeded"),
        "stopped" | "cancelled" | "canceled" | "interrupted" => Some("stopped"),
        "failed" | "error" => Some("failed"),
        "conflict" => Some("conflict"),
        "outcome_unknown" | "outcome-unknown" => Some("outcome_unknown"),
        _ => None,
    }
}

/// Tools specify UTF-8 bytes. Round a partial character down before slicing.
pub fn tool_boundary(text: &str, offset: u64) -> usize {
    let bytes = usize::try_from(offset).unwrap_or(usize::MAX);
    text.floor_char_boundary(bytes.min(text.len()))
}
