//! Git is optional even when file access is enabled.
use po_transport::protocol::GitRequest;
use serde_json::Value;
use std::path::Path;

pub trait GitServer: Send + Sync {
    fn run(&self, root: &Path, request: &GitRequest) -> Result<Value, &'static str>;
}
