//! `tests/unit/agent/runtimes/acp/electron.workbuddy-acp-adapter.test.mjs`.
use super::workbuddy_acp_adapter::work_buddy_acp_adapter;
use super::workbuddy_channels::{
    WORKBUDDY_CHINA_CHANNEL, WORKBUDDY_INTERNATIONAL_CHANNEL, WorkBuddyChannel,
};
use super::workbuddy_config_directory::work_buddy_config_directory;
use super::workbuddy_discovery::{
    WorkBuddyDiscoveryOptions, discover_work_buddy_executable, parse_work_buddy_version,
};
use super::workbuddy_history_source::{
    legacy_work_buddy_runtime_id_for_source_scope, work_buddy_history_source,
};
use super::workbuddy_identity::{
    WORKBUDDY_CHINA_RUNTIME_DESCRIPTOR, WORKBUDDY_INTERNATIONAL_RUNTIME_DESCRIPTOR,
};
use crate::agent::application::tests_support::run_local;
use crate::agent::protocols::acp::acp_runtime_adapter::AcpAdapterOptions;
use crate::agent::runtime::agent_runtime_port::AgentRuntimeAdapter;
use crate::agent::tooling::discovery::command_environment::EnvMap;
use crate::agent::transports::bounded_process_probe::ProbeResult;
use crate::agent::transports::jsonl_rpc_connection::ConnectionOptions;
use crate::agent::transports::rpc_connection::RpcConnection;
use crate::agent::transports::rpc_connection::fake::FakeConnection;
use core::prelude::v1::test;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

fn environment(pairs: &[(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> + use<> {
    let pairs = pairs.to_vec();
    move |key: &str| {
        pairs
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.to_string())
    }
}

#[path = "../../../../../../tests/regression/agent/integration/po_providers/runtimes/workbuddy/tests.rs"]
mod integration_tests;

#[cfg(feature = "live-tests")]
#[path = "../../../../../../tests/regression/agent/live/po_providers/runtimes/workbuddy/tests.rs"]
mod e2e_live_tests;
