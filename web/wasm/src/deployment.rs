//! No I/O. Next and the browser use the same Rust parser and public projection.
use po_client::application::deployment::Deployment;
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
pub fn read_deployment_snapshot(raw: &str) -> Option<String> {
    let document = serde_json::from_str(raw).ok()?;
    serde_json::to_string(&Deployment::read_snapshot(&document)?).ok()
}
