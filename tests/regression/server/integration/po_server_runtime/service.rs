use super::super::identity::MemoryKeys;
use super::*;

const ACCOUNT: &str = "1e8a6c52-2222-4b3a-9c3f-6b5a4c3d2e1f";
const DEVICE: &str = "0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f";
const API: &str = "https://api.puppyone.ai/api/v1";

/// The App's person in memory: what the host asked of the Cloud.
#[derive(Default)]
struct App(Mutex<Vec<(String, String, Option<Value>)>>);
impl Person for App {
    fn verify_recovery(
        &self,
        expected: &PersonSession,
        device: Option<&str>,
    ) -> Result<bool, String> {
        assert_eq!(self.session().as_ref(), Some(expected));
        assert!(device.is_none());
        Ok(false)
    }
    fn session(&self) -> Option<PersonSession> {
        Some(PersonSession {
            user_id: ACCOUNT.into(),
            session_generation: "g1".into(),
            api_base_url: API.into(),
            payments: false,
        })
    }
    fn api(&self, method: &str, route: &str, body: Option<Value>) -> Result<Value, String> {
        assert!(is_registration_route(route), "{route}");
        self.0
            .lock()
            .unwrap()
            .push((method.into(), route.into(), body.clone()));
        Ok(match (method, route) {
            ("POST", "/hosts/devices")
                if body.as_ref().is_some_and(|v| v.get("identity").is_some()) =>
            {
                json!({"device_id": body.unwrap()["identity"]["device_id"], "registration_id": DEVICE})
            }
            ("POST", "/hosts/devices") => json!({"device_id": DEVICE}),
            ("POST", route) if route.ends_with("/attachments") => {
                let body = body.unwrap();
                json!({"id":body["id"], "removed":body["action"]=="remove"})
            }
            ("POST", _) => {
                let body = body.unwrap();
                json!({"folder_id": body["folder_id"], "is_home": body.get("personal_home").is_some()})
            }
            _ => json!({}),
        })
    }
}

/// Sharing a folder from here: this computer registers once, the folder
/// is registered without its path, its consent stays here, and removing
/// it denies here before the Cloud is told.
#[test]
fn this_computer_shares_a_folder_through_the_apps_person() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path())
        .unwrap()
        .join("notes");
    std::fs::create_dir(&root).unwrap();
    let keys: Keys = {
        let shared = Arc::new(MemoryKeys::default());
        Arc::new(move || {
            let shared = shared.clone();
            struct Same(Arc<MemoryKeys>);
            impl KeyStore for Same {
                fn put(&self, item: &str, secret: &[u8]) -> Result<(), String> {
                    self.0.put(item, secret)
                }
                fn get(&self, item: &str) -> Result<Option<Vec<u8>>, String> {
                    self.0.get(item)
                }
                fn delete(&self, item: &str) -> Result<(), String> {
                    self.0.delete(item)
                }
            }
            Box::new(Same(shared)) as Box<dyn KeyStore>
        })
    };
    let gateways: Gateways = Arc::new(|_| Arc::new(Unreachable));
    let host = ServerService::new(
        temp.path().join("host"),
        vec![],
        "0.4.0",
        Some(gateways),
        keys,
        None,
    );
    assert!(
        host.identity_register("Mac", "darwin").is_err(),
        "not configured"
    );
    host.configure(API).unwrap();
    assert!(
        host.identity_register("Mac", "darwin")
            .unwrap_err()
            .contains("sign in")
    );
    let app = Arc::new(App::default());
    host.set_person(Some(app.clone()));
    let owner = host.identity_register("Mac", "darwin").unwrap();
    assert_eq!(owner.device_id, DEVICE);
    let registered = host
        .registry_register(DEVICE, &root, "notes", true)
        .unwrap();
    let folder = registered["folderId"].as_str().unwrap().to_owned();
    let asked = app.0.lock().unwrap().clone();
    assert_eq!(asked[1].1, format!("/hosts/devices/{DEVICE}/folders"));
    assert!(
        !asked[1].2.as_ref().unwrap().to_string().contains("notes/"),
        "no path leaves this computer"
    );
    host.set_paused(true).unwrap();
    host.connect(&owner).unwrap();
    let status = host.status();
    assert_eq!(status["paused"], true);
    assert_eq!(status["folders"][0]["folderId"], folder.as_str());
    assert_eq!(status["folders"][0]["execution"]["terminal"], false);
    assert_eq!(status["supported"]["write"], true);
    assert_eq!(status["supported"]["execution"]["terminal"], false);
    let denied = host
        .registry_set_execution(
            &owner,
            &folder,
            Execution {
                terminal: true,
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(denied, "sandbox_unavailable");
    assert_eq!(host.status()["folders"][0]["execution"]["terminal"], false);
    assert!(host.registry_remove(DEVICE, &folder).unwrap().is_some());
    assert_eq!(app.0.lock().unwrap().last().unwrap().0, "DELETE");
    assert!(host.status()["folders"].as_array().unwrap().is_empty());
    assert!(ServerService::has_state(&temp.path().join("host")));
}

/// A Cloud this computer cannot reach: the connection keeps trying.
struct Unreachable;
impl Gateway for Unreachable {
    fn challenge(
        &self,
        _: &str,
        _: Value,
    ) -> futures_util::future::BoxFuture<'static, Result<Value, super::super::connector::Refused>>
    {
        Box::pin(async { Err(Default::default()) })
    }
    fn connect(
        &self,
        _: url::Url,
    ) -> futures_util::future::BoxFuture<
        'static,
        Result<Box<dyn super::super::relay::Socket>, String>,
    > {
        Box::pin(async { Err("offline".into()) })
    }
    fn authorities(&self) -> futures_util::future::BoxFuture<'static, Result<Vec<String>, String>> {
        Box::pin(async { Ok(vec![]) })
    }
    fn deployment(&self) -> &str {
        API
    }
}

/// Sharing belongs to the host, not the App: it keeps going with the
/// App gone and resumes by itself after a restart. A pause stops it and
/// survives a restart, keeping every folder. Signing out here stops it
/// (the identity stays) across restarts; someone else signing in does
/// not resume it, and the owner does.
#[test]
fn sharing_outlives_the_app_and_follows_who_is_signed_in() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path())
        .unwrap()
        .join("notes");
    std::fs::create_dir(&root).unwrap();
    let dir = temp.path().join("host");
    let shared = Arc::new(MemoryKeys::default());
    let host = || {
        let shared = shared.clone();
        let keys: Keys = Arc::new(move || {
            struct Same(Arc<MemoryKeys>);
            impl KeyStore for Same {
                fn put(&self, item: &str, secret: &[u8]) -> Result<(), String> {
                    self.0.put(item, secret)
                }
                fn get(&self, item: &str) -> Result<Option<Vec<u8>>, String> {
                    self.0.get(item)
                }
                fn delete(&self, item: &str) -> Result<(), String> {
                    self.0.delete(item)
                }
            }
            Box::new(Same(shared.clone())) as Box<dyn KeyStore>
        });
        let gateways: Gateways = Arc::new(|_: &str| Arc::new(Unreachable) as Arc<dyn Gateway>);
        ServerService::new(dir.clone(), vec![], "0.4.0", Some(gateways), keys, None)
    };
    let state = |host: &Arc<ServerService>| host.status()["state"].as_str().unwrap().to_owned();
    let first = host();
    first.configure(API).unwrap();
    first.set_person(Some(Arc::new(App::default())));
    let owner = first.identity_register("Mac", "darwin").unwrap();
    first
        .registry_register(DEVICE, &root, "notes", false)
        .unwrap();
    first.connect(&owner).unwrap();
    assert_ne!(state(&first), "off");
    // The App goes: sharing goes on.
    first.set_person(None);
    assert_ne!(state(&first), "off");
    // A restart with nobody signed in resumes by itself.
    first.dispose();
    let second = host();
    second.start();
    assert_ne!(state(&second), "off");
    assert_eq!(second.status()["active"]["deviceId"], DEVICE);
    // A pause stops it, and outlives a restart with its folders.
    second.set_paused(true).unwrap();
    assert_eq!(state(&second), "off");
    second.dispose();
    let third = host();
    third.start();
    assert_eq!(third.status()["paused"], true);
    assert_eq!(state(&third), "off");
    assert_eq!(third.status()["folders"][0]["name"], "notes");
    third.set_paused(false).unwrap();
    assert_ne!(state(&third), "off");
    // Signing out here stops it, across a restart.
    third.stop_sharing().unwrap();
    assert_eq!(state(&third), "off");
    third.dispose();
    let fourth = host();
    fourth.start();
    assert_eq!(state(&fourth), "off");
    // Someone else signing in does not resume it; the owner does.
    let stranger = Owner {
        account_id: "dddddddd-dddd-4ddd-8ddd-dddddddddddd".into(),
        device_id: DEVICE.into(),
    };
    fourth.connect(&stranger).unwrap();
    assert_eq!(state(&fourth), "off");
    fourth.connect(&owner).unwrap();
    assert_ne!(state(&fourth), "off");
    fourth.dispose();
}

#[test]
fn the_server_asks_the_app_only_for_its_own_routes() {
    let device = DEVICE;
    for route in [
        "/hosts/devices".to_owned(),
        format!("/hosts/devices/{device}"),
        format!("/hosts/devices/{device}/attachments"),
        format!("/hosts/devices/{device}/folders"),
        format!("/hosts/devices/{device}/folders/{device}"),
    ] {
        assert!(is_registration_route(&route), "{route}");
    }
    for route in [
        "/projects/".to_owned(),
        "/hosts".into(),
        format!("/hosts/devices/{device}/ssh-certificate"),
        format!("/hosts/devices/{device}/attachments/{device}"),
        format!("/hosts/devices/{device}/folders/{device}/x"),
        "/hosts/devicesX".into(),
    ] {
        assert!(!is_registration_route(&route), "{route}");
    }
}

#[test]
fn personal_sign_in_announces_once_without_a_path_and_removal_blocks_automatic_reentry() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("host");
    let host = ServerService::with_access(
        dir.clone(),
        vec![],
        "0.4.0",
        Some(Arc::new(|_| Arc::new(Unreachable))),
        Arc::new(|| Box::new(MemoryKeys::default())),
        None,
        FolderAccess::personal(true, false),
        super::super::access::AgentAuthority::PersonalOwner,
        super::super::process::ServerModules {
            execute: Some(Arc::new(super::super::testing::Plain)),
            ..Default::default()
        },
    );
    host.configure(API).unwrap();
    let params = json!({"name":"Mac", "accountId": ACCOUNT, "generation":"g1"});
    assert!(host.call("ensurePresence", &params).is_err());
    let app = Arc::new(App::default());
    host.set_person(Some(app.clone()));
    assert!(
        host.ensure_presence(ACCOUNT, "expired", "Mac", true)
            .is_err()
    );
    for _ in 0..2 {
        let status = host.call("ensurePresence", &params).unwrap();
        assert_eq!(status["registered"]["deviceId"], DEVICE);
        assert!(status["active"].is_null());
        assert_eq!(status["folders"], json!([]));
        assert!(host.services().unwrap().connector.is_active());
        assert!(host.services().unwrap().ssh.lock().unwrap().is_none());
        assert!(ServerService::active_device(&dir).is_none());
    }
    assert_eq!(app.0.lock().unwrap().len(), 1);
    let owner = host.identity_existing(ACCOUNT).unwrap().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path())
        .unwrap()
        .join("notes");
    std::fs::create_dir(&root).unwrap();
    let registered = host
        .registry_register(DEVICE, &root, "notes", true)
        .unwrap();
    host.connect(&owner).unwrap();
    assert!(host.services().unwrap().ssh.lock().unwrap().is_some());
    let before = host.status();
    assert!(
        host.call("rotateDeviceKey", &json!({"deviceId": ACCOUNT}))
            .is_err()
    );
    assert_eq!(
        host.call("rotateDeviceKey", &json!({"deviceId": DEVICE}))
            .unwrap()["deviceId"],
        DEVICE
    );
    let after = host.status();
    assert_eq!(before["instanceId"], after["instanceId"]);
    assert_eq!(before["active"], after["active"]);
    assert_eq!(before["folders"], after["folders"]);
    assert!(host.services().unwrap().ssh.lock().unwrap().is_some());
    host.registry_remove(DEVICE, registered["folderId"].as_str().unwrap())
        .unwrap();
    assert!(host.services().unwrap().connector.is_active());
    assert!(host.services().unwrap().ssh.lock().unwrap().is_none());
    assert!(host.status()["active"].is_null());
    host.stop_sharing().unwrap();
    assert!(host.status()["registered"].is_null());
    assert!(!host.services().unwrap().connector.is_active());
    host.call("ensurePresence", &params).unwrap();
    let machine = host.status()["machineId"].clone();
    assert!(machine.is_string());
    host.forget_revoked(&owner);
    let calls = app.0.lock().unwrap().len();
    assert!(host.call("ensurePresence", &params).is_err());
    assert!(host.identity_existing(ACCOUNT).unwrap().is_none());
    assert_eq!(host.status()["reconnectAccount"], ACCOUNT);
    assert!(!host.services().unwrap().connector.is_active());
    let mut stale = params.clone();
    stale["generation"] = json!("g0");
    assert!(host.call("reconnect", &stale).is_err());
    assert_eq!(app.0.lock().unwrap().len(), calls);
    assert_eq!(host.call("reconnect", &params).unwrap()["restart"], false);
    let status = host.status();
    assert_eq!(status["machineId"], machine);
    assert!(status["reconnectAccount"].is_null());
    assert!(status["active"].is_null());
    assert_eq!(status["registered"]["deviceId"], DEVICE);
    assert_eq!(status["folders"], json!([]));
    assert!(!host.services().unwrap().identity.allow_initial_home(&owner));
    assert!(host.call("reconnect", &params).is_err());
    host.dispose();
}

#[test]
fn signed_personal_home_serves_owner_files_and_agent_without_restoring_a_removed_home() {
    use super::super::{access::AgentAuthority, protocol::Capability};
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path())
        .unwrap()
        .join("CNM");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("identity.txt"), "CNM").unwrap();
    let mut host = ServerService::with_access(
        temp.path().join("host"),
        vec![],
        "0.4.0",
        Some(Arc::new(|_| Arc::new(Unreachable))),
        Arc::new(|| Box::new(MemoryKeys::default())),
        None,
        FolderAccess::for_server(true, false, AgentAuthority::PersonalOwner, true),
        AgentAuthority::PersonalOwner,
        super::super::process::ServerModules {
            execute: Some(Arc::new(super::super::testing::Plain)),
            files: Some(po_server_files::module()),
            ..Default::default()
        },
    );
    Arc::get_mut(&mut host).unwrap().personal_home = Some(root.clone());
    let app = Arc::new(App::default());
    host.set_person(Some(app.clone()));
    host.configure(API).unwrap();
    let params = json!({"name":"CNM", "accountId":ACCOUNT, "generation":"g1", "personalHome":true});
    host.set_paused(true).unwrap();
    assert_eq!(
        host.call("ensurePresence", &params).unwrap()["folders"],
        json!([])
    );
    host.set_paused(false).unwrap();
    let status = host.call("ensurePresence", &params).unwrap();
    assert_eq!(status["active"]["deviceId"], DEVICE);
    assert_eq!(status["folders"][0]["personalHome"], true);
    let id = status["folders"][0]["folderId"].as_str().unwrap();
    assert_eq!(
        host.call("ensurePresence", &params).unwrap()["folders"],
        status["folders"]
    );
    {
        let calls = app.0.lock().unwrap();
        let requests: Vec<_> = calls
            .iter()
            .filter(|(_, r, _)| r.ends_with("/folders"))
            .collect();
        assert_eq!(requests.len(), 1);
        let body = requests[0].2.as_ref().unwrap();
        assert_eq!(body["personal_home"], "initial");
        assert_eq!(body["folder_id"], id);
        assert!(body["signature"].is_string());
        assert!(!body.to_string().contains("CNM"));
    }
    let ssh = host
        .services()
        .unwrap()
        .ssh
        .lock()
        .unwrap()
        .clone()
        .unwrap();
    assert!(ssh.folders.is_personal_home(id, &root));
    use po_transport::protocol::Request;
    let files = ssh.files.as_ref().expect("configured file service");
    let list = Request::List { path: String::new() };
    assert_eq!(files.run(id, &list).unwrap()["display_path"], "~");
    assert_eq!(files.root(id, Capability::Agent).unwrap(), root);
    assert!(files.root(id, Capability::Shell).is_err());
    assert!(files.root(id, Capability::Git).is_err());
    assert_eq!(
        files.run(id, &list).unwrap()["entries"][0]["name"],
        "identity.txt"
    );
    files.run(id, &Request::Write {
        path: "from-mac.txt".into(),
        content_base64: "TWFj".into(),
        expected_revision: Some(None),
    }).unwrap();
    assert_eq!(std::fs::read(root.join("from-mac.txt")).unwrap(), b"Mac");
    assert!(
        files.run(id, &Request::Read { path: "../host/host-folder-registry.json".into() })
            .is_err()
    );
    host.registry_remove(DEVICE, id).unwrap();
    assert!(files.root(id, Capability::Agent).is_err());
    assert!(files.run(id, &list).is_err());
    assert_eq!(
        host.call("ensurePresence", &params).unwrap()["folders"],
        json!([])
    );
    host.dispose();
}

#[test]
fn device_exec_needs_explicit_local_consent_and_rotates_without_a_project_or_sandbox() {
    verify_consent(false);
}

#[test]
fn execute_only_consent_does_not_enable_folder_screen_or_agent_access() {
    verify_consent(true);
}

fn simulate_personal_profile(server: &mut Arc<ServerService>) {
    // A disposable Server with memory keys, no home, and no real capture or gateway
    // can simulate personal grants without changing the process-wide test profile.
    let fixture = Arc::get_mut(server).unwrap();
    assert!(fixture.personal_home.is_none());
    fixture.isolated_profile = true;
    assert!(!fixture.personal_device_available());
    assert!(!fixture.screen_available());
    assert!(!fixture.device_exec_available());
    fixture.isolated_profile = false;
}

fn verify_consent(minimal: bool) {
    let temp = tempfile::tempdir().unwrap();
    let mut host = ServerService::with_access(
        temp.path().join("host"),
        vec![],
        "0.4.0",
        Some(Arc::new(|_| Arc::new(Unreachable))),
        Arc::new(|| Box::new(MemoryKeys::default())),
        None,
        FolderAccess::personal(!minimal, false),
        super::super::access::AgentAuthority::PersonalOwner,
        super::super::process::ServerModules {
            execute: Some(Arc::new(super::super::testing::Plain)),
            server_version: Some("0.1.3"),
            screen: (!minimal).then_some(test_screen),
            agent_runtime: !minimal,
            files: (!minimal).then_some(super::super::process::FilesModule {
                available: || true,
                ..po_server_files::module()
            }),
            ..Default::default()
        },
    );
    simulate_personal_profile(&mut host);
    host.configure(API).unwrap();
    let change = |on: bool| host.call("setDeviceExec", &json!({"enabled": on}));
    assert!(change(true).is_err());
    host.set_person(Some(Arc::new(App::default())));
    let state = host
        .call(
            "ensurePresence",
            &json!({"name":"Mac", "accountId": ACCOUNT, "generation":"g1"}),
        )
        .unwrap();
    assert_eq!(state["appVersion"], "0.4.0");
    assert_eq!(state["hostVersion"], "0.1.3");
    if minimal {
        assert_eq!(state["folders"], json!([]));
        assert_eq!(state["supported"]["read"], false);
        assert!(state["screenMode"].is_null());
        assert!(
            host.call("setScreenAccess", &json!({"mode":"view"}))
                .is_err()
        );
        assert!(host.call("registryList", &json!({})).is_err());
    }
    if !host.device_exec_available() {
        assert!(change(true).is_err());
        return;
    }
    assert_eq!(state["deviceExec"], false);
    assert_eq!(change(true).unwrap()["deviceExec"], true);
    let old = host.sharing().device_exec.unwrap().1;
    let ssh = host
        .services()
        .unwrap()
        .ssh
        .lock()
        .unwrap()
        .clone()
        .unwrap();
    if minimal {
        assert!(ssh.git.is_none() && ssh.execution.is_none());
        assert!(ssh.agent_sessions.is_none() && ssh.agent_bridge_dir.is_none());
    }
    assert!(ssh.device_endpoint(&old).is_some());
    assert_eq!(change(false).unwrap()["deviceExec"], false);
    assert!(ssh.device_endpoint(&old).is_none());
    change(true).unwrap();
    assert_ne!(host.sharing().device_exec.unwrap().1, old);
    host.stop_sharing().unwrap();
    assert!(host.sharing().device_exec.is_none());
    host.dispose();
}

fn test_screen() -> Box<dyn super::super::screen::ScreenServer> {
    use super::super::screen::{Events, Policy, ScreenServer};
    struct NoCapture;
    impl ScreenServer for NoCapture {
        fn receive(
            &mut self,
            _: &Owner,
            _: Value,
            _: &Events,
            _: &Policy,
            _: Arc<dyn Fn(bool) + Send + Sync>,
        ) {
        }
    }
    Box::new(NoCapture)
}

#[test]
fn screen_only_requires_its_own_grant_and_never_starts_ssh() {
    let temp = tempfile::tempdir().unwrap();
    let mut host = ServerService::with_access(
        temp.path().join("host"),
        vec![],
        "0.4.0",
        Some(Arc::new(|_| Arc::new(Unreachable))),
        Arc::new(|| Box::new(MemoryKeys::default())),
        None,
        FolderAccess::personal(false, false),
        super::super::access::AgentAuthority::PersonalOwner,
        super::super::process::ServerModules {
            screen: Some(test_screen),
            ..Default::default()
        },
    );
    simulate_personal_profile(&mut host);
    host.configure(API).unwrap();
    let set = |mode: &str| host.call("setScreenAccess", &json!({"mode":mode}));
    assert!(set("view").is_err());
    host.set_person(Some(Arc::new(App::default())));
    let state = host
        .call(
            "ensurePresence",
            &json!({"name":"Mac", "accountId": ACCOUNT, "generation":"g1"}),
        )
        .unwrap();
    assert_eq!(state["screenMode"], "off");
    assert_eq!(set("view").unwrap()["screenMode"], "view");
    let grant = host.sharing().screen.unwrap();
    assert!(!grant.control);
    assert_eq!(
        host.screen_presence(&Some(grant.clone())),
        Some(grant.owner.clone())
    );
    let services = host.services().unwrap();
    services.connector.stop();
    *services.presence.lock().unwrap() = None;
    host.connect_active(&services);
    assert_eq!(
        services.presence.lock().unwrap().as_ref(),
        Some(&grant.owner)
    );
    assert!(
        host.call("setDeviceExec", &json!({"enabled":true}))
            .is_err()
    );
    assert!(host.call("registryList", &json!({})).is_err());
    assert!(host.services().unwrap().ssh.lock().unwrap().is_none());
    assert_eq!(set("control").unwrap()["screenMode"], "control");
    assert_ne!(host.sharing().screen.unwrap().revision, grant.revision);
    host.set_paused(true).unwrap();
    assert!(set("view").is_err());
    assert_eq!(set("off").unwrap()["screenMode"], "off");
    assert!(host.sharing().screen.is_none());
    host.dispose();
}

#[test]
fn attached_devices_require_the_current_session_and_sign_only_directory_metadata() {
    use super::super::access::AgentAuthority;
    let temp = tempfile::tempdir().unwrap();
    let host = ServerService::with_access(
        temp.path().join("host"),
        vec![],
        "0.4.0",
        Some(Arc::new(|_| Arc::new(Unreachable))),
        Arc::new(|| Box::new(MemoryKeys::default())),
        None,
        FolderAccess::personal(true, false),
        AgentAuthority::PersonalOwner,
        super::super::process::ServerModules {
            execute: Some(Arc::new(super::super::testing::Plain)),
            ..Default::default()
        },
    );
    let app = Arc::new(App::default());
    host.set_person(Some(app.clone()));
    host.configure(API).unwrap();
    let owner = host.identity_register("Mac", platform()).unwrap();
    let id = uuid::Uuid::new_v4();
    let mut params = json!({"accountId":ACCOUNT,"generation":"old","change":{
        "registration":DEVICE,"action":"add","attachment":{"id":id,"kind":"phone","adapter":"adb","name":"Pixel"}
    }});
    assert!(host.call("changeAttachment", &params).is_err());
    params["generation"] = json!("g1");
    params["change"]["registration"] = json!(id);
    assert!(host.call("changeAttachment", &params).is_err());
    params["change"]["registration"] = json!(DEVICE);
    assert_eq!(
        host.call("changeAttachment", &params).unwrap()["removed"],
        false
    );
    let calls = app.0.lock().unwrap().clone();
    let (_, route, body) = calls.last().unwrap();
    assert_eq!(route, &format!("/hosts/devices/{DEVICE}/attachments"));
    let body = body.as_ref().unwrap();
    assert_eq!(body.as_object().unwrap().len(), 7);
    let proof = format!(
        "puppyone-attachment-v1\n{ACCOUNT}\n{DEVICE}\n{id}\nadd\nphone\nadb\n{}\nPixel",
        body["timestamp"]
    );
    assert_eq!(
        body["signature"],
        host.services()
            .unwrap()
            .identity
            .sign(&owner, &proof)
            .unwrap()
    );
    params["change"]["action"] = json!("remove");
    assert_eq!(
        host.call("changeAttachment", &params).unwrap()["removed"],
        true
    );
    host.dispose();
}

#[test]
fn app_access_control_binds_current_desktop_and_upgrades_presence_without_human_services() {
    use po_contracts::apps::{
        Error, Reply, Request,
        access::{Edit, State},
    };
    use po_server_ports::apps::Apps;

    struct Inbox(PathBuf);
    impl Apps for Inbox {
        fn handle(&self, _: &str, _: Request) -> Reply {
            Err(Error::PermissionDenied)
        }
        fn access(
            &self,
            account: &str,
            device: &str,
            revision: u64,
            edit: Edit,
        ) -> Result<State, Error> {
            assert_eq!(account, ACCOUNT);
            assert_eq!(device, DEVICE);
            assert_eq!(revision, 0);
            assert!(matches!(edit, Edit::Requests(true)));
            std::fs::write(&self.0, b"on").unwrap();
            Ok(State {
                account: account.parse().unwrap(),
                device: device.parse().unwrap(),
                requests: true,
                revision: 1,
                ..Default::default()
            })
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let mut host = ServerService::with_access(
        tmp.path().join("host"),
        vec![],
        "0.4.0",
        Some(Arc::new(|_| Arc::new(Unreachable))),
        Arc::new(|| Box::new(MemoryKeys::default())),
        None,
        FolderAccess::personal(false, false),
        super::super::access::AgentAuthority::PersonalOwner,
        super::super::process::ServerModules {
            apps: Some(|path, account, _| {
                let marker = path.join("inbox");
                if account == "local" || marker.exists() {
                    Some(Arc::new(Inbox(marker)))
                } else {
                    None
                }
            }),
            ..Default::default()
        },
    );
    simulate_personal_profile(&mut host);
    host.configure(API).unwrap();
    let params = json!({"accountId":ACCOUNT,"generation":"g1","device":DEVICE,"revision":0,
        "edit":{"requests":true}});
    let apply = |p: &Value| host.call("appAccess", p);
    assert!(apply(&params).is_err());
    host.set_person(Some(Arc::new(App::default())));
    assert!(apply(&params).is_err());
    host.call(
        "ensurePresence",
        &json!({"name":"Mac","accountId":ACCOUNT,"generation":"g1"}),
    )
    .unwrap();
    for field in ["accountId", "generation", "device"] {
        let mut stale = params.clone();
        stale[field] = json!("other");
        assert!(apply(&stale).is_err());
    }
    if host.local_apps().is_none() {
        assert!(apply(&params).is_err());
        return;
    }
    assert!(host.services().unwrap().ssh.lock().unwrap().is_none());
    assert_eq!(apply(&params).unwrap()["requests"], true);
    assert!(
        host.services()
            .unwrap()
            .ssh
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .apps
            .is_some()
    );
    assert!(host.sharing().device_exec.is_none());
    assert!(host.sharing().active.is_none());
    assert!(host.call("registryList", &json!({})).is_err());
    host.stop_sharing().unwrap();
}
