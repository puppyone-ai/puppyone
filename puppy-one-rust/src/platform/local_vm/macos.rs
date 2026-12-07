//! macOS local VM backend (Lima on Apple Virtualization Framework / VirtioFS).
use super::Runtime;
use crate::platform::unsupported::{Availability, Unsupported};
use std::path::PathBuf;

pub(super) fn vm_type() -> &'static str {
    "vz"
}

pub(super) fn mount_type() -> &'static str {
    "virtiofs"
}

pub(super) fn detect_runtime() -> Runtime {
    let candidates = ["/opt/homebrew/bin/limactl", "/usr/local/bin/limactl"]
        .into_iter()
        .map(PathBuf::from);
    let on_path = std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths)
                .map(|dir| dir.join("limactl"))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Runtime {
        limactl: candidates.chain(on_path).find(|path| path.is_file()),
    }
}

pub(super) fn availability() -> Availability {
    if detect_runtime().available() {
        Availability::Available
    } else {
        Availability::Unavailable(Unsupported::with_detail(
            "local_vm",
            "native.localVm.runtimeMissing",
            "Install Lima (limactl) to run local desktop VMs, or use a Cloud Computer.",
        ))
    }
}
