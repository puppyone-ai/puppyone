//! Folders on the owner's other computers (PuppyOne Host): the host file
//! protocol, the host's own file service and, over SSH that ends on the
//! host, the access side that opens those folders here.

/// `HOST_DEVICES_AVAILABLE` (`shared/host-contract/rollout.mjs`, v0.4.4
/// a0eff5ea4): the release gate the window and PuppyOne Host share. Off by
/// default; enable at build time with `PUPPYONE_HOST_DEVICES_ENABLED=1` so a
/// saved experiment choice cannot bypass it in default builds.
pub const AVAILABLE: bool = option_env!("PUPPYONE_HOST_DEVICES_ENABLED").is_some();

#[cfg(test)]
pub(crate) mod acceptance;
pub mod agent_session;
pub mod connector;
pub mod control;
pub mod device;
pub mod exec;
pub mod files;
pub mod git;
pub mod identity;
pub mod lines;
pub mod process;
pub mod protocol;
pub mod registry;
pub mod remote;
pub mod service;
pub mod ssh;
pub mod status_client;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
