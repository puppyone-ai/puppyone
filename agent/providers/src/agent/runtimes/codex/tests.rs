//! `tests/unit/agent/runtimes/codex/electron.codex-agent-adapter.test.mjs`
//! and `electron.codex-history-reader.test.mjs`.
use crate::agent::runtime::adapter_commands::AdapterCommand as _;
use super::codex_app_server_adapter::{
    CODEX_CAPABILITIES, CodexAdapterOptions, CodexAppServerAdapter,
};
use super::codex_events::normalize_codex_notification;
use super::codex_history_reader::{
    CodexRequest, limits, read_codex_history, read_codex_paginated_history,
    request_codex_metadata_only_thread,
};
use super::codex_reference_input::build_codex_turn_input;
use super::codex_standby::CodexStandbyPool;
use crate::agent::application::tests_support::run_local;
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::runtime::agent_runtime_port::{
    AgentRuntimeAdapter, is_agent_provider_session_unavailable_error,
};
use crate::agent::transports::jsonl_rpc_connection::{
    ConnectionEvent, jsonl_rpc_request_timeout_error,
};
use crate::agent::transports::rpc_connection::fake::FakeConnection;
use core::prelude::v1::test;
use futures_util::future::LocalBoxFuture;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;

fn adapter(connection: &Rc<FakeConnection>) -> CodexAppServerAdapter {
    adapter_with_events(connection, Rc::new(|_| {}))
}

fn adapter_with_events(
    connection: &Rc<FakeConnection>,
    on_event: Rc<dyn Fn(Value)>,
) -> CodexAppServerAdapter {
    CodexAppServerAdapter::new(CodexAdapterOptions {
        executable_path: "/usr/local/bin/codex".into(),
        environment: Some(json!({})),
        workspace_root: "/workspace".into(),
        app_version: "test".into(),
        spawner: None,
        connection_factory: Some(connection.factory()),
        on_event,
        on_exit: Rc::new(|_| {}),
        on_session_persisted: None,
        standby: None,
        fast_model_list_timeout_ms: None,
    })
}

type Events = Rc<RefCell<Vec<Value>>>;

fn recorder() -> (Events, Rc<dyn Fn(Value)>) {
    let events: Events = Rc::default();
    let sink = events.clone();
    (events, Rc::new(move |event| sink.borrow_mut().push(event)))
}

fn notification(message: Value) -> ConnectionEvent {
    ConnectionEvent::Notification(message)
}

fn request(message: Value) -> ConnectionEvent {
    ConnectionEvent::Request(message)
}

#[path = "../../../../../../tests/regression/agent/integration/po_providers/runtimes/codex/tests.rs"]
mod integration_tests;

#[cfg(feature = "live-tests")]
#[path = "../../../../../../tests/regression/agent/live/po_providers/runtimes/codex/tests.rs"]
mod e2e_live_tests;
