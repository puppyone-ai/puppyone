#![allow(dead_code, unused_imports)]
//! `tests/integration/agent/security/electron.agent-ipc-authorization.test.mjs`
//! and `tests/integration/agent/references/electron.agent-reference-ipc.test.mjs`:
//! the request entry authorizes roots and references before the service.
use crate::agent::application::agent_requests::{AgentRequestService, AgentRequests};
use crate::agent::application::ports::Pending;
use crate::agent::application::tests_support::run_local;
use crate::agent::contract::operation_error::read_agent_operation_failure;
use crate::agent::contract::protocol::{AgentOperation, AgentRequest, CreateSession};
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::runtime::sender::Sender;
use crate::agent::storage::agent_attachment_store::{AgentAttachmentStore, AttachmentStoreOptions};
use crate::agent::tooling::connections::local_agent_inventory::{
    LocalAgentInventoryOptions, create_local_agent_inventory,
};
use crate::agent::tooling::connections::tools::local_agent_tool_registry::LocalAgentToolDescriptor;
use crate::clock;
use base64::Engine;
use core::prelude::v1::test;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

type Calls = Rc<RefCell<Vec<(String, u64, Value, Option<String>)>>>;
type StartTurn = Rc<dyn Fn(Value) -> AgentResult<Value>>;

/// `createMockAgentService()`: records each call; `startTurn` is scripted.
struct FakeService {
    calls: Calls,
    start_turn: StartTurn,
    capabilities: Value,
    create_error: Option<AgentError>,
}

impl FakeService {
    fn record(
        &self,
        method: &str,
        sender: &Sender,
        request: Value,
        root: Option<String>,
    ) -> Pending<Value> {
        self.calls
            .borrow_mut()
            .push((method.into(), sender.id(), request.clone(), root));
        if method == "createSession"
            && let Some(error) = self.create_error.clone()
        {
            return Box::pin(async move { Err(error) });
        }
        let value = match method {
            "createSession" | "resumeSession" => ipc_snapshot(),
            "openSession" => json!({ "status": "opened", "snapshot": ipc_snapshot() }),
            "steerTurn" => json!({ "sessionId": "s", "turnId": "t", "accepted": true }),
            "resolveQuestion" => json!({ "requestId": "r", "resolved": true }),
            "startTurn" => {
                let result = (self.start_turn)(request);
                return Box::pin(async move { result });
            }
            _ => Value::Null,
        };
        Box::pin(async move { Ok(value) })
    }
}

macro_rules! recorded {
    ($($name:ident => $method:literal),* $(,)?) => {
        $(fn $name(&self, sender: &Sender, request: Value, root: String) -> Pending<Value> {
            self.record($method, sender, request, Some(root))
        })*
    };
}

impl AgentRequestService for FakeService {
    fn discover_providers(
        &self,
        sender: &Sender,
        request: Value,
        root: Option<String>,
    ) -> Pending<Value> {
        self.record("discoverProviders", sender, request, root)
    }
    fn list_models(&self, sender: &Sender, request: Value, root: Option<String>) -> Pending<Value> {
        self.record("listModels", sender, request, root)
    }
    fn read_account(
        &self,
        sender: &Sender,
        request: Value,
        root: Option<String>,
    ) -> Pending<Value> {
        self.record("readAccount", sender, request, root)
    }
    recorded! {
        create_session => "createSession",
        resume_session => "resumeSession",
        open_session => "openSession",
        replay => "replay",
        attach_session => "attachSession",
        acknowledge_session => "acknowledgeSession",
        read_session_watermark => "readSessionWatermark",
        detach_session => "detachSession",
        list_sessions => "listSessions",
        fork_session => "forkSession",
        rename_session => "renameSession",
        archive_session => "archiveSession",
        delete_session => "deleteSession",
        close_session => "closeSession",
        start_turn => "startTurn",
        steer_turn => "steerTurn",
        interrupt_turn => "interruptTurn",
        compact_session => "compactSession",
        resolve_approval => "resolveApproval",
        resolve_question => "resolveQuestion",
    }
    fn get_reference_input_capabilities(
        &self,
        _sender: &Sender,
        _session_id: Option<Value>,
        _root: String,
    ) -> Pending<Value> {
        let capabilities = self.capabilities.clone();
        Box::pin(async move { Ok(capabilities) })
    }
}

/// `ipcSnapshot()`.
fn ipc_snapshot() -> Value {
    let actor =
        crate::agent::domain::agent_session_actor::AgentSessionActor::new(Default::default())
            .unwrap();
    let now = clock::now_iso();
    let snapshot = actor.snapshot();
    crate::agent::contract::js::Obj::new()
        .set("cursor", snapshot.cursor)
        .set("control", snapshot.control)
        .set("display", snapshot.display.to_value())
        .set("timeline", snapshot.timeline)
        .set(
            "session",
            json!({
                "id": "session-1",
                "runtimeId": "codex",
                "provider": "codex",
                "providerSessionId": "thread-1",
                "workspaceRoot": "/canonical/workspace",
                "title": "Session",
                "createdAt": now,
                "updatedAt": now,
                "terminalState": "idle",
                "selectedModel": null,
                "activeTurnId": null,
                "lastSequence": 0,
            }),
        )
        .set("account", Value::Null)
        .set("models", json!([]))
        .set("capabilities", Value::Null)
        .set("events", json!([]))
        .set("partial", false)
        .set("firstAvailableSequence", 0)
        .set("lastSequence", 0)
        .build()
}

/// `semanticReferenceCapabilities()`.
fn semantic_reference_capabilities() -> Value {
    json!({
        "schemaVersion": 1,
        "workspace": { "files": true, "directories": true },
        "attachments": {
            "image": { "accepted": true, "mimeTypes": ["image/png"] },
            "text": { "accepted": false },
            "audio": { "accepted": false },
            "video": { "accepted": false },
            "binary": { "accepted": false },
        },
        "limits": { "maxCount": 32, "maxBytesPerReference": 26214400, "maxTotalBytes": 26214400 },
        "steer": false,
        "attachmentOnly": false,
    })
}

fn open_capabilities() -> Value {
    json!({
        "schemaVersion": 1,
        "workspace": { "files": true, "directories": true },
        "attachments": {
            "image": { "accepted": true },
            "text": { "accepted": true },
            "audio": { "accepted": true },
            "video": { "accepted": true },
            "binary": { "accepted": true },
        },
        "limits": { "maxCount": 32, "maxBytesPerReference": 26214400, "maxTotalBytes": 26214400 },
        "steer": false,
        "attachmentOnly": false,
    })
}

fn sender(id: u64) -> Sender {
    Sender::new(id, Rc::new(|_| {}))
}

/// `clientHandler(handler)`: a failure envelope becomes an error.
async fn call(
    handlers: &AgentRequests,
    sender: &Sender,
    operation: AgentOperation,
    request: Value,
) -> AgentResult<Value> {
    let response = handlers.handle_transport(sender, operation, &request).await;
    match read_agent_operation_failure(&response).map_err(AgentError::from)? {
        Some(failure) => Err(AgentError::new(
            failure["message"]
                .as_str()
                .unwrap_or("Agent operation failed."),
        )),
        None => Ok(response),
    }
}

fn handlers_for(
    service: Rc<FakeService>,
    workspace: Option<String>,
    store: Option<AgentAttachmentStore>,
) -> AgentRequests {
    AgentRequests {
        agent_service: service,
        local_agent_inventory: Some(
            create_local_agent_inventory(LocalAgentInventoryOptions {
                tool_descriptors: Some(vec![LocalAgentToolDescriptor {
                    id: "codex".into(),
                    installation_id: None,
                    display_name: "Codex".into(),
                    executable_names: Some(vec!["codex".into()]),
                    probe: Some(Rc::new(|_| Box::pin(async { Ok(json!({})) }))),
                    unavailable_message: "Codex unavailable.".into(),
                }]),
                resolve_candidate: Some(Rc::new(|_, _| Box::pin(async { Ok(None) }))),
                ..Default::default()
            })
            .unwrap(),
        ),
        authorize_workspace_root: Rc::new(move |_sender, requested| {
            let workspace = workspace.clone();
            Box::pin(async move {
                match workspace {
                    Some(workspace) if requested == workspace => Ok(workspace),
                    Some(_) => Err(AgentError::new("Workspace mismatch")),
                    None if requested == "/workspace" => Ok("/canonical/workspace".into()),
                    None => Err(AgentError::new("Requested workspace root does not match")),
                }
            })
        }),
        resolve_workspace_resource: None,
        attachment_store: store,
        pick_workspace_paths: None,
    }
}

fn fake_service(start_turn: StartTurn, capabilities: Value) -> (Rc<FakeService>, Calls) {
    let calls: Calls = Rc::default();
    (
        Rc::new(FakeService {
            calls: calls.clone(),
            start_turn,
            capabilities,
            create_error: None,
        }),
        calls,
    )
}

// ---------------------------------------------------------------------------
// Agent reference IPC authorization.

fn staging(root: &Path) -> AgentAttachmentStore {
    AgentAttachmentStore::new(AttachmentStoreOptions {
        root_path: root.join("staging"),
        ..Default::default()
    })
    .unwrap()
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn last_start(calls: &Calls) -> Value {
    calls
        .borrow()
        .iter()
        .rev()
        .find(|(method, ..)| method == "startTurn")
        .map(|(_, _, request, _)| request.clone())
        .unwrap()
}

#[test]
fn delivers_a_pathless_image_through_main_authorization_to_every_native_image_encoder() {
    crate::install();
    run_local(async {
        let root = tempfile::tempdir().unwrap();
        let workspace = root.path().join("workspace");
        std::fs::create_dir(&workspace).unwrap();
        let store = staging(root.path());
        let bytes = base64::engine::general_purpose::STANDARD
            .decode("iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAEUlEQVR4AWP8DwQMQMDEAAUAPfgEADYYS7QAAAAASUVORK5CYII=")
            .unwrap();
        let (service, calls) = fake_service(
            Rc::new(|_| Ok(json!({ "sessionId": "image-session", "turnId": "image-turn" }))),
            open_capabilities(),
        );
        let handlers = handlers_for(service, Some(text(&workspace)), Some(store.clone()));
        let owner = sender(41);
        let draft = call(&handlers, &owner, AgentOperation::StageReferences, json!({
            "rootPath": text(&workspace), "epoch": "image-draft",
            "sources": [{ "name": "clipboard.png", "bytes": crate::agent::contract::js::uint8array(&bytes) }],
        }))
        .await
        .unwrap()[0]
            .clone();
        call(&handlers, &owner, AgentOperation::StartTurn, json!({
            "rootPath": text(&workspace), "sessionId": "image-session", "prompt": "Describe the image",
            "referenceEpoch": "image-draft", "references": [draft],
        }))
        .await
        .unwrap();
        let references = last_start(&calls)["references"]
            .as_array()
            .cloned()
            .unwrap();
        let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
        let codex = crate::agent::runtimes::codex::codex_reference_input::build_codex_turn_input(
            "Describe the image",
            &references,
            Some(&text(&workspace)),
        )
        .unwrap();
        let image = codex
            .iter()
            .find(|block| block["type"] == "localImage")
            .unwrap();
        assert_eq!(
            std::fs::read(image["path"].as_str().unwrap()).unwrap(),
            bytes
        );
        let claude =
            crate::agent::runtimes::claude::claude_prompt_input::build_claude_user_message_content(
                "Describe the image",
                &references,
                &text(&workspace),
            )
            .unwrap();
        let claude_image = claude
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["type"] == "image")
            .unwrap()
            .clone();
        assert_eq!(claude_image["source"]["data"], encoded.as_str());
        let pi = crate::agent::protocols::pi_rpc::pi_prompt_input::build_pi_turn_input(
            "Describe the image",
            &references,
            Some(&text(&workspace)),
            None,
        )
        .unwrap();
        assert_eq!(pi.images[0]["data"], encoded.as_str());
        let profile = crate::agent::protocols::acp::acp_prompt_input::AcpReferenceProfile {
            image: true,
            embedded_text: false,
        };
        let materialized =
            crate::agent::protocols::acp::acp_prompt_input::materialize_acp_references(
                &references,
                profile,
            )
            .unwrap();
        let acp = crate::agent::protocols::acp::acp_prompt_input::build_acp_prompt_blocks(
            "Describe the image",
            None,
            &materialized,
            &text(&workspace),
            profile,
        )
        .unwrap();
        assert_eq!(
            acp.iter().find(|b| b["type"] == "image").unwrap()["data"],
            encoded.as_str()
        );
        store.close().await;
    });
}
