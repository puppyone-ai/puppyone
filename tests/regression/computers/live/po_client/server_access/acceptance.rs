//! Two computers against the real Cloud (`two-computer-acceptance`): this
//! process is both. Computer A is PuppyOne Server (device key, registry,
//! device connection, SSH server, the folder sandbox); computer B is the
//! access side. Both are the same person, signed in with a Supabase password
//! grant in place of the browser; everything after the token is this
//! repository's code. Run explicitly:
//!
//! ```text
//! cargo test -p po-client --features live-tests -- two_computers_share_a_folder_through_the_real_cloud
//! ```
//!
//! Needs `ACCEPT_ACCOUNT_FILE` (`{"email","password"}`) and
//! `ACCEPT_SUPABASE_FILE` (`{"SUPABASE_URL","SUPABASE_ANON_KEY"}`); the API is
//! `ACCEPT_API` (qubits by default). The devices it registers are removed at
//! the end.
#![cfg(test)]
use po_server_runtime::{
    connector::State,
    process_channel::Mechanism,
    registry::Execution,
    service::{Person, PersonSession, ServerService},
};
use super::{
    protocol::{GitRequest, Request},
    identity::{DeviceIdentity, KeyStore, MemoryKeys, Owner},
    ServerError,
    connections::{FolderEvent, ServerConnections, runtime},
};
use crate::{
    cloud_access::gateway::{AccessGateway, Socket},
    server_access::terminal::Output,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub(crate) struct Account {
    pub api: String,
    pub token: String,
    pub user: String,
    /// The grant itself (`refresh_token`, `user.email`).
    pub grant: Value,
    http: reqwest::Client,
}
impl Account {
    pub(crate) fn sign_in() -> Self {
        let home = crate::platform::paths::home_dir();
        assert!(!home.as_os_str().is_empty(), "home directory");
        let read = |var: &str, default: &str| -> Value {
            let path = std::env::var_os(var)
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| home.join(".secrets").join(default));
            serde_json::from_slice(&std::fs::read(path).expect("acceptance secrets")).unwrap()
        };
        let account = read("ACCEPT_ACCOUNT_FILE", "qubits-e2e-colleague.json");
        let supabase = read("ACCEPT_SUPABASE_FILE", "qubits-supabase-public.json");
        let api = std::env::var("ACCEPT_API")
            .unwrap_or_else(|_| "https://qubits-api.puppyone.ai/api/v1".into());
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap();
        let grant: Value = runtime().block_on(async {
            http.post(format!(
                "{}/auth/v1/token?grant_type=password",
                supabase["SUPABASE_URL"].as_str().unwrap()
            ))
            .header("apikey", supabase["SUPABASE_ANON_KEY"].as_str().unwrap())
            .json(&json!({"email": account["email"], "password": account["password"]}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap()
        });
        Self {
            api,
            token: grant["access_token"].as_str().expect("signed in").into(),
            user: grant["user"]["id"].as_str().unwrap().into(),
            grant,
            http,
        }
    }
    async fn call_with_headers(
        &self,
        method: &str,
        route: &str,
        body: Option<Value>,
        headers: &[(String, String)],
    ) -> Result<Value, (u16, String)> {
        let method = reqwest::Method::from_bytes(method.as_bytes()).unwrap();
        let mut request = self
            .http
            .request(method, format!("{}{route}", self.api))
            .bearer_auth(&self.token);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(|e| (0, e.to_string()))?;
        let status = response.status().as_u16();
        let text = response.text().await.unwrap_or_default();
        if (200..300).contains(&status) {
            Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
        } else {
            Err((status, text))
        }
    }
    fn inventory(&self) -> Result<Value, ServerError> {
        let request = crate::cloud_access::devices::inventory_request();
        self.blocking(request.method.as_str(), &request.path, request.body)
            .map_err(|(status, _)| ServerError {
                status,
                ..ServerError::new("directory_unavailable")
            })
    }

    fn blocking(
        &self,
        method: &str,
        route: &str,
        body: Option<Value>,
    ) -> Result<Value, (u16, String)> {
        self.blocking_with_headers(method, route, body, &[])
    }
    fn blocking_with_headers(
        &self,
        method: &str,
        route: &str,
        body: Option<Value>,
        headers: &[(String, String)],
    ) -> Result<Value, (u16, String)> {
        let call = self.call_with_headers(method, route, body, headers);
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => tokio::task::block_in_place(|| handle.block_on(call)),
            Err(_) => runtime().block_on(call),
        }
    }
}
/// Computer A's App, lending its person to its host.
struct App(Arc<Account>);
impl Person for App {
    fn session(&self) -> Option<PersonSession> {
        Some(PersonSession {
            user_id: self.0.user.clone(),
            session_generation: "accept".into(),
            api_base_url: self.0.api.clone(),
            payments: false,
        })
    }
    fn api(&self, method: &str, route: &str, body: Option<Value>) -> Result<Value, String> {
        self.0
            .blocking(method, route, body)
            .map_err(|(status, text)| format!("{status} {text}"))
    }
}
/// Computer B has its own disposable device, as required by the certificate
/// and tunnel endpoints. Keep its key in memory, away from the OS keychain.
struct Access {
    account: Arc<Account>,
    identity: DeviceIdentity,
    owner: Owner,
}

struct TestDevice {
    account: Arc<Account>,
    device_id: String,
    _directory: tempfile::TempDir,
}

impl Drop for TestDevice {
    fn drop(&mut self) {
        let path = format!("/hosts/devices/{}", self.device_id);
        if self.account.blocking("DELETE", &path, None).is_err() {
            eprintln!("Access device {} cleanup failed", self.device_id);
            assert!(std::thread::panicking(), "access device cleanup failed");
        }
    }
}

impl Access {
    fn registered() -> (Self, TestDevice) {
        Self::register(Arc::new(Account::sign_in()))
    }

    fn register(account: Arc<Account>) -> (Self, TestDevice) {
        let directory = tempfile::tempdir().unwrap();
        let identity = DeviceIdentity::new(
            directory.path().join("access.json"),
            Box::new(MemoryKeys::default()),
            &account.api,
        );
        // A uses the legacy registration. B exercises the same signed DeviceId
        // contract as the desktop and keeps the registration for caller proofs.
        let profile = uuid::Uuid::new_v4();
        let name = "Rust acceptance B";
        let platform = po_transport::control::platform();
        let owner = identity
            .register_named(
                &account.user,
                false,
                Some((name.to_owned(), platform.to_owned())),
                Some(profile),
                |public_key, proof| {
                    let registration = account
                        .blocking(
                            "POST",
                            "/hosts/devices",
                            Some(json!({
                                "name": name,
                                "public_key": public_key,
                                "platform": platform,
                                "identity": proof.expect("signed DeviceId"),
                            })),
                        )
                        .map_err(|(status, _)| format!("register access device: HTTP {status}"))?;
                    assert_eq!(registration["device_id"], json!(profile));
                    registration["registration_id"]
                        .as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| "missing registration id".to_owned())
                },
            )
            .unwrap();
        let guard = TestDevice {
            account: account.clone(),
            device_id: owner.device_id.clone(),
            _directory: directory,
        };
        (
            Self {
                account,
                identity,
                owner,
            },
            guard,
        )
    }
    fn headers(&self, scope: &str, target: &str) -> Vec<(String, String)> {
        self.identity
            .caller_proof_headers(&self.owner, scope, target)
            .unwrap()
    }
}

impl AccessGateway for Access {
    fn revoke(&self, device: &str) -> Result<Value, ServerError> {
        self.account
            .blocking("DELETE", &format!("/hosts/devices/{device}"), None)
            .map_err(|(s, _)| ServerError {
                status: s,
                ..ServerError::new("folder_unavailable")
            })
    }
    fn catalog(&self) -> Result<Value, ServerError> {
        self.account.inventory()
    }
    fn certificate(&self, device: &str, public_key: &str) -> Result<Value, ServerError> {
        let path = format!("/hosts/devices/{device}/ssh-certificate");
        let headers = self.headers("ssh-certificate", device);
        self.account
            .blocking_with_headers(
                "POST",
                &path,
                Some(json!({"public_key": public_key})),
                &headers,
            )
            .map_err(|(status, _)| ServerError {
                status,
                ..ServerError::new("folder_unavailable")
            })
    }
    fn origin(&self) -> url::Url {
        let api = url::Url::parse(&self.account.api).unwrap();
        url::Url::parse(&api.origin().ascii_serialization()).unwrap()
    }
    fn tunnel(&self, url: &url::Url) -> Result<Box<dyn Socket>, ServerError> {
        let routes = crate::cloud_access::account::Routes::new().unwrap();
        let bearer = format!("version.bearer.{}", self.account.token);
        let folder = url
            .path()
            .strip_prefix("/api/v1/hosts/folders/")
            .and_then(|suffix| suffix.strip_suffix("/tunnel"))
            .expect("tunnel folder");
        let proof = self.headers("tunnel", folder);
        let connect = routes.websocket(
            url,
            Some(("version.v1", &bearer)),
            &proof,
            Duration::from_secs(20),
        );
        let connected = match tokio::runtime::Handle::try_current() {
            Ok(handle) => tokio::task::block_in_place(|| handle.block_on(connect)),
            Err(_) => runtime().block_on(connect),
        };
        connected
            .map(|socket| Box::new(socket) as Box<dyn Socket>)
            .map_err(|e| {
                eprintln!("tunnel refused: {e}");
                ServerError::new("tunnel_unavailable")
            })
    }
}

fn step(name: &str, started: Instant) {
    eprintln!("[acceptance] {name} ({} ms)", started.elapsed().as_millis());
}
fn wait(what: &str, limit: Duration, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + limit;
    while !ready() {
        assert!(Instant::now() < deadline, "{what} did not happen");
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn two_computers_share_a_folder_through_the_real_cloud() {
    assert!(
        Mechanism::detect().is_some(),
        "this acceptance requires the actual execution sandbox"
    );
    let started = Instant::now();
    let account = Arc::new(Account::sign_in());
    step("signed in", started);
    let temp = tempfile::tempdir().unwrap();
    let folder = crate::platform::paths::canonical_user_path(temp.path()).unwrap().join("accept-notes");
    std::fs::create_dir(&folder).unwrap();
    let image: Vec<u8> = (0..=255u8).cycle().take(70_000).collect();
    std::fs::write(folder.join("note.md"), "hello from A\n").unwrap();
    std::fs::write(folder.join("image.bin"), &image).unwrap();
    // Computer A: its host.
    let keys = Arc::new(MemoryKeys::default());
    struct Same(Arc<MemoryKeys>);
    impl KeyStore for Same {
        fn put(&self, i: &str, s: &[u8]) -> Result<(), String> {
            self.0.put(i, s)
        }
        fn get(&self, i: &str) -> Result<Option<Vec<u8>>, String> {
            self.0.get(i)
        }
        fn delete(&self, i: &str) -> Result<(), String> {
            self.0.delete(i)
        }
    }
    // This protocol fixture runs without the app composition root. Inject
    // the folder backends directly, keeping real sandboxing for both paths.
    let sandbox = Mechanism::detect();
    let authority = super::access::AgentAuthority::Guest;
    let modules = po_server_runtime::process::ServerModules {
        files: Some(po_server_runtime::process::FilesModule {
            available: || true,
            ..po_server_files::module()
        }),
        git: Some(|sandbox| Some(Arc::new(po_server_runtime::git::GitService::new(sandbox)))),
        terminal: Some(|sandbox| sandbox),
        ..Default::default()
    };
    let supported = modules.folder_access(authority, sandbox.is_some(), false);
    let host = po_server_runtime::testing::folder_server(
        temp.path().join("host-service"),
        vec![temp.path().join("app-data")],
        env!("CARGO_PKG_VERSION"),
        Arc::new(move || Box::new(Same(keys.clone())) as Box<dyn KeyStore>),
        sandbox,
        authority,
        modules,
    );
    host.set_person(Some(Arc::new(App(account.clone()))));
    host.configure(&account.api).unwrap();
    let owner = host
        .identity_register("Rust acceptance A", po_transport::control::platform())
        .unwrap();
    step(&format!("device {} registered", owner.device_id), started);
    let cleanup = {
        let (account, device) = (account.clone(), owner.device_id.clone());
        move || {
            let removed = account.blocking("DELETE", &format!("/hosts/devices/{device}"), None);
            assert!(
                removed.is_ok(),
                "test device {device} cleanup failed: {removed:?}"
            );
        }
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        use crate::application::computers::{PeerPresence, directory::ComputerDirectory, parse_catalog};

        // B is signed in independently but has no registration, no keys, no
        // shared directory and no local Server. A can still be discovered.
        let controller = Arc::new(Account::sign_in());
        let mut directory = ComputerDirectory::default();
        let mut observe = |presence, folder: Option<&str>| {
            let ticket = directory.begin().unwrap();
            let devices = parse_catalog(&controller.inventory().unwrap()).unwrap();
            assert_eq!(directory.finish(ticket, Ok(devices)), Some(false));
            let peer = directory
                .peers()
                .find(|p| p.device.registration() == owner.device_id)
                .expect("A must appear before B enables local access");
            assert_eq!(peer.presence, presence);
            assert_eq!(peer.reachable(), presence == PeerPresence::Online);
            match folder {
                None => assert!(peer.paths.is_empty()),
                Some(id) => assert!(peer.paths.iter().any(|path| path.id == id)),
            }
        };
        observe(PeerPresence::Offline, None);
        step(
            "B sees offline A with neither computer sharing folders",
            started,
        );
        let shared = host
            .registry_register(&owner.device_id, &folder, "accept-notes", true)
            .unwrap();
        let folder_id = shared["folderId"].as_str().unwrap().to_owned();
        host.connect(&owner).unwrap();
        wait("A online", Duration::from_secs(30), || {
            host.status()["state"] == State::Online.as_str()
        });
        step("A online", started);
        observe(PeerPresence::Online, Some(&folder_id));
        step("B sees A online without registering this computer", started);
        // Keep the subsequent compatibility test for a registered desktop.
        let (access, _device) = Access::register(controller);
        let servers = ServerConnections::new(Arc::new(access));
        let devices = runtime().block_on(servers.catalog()).unwrap();
        let device = devices
            .iter()
            .find(|d| d.id == owner.device_id)
            .expect("A in the catalog");
        assert!(device.online);
        assert!(device.folders.iter().any(|f| f.id == folder_id));
        step("B sees A online with its folder", started);
        let request = |request: Request| runtime().block_on(servers.request(&folder_id, &request));
        let connecting = Instant::now();
        runtime().block_on(servers.files(&folder_id)).unwrap();
        eprintln!(
            "[acceptance] SSH through the tunnel in {} ms",
            connecting.elapsed().as_millis()
        );
        let reading = Instant::now();
        let read = request(Request::Read {
            path: "image.bin".into(),
        })
        .unwrap();
        eprintln!(
            "[acceptance] 70 KB read in {} ms",
            reading.elapsed().as_millis()
        );
        assert_eq!(
            STANDARD
                .decode(read["content_base64"].as_str().unwrap())
                .unwrap(),
            image,
            "byte exact"
        );
        let started_read = Instant::now();
        let note = request(Request::Read {
            path: "note.md".into(),
        })
        .unwrap();
        eprintln!(
            "[acceptance] read latency {} ms",
            started_read.elapsed().as_millis()
        );
        step("B reads byte-exact", started);
        let revision = note["revision"].as_str().unwrap().to_owned();
        request(Request::Write {
            path: "note.md".into(),
            content_base64: STANDARD.encode("edited on B\n"),
            expected_revision: Some(Some(revision.clone())),
        })
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(folder.join("note.md")).unwrap(),
            "edited on B\n"
        );
        let conflict = request(Request::Write {
            path: "note.md".into(),
            content_base64: STANDARD.encode("stale\n"),
            expected_revision: Some(Some(revision)),
        })
        .unwrap_err();
        assert_eq!(conflict.status, 409);
        let refused = request(Request::Read {
            path: "../outside".into(),
        })
        .unwrap_err();
        assert_eq!(refused.code, "invalid_path");
        request(Request::Mkdir {
            path: "made-on-b".into(),
        })
        .unwrap();
        assert!(folder.join("made-on-b").is_dir());
        step("B edits, conflicts and is refused outside", started);
        // A change on A reaches B's watch.
        let events = Arc::new(Mutex::new(Vec::<FolderEvent>::new()));
        let seen = events.clone();
        let watcher = servers.clone();
        let id = folder_id.clone();
        runtime().spawn(async move {
            watcher
                .watch(&id, move |event| {
                    seen.lock().unwrap().push(event);
                    true
                })
                .await
        });
        wait("the watch", Duration::from_secs(20), || {
            !events.lock().unwrap().is_empty()
        });
        std::fs::write(folder.join("from-a.md"), "x").unwrap();
        wait("the change on B", Duration::from_secs(20), || {
            events.lock().unwrap().iter().any(|e| {
                matches!(e, FolderEvent::Change { paths, reset } if *reset || paths.iter().any(|p| p == "from-a.md"))
            }) && events.lock().unwrap().len() >= 2
        });
        step("A's change reaches B", started);
        // A terminal there, once A allows it (only where it has a sandbox).
        if supported.execution.terminal {
            host.registry_set_execution(
                &owner,
                &folder_id,
                Execution { terminal: true, git: true, agent: false },
            )
            .unwrap();
            let revision = runtime()
                .block_on(servers.catalog())
                .unwrap()
                .into_iter()
                .find(|d| d.id == owner.device_id)
                .and_then(|d| d.folders.into_iter().find(|f| f.id == folder_id))
                .unwrap()
                .revision;
            account
                .blocking(
                    "PATCH",
                    &format!("/hosts/devices/{}/folders/{folder_id}", owner.device_id),
                    Some(
                        json!({"name": "accept-notes", "writable": true, "terminal": true,
                        "git": true, "agent": false, "expected_revision": revision}),
                    ),
                )
                .unwrap();
            servers.close(&folder_id);
            let output = runtime().block_on(async {
                let access = servers.access(&folder_id).await.unwrap();
                let mut session = access.session("shell", 80, 24).await.unwrap();
                session.input(b"echo $((40 + 2)); exit\n").await;
                let mut text = String::new();
                while let Ok(Output::Data(bytes)) =
                    tokio::time::timeout(Duration::from_secs(20), session.next()).await
                {
                    text.push_str(&String::from_utf8_lossy(&bytes));
                }
                text
            });
            assert!(output.contains("42"), "{output}");
            let status = request(Request::Git(GitRequest {
                op: "status".into(),
                ..Default::default()
            }))
            .unwrap();
            assert_eq!(status["isRepo"], false);
            // Consent withdrawn here: nothing more runs.
            host.registry_set_execution(&owner, &folder_id, Execution::default())
                .unwrap();
            let refused = runtime().block_on(async {
                let access = servers.access(&folder_id).await?;
                access.session("shell", 80, 24).await.map(|_| ())
            });
            assert!(refused.is_err());
            step("a sandboxed terminal there, then withdrawn", started);
        }
        // Unshared on A: B can no longer reach it.
        host.registry_remove(&owner.device_id, &folder_id).unwrap();
        servers.close(&folder_id);
        let gone = request(Request::List {
            path: String::new(),
        })
        .unwrap_err();
        eprintln!(
            "[acceptance] after unsharing: {} {}",
            gone.code, gone.status
        );
        assert!(matches!(
            gone.code.as_str(),
            "folder_unavailable" | "device_offline" | "tunnel_unavailable"
        ));
        step("unshared", started);
        host.stop_sharing().unwrap();
    }));
    host.dispose();
    cleanup();
    if let Err(panic) = result {
        std::panic::resume_unwind(panic);
    }
}

/// Interop, one way: a folder a TypeScript host shares
/// (`ACCEPT_INTEROP_FOLDER`), read and edited from this access side.
#[test]
fn a_folder_a_typescript_host_shares_opens_here() {
    let folder = std::env::var("ACCEPT_INTEROP_FOLDER").expect("the TypeScript host's folder id");
    let (access, _device) = Access::registered();
    let servers = ServerConnections::new(Arc::new(access));
    let request = |request: Request| runtime().block_on(servers.request(&folder, &request));
    let read = request(Request::Read {
        path: "note.md".into(),
    })
    .unwrap();
    let text = String::from_utf8(
        STANDARD
            .decode(read["content_base64"].as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(text, "shared by the TypeScript host\n");
    request(Request::Write {
        path: "note.md".into(),
        content_base64: STANDARD.encode("written by the Rust access side\n"),
        expected_revision: Some(Some(read["revision"].as_str().unwrap().into())),
    })
    .unwrap();
    let list = request(Request::List {
        path: String::new(),
    })
    .unwrap();
    assert!(
        list["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["name"] == "note.md")
    );
    let saved = request(Request::Read {
        path: "note.md".into(),
    })
    .unwrap();
    assert_eq!(
        STANDARD
            .decode(saved["content_base64"].as_str().unwrap())
            .unwrap(),
        b"written by the Rust access side\n"
    );
    let conflict = request(Request::Write {
        path: "note.md".into(),
        content_base64: STANDARD.encode("stale Rust access write\n"),
        expected_revision: Some(Some(read["revision"].as_str().unwrap().into())),
    })
    .unwrap_err();
    assert_eq!(conflict.status, 409);
    assert!(
        request(Request::Read {
            path: "../outside".into()
        })
        .is_err()
    );
    assert_eq!(
        request(Request::Read {
            path: "note.md".into()
        })
        .unwrap()["content_base64"],
        saved["content_base64"]
    );
    let git = request(Request::Git(GitRequest {
        op: "status".into(),
        ..Default::default()
    }));
    assert!(
        git.is_err(),
        "Git must be refused without execution consent"
    );
    servers.close(&folder);
}

/// Interop, the other way: a folder this host shares, read and edited by
/// the TypeScript access side (`ACCEPT_TS_ACCESS`, a Node script).
#[test]
fn a_folder_this_host_shares_opens_from_typescript() {
    let script = std::env::var("ACCEPT_TS_ACCESS").expect("the TypeScript access script");
    let account = Arc::new(Account::sign_in());
    let temp = tempfile::tempdir().unwrap();
    let folder = crate::platform::paths::canonical_user_path(temp.path()).unwrap().join("interop");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("note.md"), "shared by the Rust host\n").unwrap();
    let host = ServerService::new(
        temp.path().join("host-service"),
        vec![],
        env!("CARGO_PKG_VERSION"),
        None,
        Arc::new(|| Box::new(MemoryKeysOnce::get()) as Box<dyn KeyStore>),
        Mechanism::detect(),
    );
    host.set_person(Some(Arc::new(App(account.clone()))));
    host.configure(&account.api).unwrap();
    let owner = host
        .identity_register("Rust interop host", po_transport::control::platform())
        .unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let shared = host
            .registry_register(&owner.device_id, &folder, "interop", true)
            .unwrap();
        let folder_id = shared["folderId"].as_str().unwrap().to_owned();
        host.connect(&owner).unwrap();
        wait("the host online", Duration::from_secs(30), || {
            host.status()["state"] == State::Online.as_str()
        });
        let output = crate::platform::process::command("node")
            .arg(&script)
            .arg(&folder_id)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        eprintln!("[interop] TypeScript access side: {text}");
        eprintln!("{}", String::from_utf8_lossy(&output.stderr));
        assert!(output.status.success(), "TypeScript access process failed");
        let reply: Value = serde_json::from_str(text.trim().lines().last().unwrap()).unwrap();
        assert_eq!(reply["ok"], true);
        assert_eq!(reply["text"], "shared by the Rust host\n");
        assert_eq!(
            std::fs::read_to_string(folder.join("note.md")).unwrap(),
            "written by the TypeScript access side\n"
        );
    }));
    host.dispose();
    let removed = account.blocking(
        "DELETE",
        &format!("/hosts/devices/{}", owner.device_id),
        None,
    );
    assert!(
        removed.is_ok(),
        "interop device cleanup failed: {removed:?}"
    );
    if let Err(panic) = result {
        std::panic::resume_unwind(panic);
    }
}
/// One key store per test process, as a keychain would be.
struct MemoryKeysOnce;
impl MemoryKeysOnce {
    fn get() -> impl KeyStore {
        static KEYS: std::sync::OnceLock<Arc<MemoryKeys>> = std::sync::OnceLock::new();
        struct Shared(Arc<MemoryKeys>);
        impl KeyStore for Shared {
            fn put(&self, i: &str, s: &[u8]) -> Result<(), String> {
                self.0.put(i, s)
            }
            fn get(&self, i: &str) -> Result<Option<Vec<u8>>, String> {
                self.0.get(i)
            }
            fn delete(&self, i: &str) -> Result<(), String> {
                self.0.delete(i)
            }
        }
        Shared(KEYS.get_or_init(Arc::default).clone())
    }
}

/// Access an actual installed desktop Host, selected by a single-use test
/// folder. The helper in tools/verify-machine-access.py provisions the marker.
/// No default account or implicit model turn. Never edit a pre-existing file.
#[test]
fn an_installed_host_serves_a_disposable_cross_platform_workspace() {
    use crate::agent::contract::session_port::{
        DurableRunState, InputPart, SessionControlAction, SubmitTurn,
    };
    let Ok(code) = std::env::var("PUPPYONE_PAIR_CHECK") else {
        panic!("Run explicitly through tools/verify-machine-access.py check");
    };
    assert_eq!(uuid::Uuid::parse_str(&code).unwrap().to_string(), code);
    for key in ["ACCEPT_API", "ACCEPT_ACCOUNT_FILE", "ACCEPT_SUPABASE_FILE"] {
        assert!(
            !std::env::var(key)
                .expect("explicit test deployment and account")
                .is_empty()
        );
    }
    let mode = std::env::var("PUPPYONE_PAIR_MODE").unwrap();
    assert!(matches!(mode.as_str(), "files" | "agent"));
    let name = format!("PuppyOne-check-{code}");
    // Use a distinct access device and the same caller proofs as the desktop.
    // Keep its registration alive until both channels are done.
    let (access, _device) = Access::registered();
    let servers = ServerConnections::new(Arc::new(access));
    let catalog = runtime().block_on(servers.catalog()).unwrap();
    let candidates: Vec<_> = catalog
        .iter()
        .filter(|d| d.online)
        .flat_map(|d| {
            d.folders
                .iter()
                .filter(|f| f.name == name)
                .map(move |f| (d, f))
        })
        .collect();
    let [(device, folder)] = candidates.as_slice() else {
        panic!("Expected exactly one online test folder");
    };
    let id = &folder.id;
    servers.bind_folder(&device.id, id).unwrap();
    let request = |op: Request| runtime().block_on(servers.request(id, &op));
    let read = |path: &str| {
        let data = request(Request::Read { path: path.into() }).unwrap();
        (
            STANDARD
                .decode(data["content_base64"].as_str().unwrap())
                .unwrap(),
            data["revision"].as_str().unwrap().to_owned(),
        )
    };
    let (marker, _) = read("分享方.txt");
    let expected = format!("{}\r\n{code}\r\n", device.platform);
    assert_eq!(
        marker,
        expected.as_bytes(),
        "Host marker or platform mismatch"
    );
    let path = "访问方 👋.md";
    let write = |text: &str, revision| {
        request(Request::Write {
            path: path.into(),
            content_base64: STANDARD.encode(text),
            expected_revision: Some(revision),
        })
    };
    write("v1\r\n", None).expect("use a fresh check folder for each pairing");
    let (_, first) = read(path);
    write("v2\r\n", Some(first.clone())).unwrap();
    assert_eq!(write("stale", Some(first)).unwrap_err().status, 409);
    assert_eq!(
        request(Request::Read {
            path: "../outside".into()
        })
        .unwrap_err()
        .code,
        "invalid_path"
    );
    servers.close(id);
    assert_eq!(read(path).0, b"v2\r\n");
    if mode == "agent" {
        let provider = std::env::var("PUPPYONE_PAIR_PROVIDER").expect("choose a test provider");
        assert!(!provider.trim().is_empty());
        let client = runtime()
            .block_on(servers.agent_session(id))
            .expect("Agent grant required");
        runtime().block_on(client.capabilities()).unwrap();
        let nonce = uuid::Uuid::new_v4().to_string();
        let request_id = uuid::Uuid::new_v4().to_string();
        let mut run = runtime().block_on(client.submit(SubmitTurn {
            request_id: request_id.clone(),
            provider_id: Some(provider),
            parts: vec![InputPart::Text {
                text: format!("Create only the new file result.txt in the current workspace with exactly this single line: {nonce}. Do not include the period. Then finish."),
            }],
            ..Default::default()
        })).unwrap();
        let deadline = Instant::now() + Duration::from_secs(180);
        while !run.state.is_terminal() {
            if Instant::now() >= deadline {
                let _ =
                    runtime().block_on(client.control(run.id.clone(), SessionControlAction::Stop));
                panic!("Agent did not finish in three minutes");
            }
            std::thread::sleep(Duration::from_millis(750));
            run = runtime()
                .block_on(client.receipt(request_id.clone()))
                .unwrap()
                .unwrap();
        }
        assert_eq!(run.state, DurableRunState::Succeeded);
        assert_eq!(
            String::from_utf8(read("result.txt").0).unwrap().trim(),
            nonce
        );
        eprintln!("On the sharing computer, turn off Agent and keep file access enabled.");
        wait("Agent withdrawal", Duration::from_secs(120), || {
            !client.is_open()
        });
        assert!(runtime().block_on(servers.agent_session(id)).is_err());
        assert_eq!(read(path).0, b"v2\r\n");
    } else {
        assert!(
            runtime().block_on(servers.agent_session(id)).is_err(),
            "expected files only"
        );
    }
    let open = runtime().block_on(servers.files(id)).unwrap();
    eprintln!("Now stop sharing the test folder on the sharing computer.");
    wait("folder removal", Duration::from_secs(120), || {
        runtime().block_on(servers.catalog()).is_ok_and(|devices| {
            !devices
                .iter()
                .any(|d| d.folders.iter().any(|f| &f.id == id && f.state == "active"))
        })
    });
    assert!(
        runtime()
            .block_on(open.request(&Request::Read { path: path.into() }))
            .is_err()
    );
    servers.close(id);
    assert!(request(Request::Read { path: path.into() }).is_err());
    println!(
        "\nPAIR_OK {} {} {mode} {code}",
        po_transport::control::platform(),
        device.platform
    );
}
