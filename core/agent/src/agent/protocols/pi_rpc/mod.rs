//! `electron/main/agent/protocols/pi-rpc`: Pi's official RPC protocol.
pub mod pi_event_normalizer;
pub mod pi_prompt_input;
pub mod pi_rpc_client;
pub mod pi_rpc_runtime_adapter;
pub mod wire;
#[cfg(test)]
#[path = "../../../../../../tests/regression/agent/integration/po_agent/protocols/pi_rpc/tests.rs"]
mod integration_tests;
