//! Whom a Host bills for PuppyOne compute, and how it gets a model token
//! without ever holding a person's credential.
use super::*;
use crate::agent::model_connections::fake_managed_cloud::{self, SharedCloud};
use crate::runtime::config::ServerConfig;
use crate::runtime::file_keys::{FileKeys, key_dir};
use crate::runtime::testing::{ACCOUNT, DEVICE, provision_at};
use po_client::server_access::identity::{
    CALLER_DEVICE_HEADER, CALLER_SIGNATURE_HEADER, CALLER_TIMESTAMP_HEADER,
};
use po_server_runtime::service::{Person, PersonSession};
use serde_json::{Value, json};
use std::path::Path;

const INSTANCE: &str = "6b1f0c3a-5d4e-4f2a-9b8c-7d6e5f4a3b2c";

/// The App, lending its signed-in person to the Host.
struct App {
    session: Mutex<Option<PersonSession>>,
    asked: Mutex<Vec<String>>,
}
impl Person for App {
    fn session(&self) -> Option<PersonSession> {
        self.session.lock().unwrap().clone()
    }
    fn api(&self, _: &str, _: &str, _: Option<Value>) -> Result<Value, String> {
        Err("not in this test".into())
    }
    fn model_token(&self, user_id: &str) -> Result<Value, String> {
        self.asked.lock().unwrap().push(user_id.to_owned());
        Ok(json!({"token": "pmt1.from-the-app", "expires_at": 4_000_000_000u64}))
    }
}

fn config(data_dir: &Path, headless: bool, deployment: Option<&str>) -> ServerConfig {
    let mut args = vec![
        "--data-dir".to_string(),
        data_dir.to_string_lossy().into_owned(),
    ];
    if headless {
        args.push("--headless".into());
    }
    if let Some(api) = deployment {
        args.extend(["--deployment".to_string(), api.to_string()]);
    }
    ServerConfig::from_args(args, |_| None, || unreachable!(), "0.6.0").unwrap()
}

#[test]
fn on_a_persons_computer_the_apps_person_is_billed_as_they_allow() {
    let temp = tempfile::tempdir().unwrap();
    let service = ServerService::new(
        state_dir(temp.path()),
        vec![],
        "0.6.0",
        None,
        FileKeys::shared(key_dir(temp.path())),
        None,
    );
    let slot: ServerSlot = Arc::new(Mutex::new(Arc::downgrade(&service)));
    let access = server_model_access(
        &config(temp.path(), false, None),
        FileKeys::shared(key_dir(temp.path())),
        slot,
    );

    // No App connected: no one to bill.
    assert!(access.reload().is_none());

    let app = Arc::new(App {
        session: Mutex::new(Some(PersonSession {
            user_id: ACCOUNT.into(),
            session_generation: format!("{INSTANCE}:7"),
            api_base_url: "https://api.puppyone.ai/api/v1".into(),
            payments: true,
        })),
        asked: Mutex::default(),
    });
    service.set_person(Some(app.clone()));
    let session = access.reload().unwrap();
    assert!(session.payments);
    assert_eq!(session.binding.user, ACCOUNT);
    assert_eq!(session.binding.instance.to_string(), INSTANCE);
    assert_eq!(session.binding.epoch, 7);
    assert_eq!(
        session.binding.environment.api(),
        "https://api.puppyone.ai/api/v1"
    );

    // The App asks for the token, for the person the Host bills.
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let token = runtime.block_on(access.token(&session.binding)).unwrap();
    assert_eq!(token, "pmt1.from-the-app");
    assert_eq!(*app.asked.lock().unwrap(), vec![ACCOUNT.to_owned()]);

    // Payments off in the App: nothing is billed.
    app.session.lock().unwrap().as_mut().unwrap().payments = false;
    assert!(!access.reload().unwrap().payments);

    // Signed out.
    *app.session.lock().unwrap() = None;
    assert!(access.reload().is_none());
    service.dispose();
}

fn managed_cloud(runtime: &tokio::runtime::Runtime) -> (SharedCloud, String) {
    let cloud: SharedCloud = Arc::default();
    let origin = runtime.block_on(fake_managed_cloud::serve(cloud.clone()));
    (cloud, format!("{origin}/api/v1"))
}

#[test]
fn a_cloud_computer_bills_its_owner_with_a_token_it_signs_for_itself() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let (cloud, api) = managed_cloud(&runtime);
    let temp = tempfile::tempdir().unwrap();
    let workspace = temp.path().join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    provision_at(temp.path(), &workspace, &api);

    let access = server_model_access(
        &config(temp.path(), true, Some(&api)),
        FileKeys::shared(key_dir(temp.path())),
        ServerSlot::default(),
    );
    let session = access.reload().unwrap();
    assert!(session.payments);
    assert_eq!(session.binding.user, ACCOUNT);
    assert_eq!(session.binding.environment.api(), api);

    let token = runtime.block_on(access.token(&session.binding)).unwrap();
    assert_eq!(token, "pmt1.fake-1");
    let cloud = cloud.lock().unwrap();
    let asked = cloud.to(
        "POST",
        &format!("/api/v1/hosts/devices/{DEVICE}/model-token"),
    );
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].header(CALLER_DEVICE_HEADER), Some(DEVICE));
    assert_eq!(asked[0].header(OWNER_HEADER), Some(ACCOUNT));
    assert!(asked[0].header(CALLER_TIMESTAMP_HEADER).is_some());
    assert!(asked[0].header(CALLER_SIGNATURE_HEADER).is_some());
    // No person's credential is ever sent.
    assert!(asked[0].header("authorization").is_none());
}

#[test]
fn a_device_of_another_deployment_is_not_billed() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (_cloud, api) = managed_cloud(&runtime);
    let temp = tempfile::tempdir().unwrap();
    let workspace = temp.path().join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    provision_at(temp.path(), &workspace, &api);
    let access = server_model_access(
        &config(
            temp.path(),
            true,
            Some("https://elsewhere.puppyone.ai/api/v1"),
        ),
        FileKeys::shared(key_dir(temp.path())),
        ServerSlot::default(),
    );
    assert!(access.reload().is_none());
}
