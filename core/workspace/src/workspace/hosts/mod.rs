//! Folders on the owner's other computers (PuppyOne Host): the host file
//! protocol, the host's own file service and, over SSH that ends on the
//! host, the access side that opens those folders here.

/// `HOST_DEVICES_AVAILABLE` (`shared/host-contract/rollout.mjs`, v0.4.4
/// a0eff5ea4): the release gate the window and PuppyOne Host share. Off by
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
pub mod connector;
pub mod control;
pub mod device;
#[cfg(all(test, feature = "live-tests"))]
#[path = "acceptance.rs"]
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
pub mod service;
pub mod ssh;
pub mod status_client;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;

#[cfg(test)]
mod unit_tests {
    #[test]
    fn only_one_turns_the_build_flag_on() {
        assert!(super::build_flag_on(Some("1")));
        for off in [None, Some("0"), Some("false"), Some(""), Some("true"), Some("11")] {
            assert!(!super::build_flag_on(off), "{off:?}");
        }
    }
}
