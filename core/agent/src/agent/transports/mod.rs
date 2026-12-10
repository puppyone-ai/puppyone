//! `electron/main/agent/transports`.
pub mod bounded_process_probe;
pub mod executable_discovery;
pub mod jsonl_rpc_connection;
pub mod jsonl_stream;
pub mod managed_agent_process;
pub mod native_request_ledger;
pub mod remote_process;
pub mod rpc_connection;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

#[cfg(test)]
#[path = "."]
mod integration_tests {
    #[allow(unused_imports)]
    use super::*;

    #[cfg(unix)]
    mod lifecycle_tests;
    mod managed_process_tests;
    mod tests;
}

#[cfg(all(test, target_os = "macos", feature = "native-probes"))]
#[path = "."]
mod e2e_native_tests {
    #[allow(unused_imports)]
    use super::*;

    mod seatbelt_tests;
}
