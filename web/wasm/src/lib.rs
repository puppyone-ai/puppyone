//! PuppyOne Application bindings. Browser adapters own I/O, never credentials in WASM.
use wasm_bindgen::prelude::*;

use po_client::application::chat::replay;

mod billing;
mod computers;
mod deployment;
mod screen;

/// Receives an operation name and data, never an origin, protocol, or verb.
#[wasm_bindgen]
pub fn plan_operation(name: &str, args: &str, query: &str) -> Result<String, JsError> {
    let arguments: Vec<String> =
        serde_json::from_str(args).map_err(|_| JsError::new("invalid_arguments"))?;
    let plan =
        po_client::application::requests::plan(name, &arguments, query).map_err(JsError::new)?;
    Ok(serde_json::to_string(&plan)?)
}

/// Only typed user actions cross the boundary. File paths, the owning chat,
/// and the SSH subsystem all come from the common application contract.
#[wasm_bindgen]
pub fn personal_action(intent: &str) -> Result<String, JsError> {
    let action: po_client::application::chat::personal::PersonalAction =
        serde_json::from_str(intent).map_err(|_| JsError::new("invalid_intent"))?;
    let plan = action.prepare().map_err(JsError::new)?;
    Ok(serde_json::to_string(&plan)?)
}

#[wasm_bindgen]
pub fn history_order(sequences: &[f64]) -> Vec<u32> {
    let mut indices: Vec<_> = (0..sequences.len() as u32).collect();
    replay::order_history(&mut indices, |&index| sequences[index as usize] as u64);
    indices
}

#[wasm_bindgen]
pub fn history_state(raw: &str) -> Option<String> {
    replay::history_state(raw).map(String::from)
}

/// Given sorted UTF-8 byte offsets, walk the reply once and emit JS indices.
#[wasm_bindgen]
pub fn tool_cuts(raw: &str, offsets: &[u32]) -> Vec<u32> {
    let (mut previous, mut units) = (0, 0);
    offsets
        .iter()
        .map(|&offset| {
            let end = replay::tool_boundary(raw, offset.into()).max(previous);
            units += raw[previous..end].encode_utf16().count() as u32;
            previous = end;
            units
        })
        .collect()
}

/// Codes are part of the web adapter ABI. A gap invalidates predictions for
/// the rest of this batch until the caller obtains a validated Server snapshot.
#[wasm_bindgen]
pub enum FrameAction {
    Skip = 0,
    Text = 1,
    Reset = 2,
    Snapshot = 3,
}

/// Only cursors and frame kinds cross the boundary, never the full transcript.
/// IDs are exact JS safe integers, including values larger than u32::MAX.
#[wasm_bindgen]
pub fn stream_plan(mut cursor: f64, ids: &[f64], kinds: &[u8]) -> Vec<u8> {
    let mut steps = Vec::with_capacity(ids.len());
    for (&id, &kind) in ids.iter().zip(kinds) {
        if id <= cursor {
            steps.push(FrameAction::Skip as u8);
        } else if kind == FrameAction::Reset as u8
            || (kind == FrameAction::Text as u8 && id == cursor + 1.0)
        {
            steps.push(kind);
            cursor = id;
        } else {
            steps.push(FrameAction::Snapshot as u8);
            break;
        }
    }
    steps
}
