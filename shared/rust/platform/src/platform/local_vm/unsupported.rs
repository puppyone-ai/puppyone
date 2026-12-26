//! Fallback local VM backend for unsupported operating systems.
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
        "native.localVm.unavailable",
        "Local desktop VMs are not supported on this platform.",
    ))
}
