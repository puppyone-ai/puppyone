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
    fn job_scope(&self) -> Option<String> {
        None
    }
    fn handle(&self, caller: &str, request: Request) -> Reply;
    fn prepare(&self, _caller: &str, _request: &Invocation) -> Result<Prepared, Error> {
        Err(Error::UnsupportedOperation)
    }
}
