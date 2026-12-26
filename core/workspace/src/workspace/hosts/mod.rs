//! Folders on the owner's other computers (PuppyOne Server): the host file
//! protocol, the host's own file service and, over SSH that ends on the
//! host, the access side that opens those folders here.

/// `HOST_DEVICES_AVAILABLE` (`shared/host-contract/rollout.mjs`, v0.4.4
/// a0eff5ea4): the release gate the window and PuppyOne Server share. Off by
/// default; enable at build time with exactly `PUPPYONE_HOST_DEVICES_ENABLED=1` so a
/// saved experiment choice cannot bypass it in default builds.
pub const AVAILABLE: bool = build_flag_on(option_env!("PUPPYONE_HOST_DEVICES_ENABLED"));

/// Only `1` turns the build flag on (`0`, `false` or an empty value do not).
const fn build_flag_on(value: Option<&str>) -> bool {
    match value {
        Some(text) => {
            let bytes = text.as_bytes();
            bytes.len() == 1 && bytes[0] == b'1'
        }
        None => false,
    }
}

pub mod access;
pub mod agent_session;
pub mod clients;
pub mod computer;
pub mod connector;
pub mod control;
pub mod device;
#[cfg(all(test, feature = "live-tests"))]
#[path = "../../../../../tests/regression/hosts/live/po_workspace/hosts/acceptance.rs"]
pub(crate) mod e2e_live_tests;
pub mod exec;
pub mod files;
pub mod git;
pub mod identity;
pub mod lines;
pub mod process;
pub mod protocol;
pub mod registry;
pub mod remote;
pub mod screen;
pub mod service;
pub mod ssh;
pub mod status_client;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;

#[cfg(test)]
#[path = "../../../../../tests/regression/hosts/unit/po_workspace/hosts/mod.rs"]
mod unit_tests;
