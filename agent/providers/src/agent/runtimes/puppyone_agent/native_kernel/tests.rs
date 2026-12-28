//! The in-process kernel behind the product's Built-in Agent adapter: the
//! model-connection binding, the shared Pi RPC client and its event
//! normalizer, with a scripted model in place of the network.
use crate::agent::runtime::adapter_commands::AdapterCommand as _;
use super::super::model_client::Completion;
use super::super::native_model_connections::{
    NativeModelConnectionPort, connection_catalog, product_connection_id,
};
use super::super::puppyone_agent_adapter::PuppyOneAgentAdapter;
use super::super::puppyone_agent_identity::PUPPYONE_AGENT_RUNTIME_DESCRIPTOR;
use super::{Complete, CompleteRequest, native_kernel_readiness, native_kernel_spawner};
use crate::agent::application::tests_support::run_local;
use crate::agent::model_connections::configuration::ModelConnection;
use crate::agent::protocols::pi_rpc::pi_rpc_runtime_adapter::PiAdapterOptions;
use crate::agent::runtime::agent_runtime_port::AgentRuntimeAdapter;
use crate::agent::runtimes::puppyone_agent::model_connection_binding::ModelConnectionPort;
use core::prelude::v1::test;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::Path;
use std::rc::Rc;

type Events = Rc<RefCell<Vec<Value>>>;

const CONNECTION: &str = "00000000-0000-4000-8000-000000000001";

fn connection(generation: &str) -> ModelConnection {
    ModelConnection {
        id: CONNECTION.into(),
        name: "Local".into(),
        endpoint: "http://localhost:11434/v1".into(),
        model: "qwen3".into(),
        generation: generation.into(),
        ..Default::default()
    }
}

fn route() -> String {
    format!("{}/qwen3", product_connection_id(CONNECTION))
}

fn port(generation: Rc<RefCell<String>>) -> Rc<dyn ModelConnectionPort> {
    Rc::new(NativeModelConnectionPort::new(Rc::new(move || {
        let generation = generation.borrow().clone();
        Box::pin(async move { Ok(vec![connection(&generation)]) })
    })))
}

/// One scripted model round.
enum Step {
    Reply(Vec<(&'static str, &'static str)>, Completion),
    /// Never answers (until the turn is interrupted).
    Hang,
}

fn text(text: &str) -> Completion {
    Completion {
        text: text.into(),
        usage: json!({ "prompt_tokens": 12, "completion_tokens": 3 }),
        ..Default::default()
    }
}

fn call(id: &str, name: &str, arguments: Value) -> Completion {
    Completion {
        calls: vec![
            json!({ "id": id, "type": "function", "function": { "name": name, "arguments": arguments.to_string() } }),
        ],
        ..Default::default()
    }
}

struct Model {
    steps: RefCell<VecDeque<Step>>,
    contexts: RefCell<Vec<Vec<Value>>>,
}

fn scripted(steps: Vec<Step>) -> (Rc<Model>, Complete) {
    let model = Rc::new(Model {
        steps: RefCell::new(steps.into()),
        contexts: RefCell::default(),
    });
    let script = model.clone();
    let complete: Complete = Rc::new(move |request: CompleteRequest| {
        script.contexts.borrow_mut().push(request.context.clone());
        let step = script.steps.borrow_mut().pop_front();
        Box::pin(async move {
            match step {
                Some(Step::Reply(deltas, completion)) => {
                    for (kind, chunk) in deltas {
                        (request.delta)(kind, chunk);
                    }
                    Ok(completion)
                }
                Some(Step::Hang) => futures_util::future::pending().await,
                None => Err("The script has no more model rounds.".into()),
            }
        })
    });
    (model, complete)
}

fn adapter(
    workspace: &Path,
    data: &Path,
    complete: Complete,
    generation: Rc<RefCell<String>>,
) -> (PuppyOneAgentAdapter, Events) {
    adapter_reporting(workspace, data, complete, generation, Rc::default())
}

fn adapter_reporting(
    workspace: &Path,
    data: &Path,
    complete: Complete,
    generation: Rc<RefCell<String>>,
    persisted: Events,
) -> (PuppyOneAgentAdapter, Events) {
    let events: Events = Rc::default();
    let readiness = native_kernel_readiness(&data.to_string_lossy(), "/bin/sh").unwrap();
    let mut options = PiAdapterOptions::new(
        readiness,
        &workspace.to_string_lossy(),
        PUPPYONE_AGENT_RUNTIME_DESCRIPTOR.clone(),
        String::new(),
    );
    let sink = events.clone();
    options.on_event = Rc::new(move |event| sink.borrow_mut().push(event));
    options.project_instruction_loader = Some(Rc::new(|_| Ok(None)));
    options.spawner = Some(native_kernel_spawner(complete));
    options.on_session_persisted = Some(Rc::new(move |identity| {
        persisted.borrow_mut().push(identity)
    }));
    (
        PuppyOneAgentAdapter::new(options, Some(port(generation))).unwrap(),
        events,
    )
}

async fn until(events: &Events, kind: &str) -> Value {
    for _ in 0..1_000 {
        if let Some(event) = events.borrow().iter().find(|e| e["type"] == kind) {
            return event.clone();
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let seen: Vec<Value> = events.borrow().iter().map(|e| e["type"].clone()).collect();
    panic!("no {kind} event; saw {seen:?}");
}

fn kinds(events: &Events) -> Vec<String> {
    events
        .borrow()
        .iter()
        .filter_map(|e| e["type"].as_str().map(str::to_string))
        .collect()
}

fn directories() -> (tempfile::TempDir, tempfile::TempDir) {
    (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap())
}

fn root(dir: &tempfile::TempDir) -> std::path::PathBuf {
    std::fs::canonicalize(dir.path()).unwrap()
}

#[path = "../../../../../../../tests/regression/agent/integration/po_providers/runtimes/puppyone_agent/native_kernel/tests.rs"]
mod integration_tests;

#[cfg(feature = "native-probes")]
#[path = "../../../../../../../tests/regression/agent/native/po_providers/runtimes/puppyone_agent/native_kernel/tests.rs"]
mod e2e_native_tests;
