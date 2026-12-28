//! No I/O. Next and the browser use the same Rust parser and public projection.
use po_client::application::deployment::{Deployment, retry_after_ms};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn discover_deployment(base: &str, status: u16, raw: &str) -> Option<String> {
    let document = if status == 200 {
        serde_json::from_str(raw).ok()?
    } else {
        serde_json::Value::Null
    };
    serde_json::to_string(&Deployment::discover(base, status, &document)?).ok()
}

#[wasm_bindgen]
pub fn read_deployment_snapshot(previous: &str, status: u16, raw: &str) -> Option<String> {
    let previous = if previous.is_empty() {
        None
    } else {
        Some(Deployment::read_snapshot(
            &serde_json::from_str(previous).ok()?,
        )?)
    };
    let next = if status == 200 {
        Deployment::read_snapshot(&serde_json::from_str(raw).ok()?)
    } else {
        // The browser cannot establish a bundled origin. Only the trusted
        // Next adapter can produce a legacy projection.
        Deployment::discover("", status, &serde_json::Value::Null)
    };
    serde_json::to_string(&Deployment::reconcile(previous, next)?).ok()
}

#[wasm_bindgen]
pub fn deployment_retry_after_ms(failures: u32) -> u32 {
    retry_after_ms(failures)
}
