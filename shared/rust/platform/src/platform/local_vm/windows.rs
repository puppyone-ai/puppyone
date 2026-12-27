//! Windows local VM backend: explicitly declares `Unavailable` until a native
//! WSL2 / Hyper-V desktop engine is wired, guiding Computer Mode / ADE View to
//! Cloud Computers without silent Unix binary probing.
use super::Runtime;
use crate::platform::unsupported::{Availability, Unsupported};

pub(super) fn vm_type() -> &'static str {
    "qemu"
}

pub(super) fn mount_type() -> &'static str {
    "reverse-sshfs"
}

pub(super) fn detect_runtime() -> Runtime {
    Runtime::default()
}

pub(super) fn availability() -> Availability {
    Availability::Unavailable(Unsupported::with_detail(
        "local_vm",
        "native.localVm.windowsUnavailable",
        "Local desktop VMs are not yet supported on Windows; use a Cloud Computer instead.",
    ))
}
