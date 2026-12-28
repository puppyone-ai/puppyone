//! Server-side port. The connector owns the authenticated transport, never the capture worker.
use po_transport::identity::Owner;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    pub owner: Owner,
    pub control: bool,
    pub revision: String,
}
pub type Policy = Arc<dyn Fn(&Owner) -> Option<Grant> + Send + Sync>;

pub type Events = mpsc::UnboundedSender<Value>;
pub type Factory = fn() -> Box<dyn ScreenServer>;

/// One instance per gateway connection. Dropping it cancels this epoch's session.
pub trait ScreenServer: Send + Sync {
    fn receive(
        &mut self,
        owner: &Owner,
        frame: Value,
        out: &Events,
        policy: &Policy,
        changed: Arc<dyn Fn(bool) + Send + Sync>,
    );
}
