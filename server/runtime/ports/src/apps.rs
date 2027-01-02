//! Only the runtime supplies the verified identity. No network transport here.
use po_contracts::apps::{Error, Invocation, Reply, Request};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
pub type Factory = fn(&Path, &str, &str) -> Option<Arc<dyn Apps>>;
pub type Builtin = Box<dyn FnOnce(Vec<u8>) -> Result<Vec<u8>, Error> + Send>;
pub enum Entry {
    Native(PathBuf),
    Shell(String),
    Builtin(Builtin),
}
pub struct Prepared {
    pub entry: Entry,
    pub cwd: PathBuf,
    pub current: Box<dyn Fn() -> bool + Send + Sync>,
}
pub trait Apps: Send + Sync {
    /// Owner control socket only. Never dispatched by an Apps exchange.
    fn access(
        &self,
        _account: &str,
        _device: &str,
        _revision: u64,
        _edit: po_contracts::apps::access::Edit,
    ) -> Result<po_contracts::apps::access::State, Error> {
        Err(Error::UnsupportedOperation)
    }
    /// Re-check the direction before exposing any background job state.
    fn may_control_jobs(&self, _caller: &str) -> bool {
        false
    }
    fn job_scope(&self) -> Option<String> {
        None
    }
    fn handle(&self, caller: &str, request: Request) -> Reply;
    fn prepare(&self, _caller: &str, _request: &Invocation) -> Result<Prepared, Error> {
        Err(Error::UnsupportedOperation)
    }
}
