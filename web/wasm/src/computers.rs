//! An instance is owned by one application login. No credentials or I/O.
use po_client::application::computers::{
    directory::{ComputerDirectory, DirectoryFailure},
    parse_catalog,
};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
#[derive(Default)]
pub struct ComputerList(ComputerDirectory);

#[wasm_bindgen]
impl ComputerList {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin(&mut self) -> Option<u64> {
        self.0.begin()
    }

    /// Reject responses from superseded/aborted effects. If the catalog is
    /// malformed, fail closed and retain display-only metadata on an outage.
    pub fn receive(&mut self, ticket: u64, payload: &str) -> Result<bool, JsError> {
        let rows = serde_json::from_str(payload)
            .ok()
            .and_then(|value| parse_catalog(&value).ok());
        let again = self
            .0
            .finish(ticket, rows.ok_or(DirectoryFailure::Unavailable))
            .ok_or_else(|| JsError::new("stale_catalog"))?;
        if self.0.failure.is_some() {
            return Err(JsError::new("invalid_catalog"));
        }
        Ok(again)
    }

    pub fn failed(&mut self, ticket: u64, status: u16, reason: &str) -> Result<bool, JsError> {
        let failure = DirectoryFailure::from_catalog(reason, status);
        self.0
            .finish(ticket, Err(failure))
            .ok_or_else(|| JsError::new("stale_catalog"))
    }

    pub fn retryable(&self) -> bool {
        self.0.failure == Some(DirectoryFailure::Unavailable)
    }

    pub fn retired(&self) -> bool {
        self.0.failure.is_some_and(DirectoryFailure::retired)
    }

    pub fn rows(&self) -> Result<String, JsError> {
        Ok(serde_json::to_string(&self.0.summaries())?)
    }

    pub fn cancel(&mut self) {
        self.0.cancel_read();
    }

    pub fn reset(&mut self) {
        self.0.reset();
    }
}

#[wasm_bindgen]
pub fn transient_inventory_failure(status: u16) -> bool {
    DirectoryFailure::from_catalog("", status) == DirectoryFailure::Unavailable
}
