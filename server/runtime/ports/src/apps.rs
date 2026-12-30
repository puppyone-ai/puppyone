//! Only the runtime supplies the verified identity. No network transport here.
use po_contracts::apps::{Reply, Request};
use std::{path::Path, sync::Arc};
pub type Factory = fn(&Path, &str, &str) -> Option<Arc<dyn Apps>>;
pub trait Apps: Send + Sync {
    fn handle(&self, caller: &str, request: Request) -> Reply;
}
