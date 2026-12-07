//! Linux local VM backend (Lima on QEMU / reverse-sshfs).
use super::Runtime;
use crate::platform::unsupported::{Availability, Unsupported};
use std::path::PathBuf;

pub(super) fn vm_type() -> &'static str {
    "qemu"
}

pub(super) fn mount_type() -> &'static str {
    "reverse-sshfs"
}

pub(super) fn detect_runtime() -> Runtime {
    let on_path = std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths)
                .map(|dir| dir.join("limactl"))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Runtime {
        limactl: on_path.into_iter().find(|path| path.is_file()),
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
