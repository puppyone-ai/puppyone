//! Native non-interactive commands for an authorized Computer SSH endpoint.
//! The transport owns certificate checks, process supervision and revocation.
//! Tools are resolved by the user's shell. No CLI installation or wrappers.
mod platform;
use po_platform::platform::{paths, process};
use po_workspace::workspace::hosts::exec::{Execution, Prepared, Run};
use std::path::Path;

pub struct NativeShell;

impl Execution for NativeShell {
    fn prepare(&self, root: &Path, run: &Run) -> Result<Prepared, &'static str> {
        let Run::Scoped(command) = run else {
            return Err("not_allowed");
        };
        if !process::unprivileged_user() || root != paths::home_dir() || !root.is_dir() {
            return Err("not_allowed");
        }
        platform::prepare(command)
    }
}
