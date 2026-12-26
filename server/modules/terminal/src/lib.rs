//! Interactive and folder-scoped shells. Computer-wide commands belong to the Execute Server.
mod platform;
use po_platform::platform::sandbox::{Execution, FolderSandbox, Prepared, Run};
use std::{path::Path, sync::Arc};

pub fn service(sandbox: Arc<FolderSandbox>) -> Arc<dyn Execution> {
    Arc::new(Terminal(sandbox))
}

struct Terminal(Arc<FolderSandbox>);

impl Execution for Terminal {
    fn prepare(&self, root: &Path, run: &Run) -> Result<Prepared, &'static str> {
        match run {
            Run::Shell => platform::login(&self.0, root),
            _ => self.0.prepare(root, run),
        }
    }
}
