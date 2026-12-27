//! Folder authorization is evaluated by the runtime for each operation.
//! The Files implementation receives a resolver, never a root from the wire.
use po_transport::protocol::{Capability, Request};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// One folder as the host registered it now.
#[derive(Clone, Debug, PartialEq)]
pub struct Grant {
    pub root: PathBuf,
    pub active: bool,
    pub capabilities: Vec<Capability>,
}
impl Grant {
    pub fn allows(&self, action: Capability) -> bool {
        self.active && po_transport::access::FolderAccess::from_grants(&self.capabilities).allows(action)
    }
}
/// The host's registry: `None` for a folder it does not serve.
pub trait Folders: Send + Sync {
    fn resolve(&self, folder: &str) -> Option<Grant>;
    /// Ordinary, guest and bridged grants never authorize an Agent at home.
    fn is_personal_home(&self, _folder: &str, _root: &Path) -> bool {
        false
    }
}

pub type Outcome = Result<Value, &'static str>;

pub type Notify = Box<dyn Fn(Vec<String>, bool) + Send>;
/// Keep the subscription alive until the channel drops this guard.
pub type Watch = Box<dyn Send>;

pub trait FilesServer: Send + Sync {
    fn run(&self, folder: &str, request: &Request) -> Outcome;
    fn root(&self, folder: &str, capability: Capability) -> Result<PathBuf, &'static str>;
    fn watch(&self, folder: &str, notify: Notify) -> Result<Watch, &'static str>;
}

#[derive(Clone, Copy)]
pub struct FilesModule {
    pub available: fn() -> bool,
    pub open: fn(Arc<dyn Folders>) -> Arc<dyn FilesServer>,
}
