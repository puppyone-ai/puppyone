//! Exercise the Server service over duplex streams, local sockets and SSH.
use super::*;

#[path = "../../../../../../../tests/regression/server/integration/puppyone_server/runtime/channel1/integration_tests/local.rs"]
mod local;
#[path = "../../../../../../../tests/regression/server/integration/puppyone_server/runtime/channel1/integration_tests/multi_client.rs"]
mod multi_client;
#[path = "../../../../../../../tests/regression/server/integration/puppyone_server/runtime/channel1/integration_tests/remote.rs"]
mod remote;
#[path = "../../../../../../../tests/regression/server/integration/puppyone_server/runtime/channel1/integration_tests/server_tests.rs"]
mod server_tests;
mod test_harness;
