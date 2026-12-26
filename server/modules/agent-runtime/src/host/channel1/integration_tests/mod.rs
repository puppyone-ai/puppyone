//! Exercise the Host service over duplex streams, local sockets and SSH.
use super::*;

#[path = "../../../../../../../tests/regression/agent/integration/puppyone_server/host/channel1/integration_tests/local.rs"]
mod local;
#[path = "../../../../../../../tests/regression/agent/integration/puppyone_server/host/channel1/integration_tests/multi_client.rs"]
mod multi_client;
#[path = "../../../../../../../tests/regression/agent/integration/puppyone_server/host/channel1/integration_tests/remote.rs"]
mod remote;
#[path = "../../../../../../../tests/regression/agent/integration/puppyone_server/host/channel1/integration_tests/server_tests.rs"]
mod server_tests;
mod test_harness;
