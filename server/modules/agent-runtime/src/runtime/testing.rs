//! A provisioned cloud computer and the Cloud's relay, in memory, for the
//! Server's tests.
use crate::runtime::file_keys::{FileKeys, key_dir};
use crate::workspace::hosts::connector::{Gateway, Refused};
use crate::workspace::hosts::process::state_dir;
use crate::workspace::hosts::remote::Socket;
use crate::workspace::hosts::service::{Gateways, ServerService, Person, PersonSession};
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex};

pub const ACCOUNT: &str = "1e8a6c52-2222-4b3a-9c3f-6b5a4c3d2e1f";
pub const DEVICE: &str = "0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f";
pub const API: &str = "https://api.puppyone.ai/api/v1";

/// The control plane provisioning a cloud computer of the Cloud at its API
/// base: the owner's account registers the device and its workspace folder.
pub struct Provisioner(pub String);
impl Person for Provisioner {
    fn session(&self) -> Option<PersonSession> {
        Some(PersonSession {
            user_id: ACCOUNT.into(),
            session_generation: "g1".into(),
            api_base_url: self.0.clone(),
            payments: false,
        })
    }
    fn api(&self, method: &str, route: &str, body: Option<Value>) -> Result<Value, String> {
        Ok(match (method, route) {
            ("POST", "/hosts/devices") => json!({"device_id": DEVICE}),
            ("POST", _) => json!({"folder_id": body.unwrap_or_default()["folder_id"]}),
            _ => json!({}),
        })
    }
}

/// The relay in memory: it records each device that asks for a challenge
/// and turns it away, so the Server keeps trying.
#[derive(Clone, Default)]
pub struct Relay(pub Arc<Mutex<Vec<String>>>);
impl Gateway for Relay {
    fn challenge(&self, device: &str, _: Value) -> BoxFuture<'static, Result<Value, Refused>> {
        self.0.lock().unwrap().push(device.to_string());
        Box::pin(async {
            Err(Refused {
                status: 503,
                ..Refused::default()
            })
        })
    }
    fn connect(&self, _: url::Url) -> BoxFuture<'static, Result<Box<dyn Socket>, String>> {
        Box::pin(async { Err("relay in memory".into()) })
    }
    fn authorities(&self) -> BoxFuture<'static, Result<Vec<String>, String>> {
        Box::pin(async { Ok(vec![]) })
    }
    fn deployment(&self) -> &str {
        API
    }
}

pub fn gateways(relay: &Relay) -> Gateways {
    let relay = relay.clone();
    Arc::new(move |_: &str| Arc::new(relay.clone()) as Arc<dyn Gateway>)
}

/// What provisioning leaves on the cloud computer's disk: the Server's state
/// with an active device, and the device key in a private file.
pub fn provision(data_dir: &Path, workspace: &Path) {
    provision_at(data_dir, workspace, API);
}

/// [`provision`] for the Cloud at `api`.
pub fn provision_at(data_dir: &Path, workspace: &Path, api: &str) {
    let host = ServerService::new(
        state_dir(data_dir),
        vec![],
        "0.6.0",
        Some(gateways(&Relay::default())),
        FileKeys::shared(key_dir(data_dir)),
        None,
    );
    host.configure(api).unwrap();
    host.set_person(Some(Arc::new(Provisioner(api.to_string()))));
    let owner = host.identity_register("Cloud computer", "linux").unwrap();
    assert_eq!(owner.device_id, DEVICE);
    host.registry_register(DEVICE, workspace, "workspace", false)
        .unwrap();
    host.connect(&owner).unwrap();
    host.dispose();
}


/// Waits (up to 30 s) until `done`, failing with `what`.
pub fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "{what}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Calls `method` on the Server serving `data_dir` over its control channel
/// (as the desktop app does), once that channel is open.
pub fn control_call(data_dir: &Path, method: &str) -> Value {
    use crate::workspace::hosts::{control, remote::runtime};
    let dir = state_dir(data_dir);
    let mut app = None;
    wait_until("the control channel opens", || {
        app = runtime()
            .block_on(control::connect(
                &dir,
                "desktop",
                Arc::new(|_, _| Box::pin(async { Ok(Value::Null) })),
                Arc::new(|_, _| {}),
                || {},
            ))
            .ok();
        app.is_some()
    });
    runtime()
        .block_on(app.unwrap().call(method, json!({})))
        .unwrap_or(Value::Null)
}

/// Asks the Server serving `data_dir` to shut down.
pub fn shut_down(data_dir: &Path) {
    control_call(data_dir, "shutdown");
}
