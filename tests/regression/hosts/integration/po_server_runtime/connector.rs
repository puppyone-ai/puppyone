use po_workspace::workspace::hosts::ssh::Access;
use super::super::{
    identity::MemoryKeys,
    ssh::{Authorities, ServerIdentity, new_key, public_line},
};
use super::*;
use russh::keys::{PublicKey, ssh_key::certificate::CertType};

const ACCOUNT: &str = "1e8a6c52-2222-4b3a-9c3f-6b5a4c3d2e1f";
const DEVICE: &str = "0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f";

/// The Cloud's device side in memory: it checks the challenge and the
/// hello signatures with the registered key, says `ready`, and opens a
/// tunnel whose bytes it relays from its other side.
struct Cloud {
    public: Mutex<Option<String>>,
    socket: Mutex<Option<tokio::io::DuplexStream>>,
    revoke: bool,
}
impl Gateway for Cloud {
    fn challenge(&self, device: &str, body: Value) -> BoxFuture<'static, Result<Value, Refused>> {
        assert_eq!(device, DEVICE);
        let public = self.public.lock().unwrap().clone().unwrap();
        let revoke = self.revoke;
        Box::pin(async move {
            if revoke {
                return Err(Refused::from_response(
                    403,
                    &json!({"data":{"code":"device_revoked"}}),
                ));
            }
            let payload = challenge_payload(ACCOUNT, DEVICE, body["timestamp"].as_i64().unwrap());
            assert!(verify(
                &public,
                &payload,
                body["signature"].as_str().unwrap()
            ));
            Ok(json!({"challenge_id": uuid::Uuid::new_v4().to_string(),
                    "epoch": "3f1c2b4a-5d6e-4f70-8a9b-0c1d2e3f4a5b", "nonce": "n0nce"}))
        })
    }
    fn connect(&self, url: url::Url) -> BoxFuture<'static, Result<Box<dyn Socket>, String>> {
        assert_eq!(url.scheme(), "wss");
        let stream = self.socket.lock().unwrap().take().unwrap();
        Box::pin(async move {
            let (socket, _) = tokio_tungstenite::client_async("ws://localhost/", stream)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Box::new(socket) as Box<dyn Socket>)
        })
    }
    fn authorities(&self) -> BoxFuture<'static, Result<Vec<String>, String>> {
        Box::pin(async { Ok(vec![]) })
    }
    fn deployment(&self) -> &str {
        "https://api.puppyone.ai/api/v1"
    }
}
fn verify(public: &str, payload: &str, signature: &str) -> bool {
    use russh::keys::signature::Verifier as _;
    let key: [u8; 32] = STANDARD.decode(public).unwrap().try_into().unwrap();
    let signature = russh::keys::ssh_key::Signature::new(
        russh::keys::ssh_key::Algorithm::Ed25519,
        STANDARD.decode(signature).unwrap(),
    )
    .unwrap();
    russh::keys::ssh_key::public::Ed25519PublicKey(key)
        .verify(payload.as_bytes(), &signature)
        .is_ok()
}
struct Ca(PublicKey);
impl Authorities for Ca {
    fn keys(&self, _: bool) -> Vec<PublicKey> {
        vec![self.0.clone()]
    }
}

/// A shared folder reached the whole way: device challenge and hello
/// signed by the device key, `ready`, a tunnel the Cloud opens, and an
/// SSH session inside it that reads the folder.
#[test]
fn the_device_connection_serves_ssh_tunnels_for_shared_folders() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path())
        .unwrap()
        .join("notes");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("note.md"), "hello").unwrap();
    let deployment = "https://api.puppyone.ai/api/v1";
    let identity = Arc::new(DeviceIdentity::new(
        temp.path().join("id.json"),
        Box::new(MemoryKeys::default()),
        deployment,
    ));
    let public = Mutex::new(String::new());
    let owner = identity
        .register(ACCOUNT, |key| {
            *public.lock().unwrap() = key.into();
            Ok(DEVICE.into())
        })
        .unwrap();
    let registry = Arc::new(Registry::new(temp.path().join("reg.json"), deployment));
    let (folder, _) = registry
        .register(&owner, &root, "notes", false, |id, _, _| Ok(id.into()))
        .unwrap();
    let (cloud_end, device_end) = tokio::io::duplex(1024 * 1024);
    let gateway = Arc::new(Cloud {
        public: Mutex::new(Some(public.into_inner().unwrap())),
        socket: Mutex::new(Some(device_end)),
        revoke: false,
    });
    let ca = new_key();
    let key = identity.key(&owner).unwrap();
    let mut ssh = ServerSsh::new(
        Arc::new(ServerIdentity {
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            key: key.clone(),
        }),
        Arc::new(Ca(ca.public_key().clone())),
        Arc::new(super::super::registry::Shared {
            supported: super::super::access::FolderAccess::personal(true, true),
            registry: registry.clone(),
            owner: Arc::new(Mutex::new(Some(owner.clone()))),
        }),
        None,
    );
    let states = Arc::new(Mutex::new(Vec::new()));
    let seen = states.clone();
    let connector = Connector::new(
        gateway,
        identity,
        registry,
        "0.4.0",
        move |s| seen.lock().unwrap().push(s.state),
        |_| {},
    );
    ssh.enable_computer_cli(None);
    let grant = uuid::Uuid::new_v4().to_string();
    ssh.set_device_grant(Some(grant.clone()));
    connector.connect(owner.clone(), ssh.clone());
    let read = runtime().block_on(async move {
        let mut cloud = tokio_tungstenite::accept_async(cloud_end).await.unwrap();
        let hello: Value = match cloud.next().await.unwrap().unwrap() {
            Message::Text(text) => serde_json::from_str(&text).unwrap(),
            other => panic!("{other:?}"),
        };
        assert_eq!(hello["protocol"], 1);
        assert_eq!(hello["app_version"], "0.4.0");
        cloud
            .send(Message::Text(
                json!({"type": "ready", "epoch": hello["epoch"],"device_exec":1})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        for expected in [Some(grant.clone()), None] {
            let message = cloud.next().await.unwrap().unwrap();
            let frame: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
            assert_eq!(frame, json!({"type":"exec_grant","grant":expected}));
            if expected.is_some() {
                ssh.set_device_grant(None);
            }
        }
        cloud
            .send(Message::Text(
                json!({"type":"tunnel_open","stream":"stale","exec_grant":grant})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        let refused = cloud.next().await.unwrap().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(refused.to_text().unwrap()).unwrap()["type"],
            "tunnel_refused"
        );
        cloud
            .send(Message::Text(
                json!({"type": "tunnel_open", "stream": "s1", "folder_id": folder})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        // The access side's bytes, relayed as tunnel frames.
        let (client, relay) = tokio::io::duplex(1024 * 1024);
        let (mut relay_read, mut relay_write) = tokio::io::split(relay);
        let (to_cloud, mut frames) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        tokio::spawn(async move {
            let mut buffer = vec![0u8; 32 * 1024];
            while let Ok(n) = relay_read.read(&mut buffer).await {
                if n == 0 || to_cloud.send(buffer[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    Some(bytes) = frames.recv() => {
                        let frame = json!({"type": "tunnel_data", "stream": "s1",
                            "data": STANDARD.encode(bytes)});
                        if cloud.send(Message::Text(frame.to_string().into())).await.is_err() {
                            break;
                        }
                    }
                    message = cloud.next() => {
                        let Some(Ok(Message::Text(text))) = message else { break };
                        let frame: Value = serde_json::from_str(&text).unwrap();
                        if frame["type"] == "tunnel_data" {
                            let bytes = STANDARD.decode(frame["data"].as_str().unwrap()).unwrap();
                            if relay_write.write_all(&bytes).await.is_err() {
                                break;
                            }
                        }
                    }
                }
            }
        });
        let user = new_key();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let mut builder = russh::keys::ssh_key::certificate::Builder::new(
            [3u8; 16],
            user.public_key().key_data().clone(),
            now - 60,
            now + 300,
        )
        .unwrap();
        builder.cert_type(CertType::User).unwrap();
        builder.key_id(format!("user:{ACCOUNT}")).unwrap();
        builder.valid_principal(DEVICE).unwrap();
        let certificate = builder.sign(&ca).unwrap().to_openssh().unwrap();
        let access = Access::connect(client, &folder, user, &certificate, &public_line(&key))
            .await
            .unwrap();
        let files = access.files().await.unwrap();
        files
            .request(&super::super::protocol::Request::Read {
                path: "note.md".into(),
            })
            .await
            .unwrap()
    });
    assert_eq!(read["content_base64"], "aGVsbG8=");
    assert_eq!(connector.status().state, State::Online);
    assert_eq!(connector.status().tunnels, 1);
    connector.stop();
    assert_eq!(connector.status().state, State::Off);
    let seen = states.lock().unwrap().clone();
    assert!(
        seen.contains(&State::Connecting) && seen.contains(&State::Online),
        "{seen:?}"
    );
}

/// A Cloud whose challenge refusals the test scripts (a good answer
/// once the script is spent); every connection hands the test the
/// Cloud's end of the socket.
struct Scripted {
    public: Mutex<String>,
    script: Mutex<std::collections::VecDeque<Refused>>,
    timestamps: Mutex<Vec<i64>>,
    ends: Mutex<std::sync::mpsc::Sender<tokio::io::DuplexStream>>,
}
impl Gateway for Scripted {
    fn challenge(&self, device: &str, body: Value) -> BoxFuture<'static, Result<Value, Refused>> {
        assert_eq!(device, DEVICE);
        let timestamp = body["timestamp"].as_i64().unwrap();
        self.timestamps.lock().unwrap().push(timestamp);
        let refusal = self.script.lock().unwrap().pop_front();
        let payload = challenge_payload(ACCOUNT, DEVICE, timestamp);
        let signed = verify(
            &self.public.lock().unwrap(),
            &payload,
            body["signature"].as_str().unwrap(),
        );
        Box::pin(async move {
            assert!(signed);
            match refusal {
                Some(refused) => Err(refused),
                None => Ok(json!({"challenge_id": uuid::Uuid::new_v4().to_string(),
                        "epoch": uuid::Uuid::new_v4().to_string(), "nonce": "n0nce"})),
            }
        })
    }
    fn connect(&self, _: url::Url) -> BoxFuture<'static, Result<Box<dyn Socket>, String>> {
        let (cloud, device) = tokio::io::duplex(1024 * 1024);
        let _ = self.ends.lock().unwrap().send(cloud);
        Box::pin(async move {
            let (socket, _) = tokio_tungstenite::client_async("ws://localhost/", device)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Box::new(socket) as Box<dyn Socket>)
        })
    }
    fn authorities(&self) -> BoxFuture<'static, Result<Vec<String>, String>> {
        Box::pin(async { Ok(vec![]) })
    }
    fn deployment(&self) -> &str {
        "https://api.puppyone.ai/api/v1"
    }
}
type CloudSide = tokio_tungstenite::WebSocketStream<tokio::io::DuplexStream>;
/// A registered device sharing one folder, connected through
/// [`Scripted`] with `silent` as its silence limit.
struct Rig {
    connector: Connector,
    owner: Owner,
    ssh: ServerSsh,
    folder: String,
    gateway: Arc<Scripted>,
    ends: std::sync::mpsc::Receiver<tokio::io::DuplexStream>,
    revoked: Arc<Mutex<Vec<String>>>,
    _temp: tempfile::TempDir,
}
fn refusal(status: u16, code: Option<&str>, server_time: Option<i64>) -> Refused {
    Refused {
        status,
        code: code.map(str::to_owned),
        server_time,
    }
}
fn rig(silent: Duration) -> Rig {
    rig_retrying(silent, Duration::from_millis(50))
}
fn rig_retrying(silent: Duration, retry: Duration) -> Rig {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path())
        .unwrap()
        .join("notes");
    std::fs::create_dir(&root).unwrap();
    let deployment = "https://api.puppyone.ai/api/v1";
    let identity = Arc::new(DeviceIdentity::new(
        temp.path().join("id.json"),
        Box::new(MemoryKeys::default()),
        deployment,
    ));
    let public = Mutex::new(String::new());
    let owner = identity
        .register(ACCOUNT, |key| {
            *public.lock().unwrap() = key.into();
            Ok(DEVICE.into())
        })
        .unwrap();
    let registry = Arc::new(Registry::new(temp.path().join("reg.json"), deployment));
    let (folder, _) = registry
        .register(&owner, &root, "notes", false, |id, _, _| Ok(id.into()))
        .unwrap();
    let (sender, ends) = std::sync::mpsc::channel();
    let gateway = Arc::new(Scripted {
        public,
        script: Default::default(),
        timestamps: Default::default(),
        ends: Mutex::new(sender),
    });
    let key = identity.key(&owner).unwrap();
    let ssh = ServerSsh::new(
        Arc::new(ServerIdentity {
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            key,
        }),
        Arc::new(Ca(new_key().public_key().clone())),
        Arc::new(super::super::registry::Shared {
            supported: super::super::access::FolderAccess::personal(true, true),
            registry: registry.clone(),
            owner: Arc::new(Mutex::new(Some(owner.clone()))),
        }),
        None,
    );
    let revoked = Arc::new(Mutex::new(Vec::new()));
    let lost = revoked.clone();
    let connector = Connector::new(
        gateway.clone(),
        identity,
        registry,
        "0.4.0",
        |_| {},
        move |owner| lost.lock().unwrap().push(owner.device_id.clone()),
    )
    .timed(Timing {
        heartbeat: Duration::from_millis(50),
        silent,
        retry,
    });
    Rig {
        connector,
        owner,
        ssh,
        folder,
        gateway,
        ends,
        revoked,
        _temp: temp,
    }
}
impl Rig {
    fn connect(&self) {
        self.connector.connect(self.owner.clone(), self.ssh.clone());
    }
    fn challenges(&self) -> usize {
        self.gateway.timestamps.lock().unwrap().len()
    }
    fn script(&self, refusals: impl IntoIterator<Item = Refused>) {
        self.gateway.script.lock().unwrap().extend(refusals);
    }
    /// The Cloud's side of the next connection, `ready` sent.
    fn accept(&self) -> CloudSide {
        let end = self.ends.recv_timeout(Duration::from_secs(10)).unwrap();
        let cloud = runtime().block_on(async move {
            let mut cloud = tokio_tungstenite::accept_async(end).await.unwrap();
            let hello = next(&mut cloud).await;
            cloud
                .send(Message::Text(
                    json!({"type": "ready", "epoch": hello["epoch"]})
                        .to_string()
                        .into(),
                ))
                .await
                .unwrap();
            cloud
        });
        self.until("online", |s| s.state == State::Online);
        cloud
    }
    fn until(&self, what: &str, ready: impl Fn(&Status) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ready(&self.connector.status()) {
            assert!(
                Instant::now() < deadline,
                "{what}: {:?}",
                self.connector.status()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
/// The next frame the device sent that is not a heartbeat or a
/// tunnel's bytes (an SSH server greets each tunnel it is handed).
async fn next(cloud: &mut CloudSide) -> Value {
    loop {
        match tokio::time::timeout(Duration::from_secs(10), cloud.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                let frame: Value = serde_json::from_str(&text).unwrap();
                if frame["type"] != "heartbeat" && frame["type"] != "tunnel_data" {
                    return frame;
                }
            }
            Ok(Some(Ok(_))) => {}
            other => panic!("the device said nothing: {other:?}"),
        }
    }
}
fn send(cloud: &mut CloudSide, frame: Value) -> Value {
    runtime().block_on(async {
        cloud
            .send(Message::Text(frame.to_string().into()))
            .await
            .unwrap();
        next(cloud).await
    })
}

/// `refuses to connect without a registered account and device`: a
/// device this computer holds no key for never connects.
#[test]
fn only_a_registered_device_connects() {
    let rig = rig(Duration::from_secs(5));
    rig.connector.connect(
        Owner {
            account_id: ACCOUNT.into(),
            device_id: "1f2e3d4c-0000-4000-8000-000000000000".into(),
        },
        rig.ssh.clone(),
    );
    assert!(!rig.connector.is_active());
    assert_eq!(rig.connector.status().state, State::Off);
    assert_eq!(rig.challenges(), 0);
}

/// A bad signature, a clock that stays off, an unexplained 403 or an
/// outage are retried with the same identity, never taken for a
/// revocation; a clock that is off borrows the Cloud's once. Only a
/// revocation close or a `device_revoked` refusal stops for good.
#[test]
fn refusals_and_outages_are_retried_and_only_a_revocation_stops() {
    let rig = rig(Duration::from_secs(5));
    let skewed = 2_000_000_000;
    rig.script([
        refusal(401, Some("device_proof_invalid"), None),
        refusal(401, Some("device_clock_skew"), Some(5)),
        refusal(401, Some("device_clock_skew"), Some(5)),
        refusal(403, None, None),
        refusal(503, Some("device_unavailable"), None),
        refusal(401, Some("device_clock_skew"), Some(skewed)),
    ]);
    rig.connect();
    let mut cloud = rig.accept();
    assert!(rig.revoked.lock().unwrap().is_empty());
    let stamps = rig.gateway.timestamps.lock().unwrap().clone();
    assert_eq!(stamps.len(), 7, "{stamps:?}");
    // The skewed answer's retry came on the Cloud's clock.
    assert!((stamps[2] - 5).abs() <= 2, "{stamps:?}");
    assert!((stamps[6] - skewed).abs() <= 2, "{stamps:?}");
    // A revocation close stops it for good.
    runtime().block_on(async {
        cloud
            .send(Message::Close(Some(
                tokio_tungstenite::tungstenite::protocol::CloseFrame {
                    code: CloseCode::from(CLOSE_REVOKED),
                    reason: "".into(),
                },
            )))
            .await
            .unwrap()
    });
    rig.until("revoked", |s| s.state == State::Off);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!rig.connector.is_active());
    assert_eq!(rig.revoked.lock().unwrap().as_slice(), [DEVICE]);
    assert_eq!(rig.challenges(), 7);
    // So does a `device_revoked` refusal, after an outage retried.
    rig.script([
        refusal(503, Some("device_unavailable"), None),
        refusal(403, Some("device_revoked"), None),
    ]);
    rig.connect();
    let deadline = Instant::now() + Duration::from_secs(10);
    while rig.revoked.lock().unwrap().len() < 2 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!rig.connector.is_active());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(rig.challenges(), 9);
}

/// Tunnels past the limit or for a folder that is not shared are
/// refused; the old plaintext frames are refused too; a malformed
/// frame ends the connection, which comes back with a fresh challenge.
#[test]
fn tunnels_are_refused_past_the_limit_and_a_bad_frame_reconnects() {
    let rig = rig(Duration::from_secs(5));
    rig.connect();
    let mut cloud = rig.accept();
    let other = uuid::Uuid::new_v4().to_string();
    let answer = send(
        &mut cloud,
        json!({"type": "tunnel_open", "stream": "x", "folder_id": other}),
    );
    assert_eq!(
        answer,
        json!({"type": "tunnel_refused", "stream": "x", "error": "folder_unavailable"})
    );
    for n in 0..MAX_TUNNELS {
        let answer = send(
            &mut cloud,
            json!({"type": "tunnel_open", "stream": format!("s{n}"), "folder_id": rig.folder}),
        );
        assert_eq!(answer["type"], "tunnel_opened", "{answer}");
    }
    rig.until("every tunnel", |s| s.tunnels == MAX_TUNNELS);
    let answer = send(
        &mut cloud,
        json!({"type": "tunnel_open", "stream": "over", "folder_id": rig.folder}),
    );
    assert_eq!(answer["error"], "tunnel_limit");
    assert_eq!(
        send(&mut cloud, json!({"type": "file", "id": 7}))["error"],
        "not_allowed"
    );
    assert_eq!(
        send(&mut cloud, json!({"type": "exec_open", "session": "e"}))["type"],
        "exec_failed"
    );
    let challenges = rig.challenges();
    runtime().block_on(async {
        cloud
            .send(Message::Text("not a frame".into()))
            .await
            .unwrap()
    });
    let _again = rig.accept();
    assert_eq!(rig.challenges(), challenges + 1);
    assert_eq!(rig.connector.status().tunnels, 0);
    rig.connector.stop();
}

/// A Cloud that stops answering is left once the silence lasts, and one
/// whose socket closes unexpectedly is called again; each time with a
/// fresh challenge.
#[test]
fn a_silent_or_closed_socket_is_called_again_with_a_fresh_challenge() {
    let rig = rig(Duration::from_millis(300));
    rig.connect();
    let silent = rig.accept();
    let _second = rig.accept();
    assert_eq!(rig.challenges(), 2);
    drop(silent);
    drop(_second);
    let _third = rig.accept();
    assert_eq!(rig.challenges(), 3);
    assert!(rig.revoked.lock().unwrap().is_empty());
    rig.connector.stop();
}

/// `follows system sleep: drops the socket on suspend and reconnects at
/// once on wake`. Retries come every 50 ms, yet none while asleep; the
/// next test shows a wake does not wait out the backoff.
#[test]
fn system_sleep_drops_the_socket_and_a_wake_reconnects_at_once() {
    let rig = rig(Duration::from_secs(30));
    rig.connect();
    let mut first = rig.accept();
    rig.connector.suspend();
    assert_eq!(rig.connector.status().state, State::Offline);
    assert!(rig.connector.is_active());
    // The Cloud sees the socket close at once, long before its silence
    // would end it.
    let closed = runtime().block_on(async {
        let closing = async {
            loop {
                match first.next().await {
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                    Some(Ok(_)) => {}
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(5), closing)
            .await
            .is_ok()
    });
    assert!(closed, "suspend closes the socket");
    // Asleep: no attempt, whatever the backoff.
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(rig.challenges(), 1);
    assert_eq!(rig.connector.status().state, State::Offline);
    rig.connector.wake();
    let _second = rig.accept();
    assert_eq!(rig.challenges(), 2);
    assert_eq!(rig.connector.status().state, State::Online);
    rig.connector.stop();
}

/// `wake` on a network change: a connection waiting out its backoff
/// tries again at once; a live one is left alone.
#[test]
fn a_wake_cuts_the_backoff_short_and_leaves_a_live_connection_alone() {
    let rig = rig_retrying(Duration::from_secs(30), Duration::from_secs(60));
    rig.connect();
    let first = rig.accept();
    rig.connector.wake();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(rig.challenges(), 1, "a live connection is left alone");
    assert_eq!(rig.connector.status().state, State::Online);
    drop(first);
    rig.until("offline", |s| s.state == State::Offline);
    rig.connector.wake();
    let _second = rig.accept();
    assert_eq!(rig.challenges(), 2);
    rig.connector.stop();
}

/// Close 4005: the Cloud no longer serves this protocol, so the
/// connection stops and asks for an update instead of retrying.
#[test]
fn the_cloud_asking_for_an_update_stops_the_connection() {
    let rig = rig(Duration::from_secs(5));
    rig.connect();
    let mut cloud = rig.accept();
    runtime().block_on(async {
        cloud
            .send(Message::Close(Some(
                tokio_tungstenite::tungstenite::protocol::CloseFrame {
                    code: CloseCode::from(CLOSE_UNSUPPORTED),
                    reason: "".into(),
                },
            )))
            .await
            .unwrap()
    });
    rig.until("outdated", |s| s.state == State::Outdated);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!rig.connector.is_active());
    assert_eq!(rig.challenges(), 1);
    assert!(rig.revoked.lock().unwrap().is_empty());
}

#[test]
fn a_gateway_outside_the_family_is_never_dialled() {
    let deployment = "https://api.puppyone.ai/api/v1";
    assert_eq!(
        device_socket_url(deployment, DEVICE, None)
            .unwrap()
            .as_str(),
        format!("wss://api.puppyone.ai/api/v1/hosts/devices/{DEVICE}/connect")
    );
    let named = format!("https://gw.puppyone.ai/api/v1/hosts/devices/{DEVICE}/connect");
    assert_eq!(
        device_socket_url(deployment, DEVICE, Some(&named))
            .unwrap()
            .scheme(),
        "wss"
    );
    for bad in [
        format!("https://gw.example.com/api/v1/hosts/devices/{DEVICE}/connect"),
        "https://gw.puppyone.ai/api/v1/hosts/devices/other/connect".to_owned(),
        format!("https://gw.puppyone.ai/api/v1/hosts/devices/{DEVICE}/connect?x=1"),
    ] {
        assert!(
            device_socket_url(deployment, DEVICE, Some(&bad)).is_none(),
            "{bad}"
        );
    }
}

#[test]
fn discovery_renews_a_lease_but_cannot_serve_even_an_old_registered_folder() {
    let rig = rig(Duration::from_secs(5));
    rig.connector.announce(rig.owner.clone());
    let mut cloud = rig.accept();
    let answer = send(
        &mut cloud,
        json!({"type": "tunnel_open", "stream": "old", "folder_id": rig.folder}),
    );
    assert_eq!(
        answer,
        json!({"type": "tunnel_refused", "stream": "old", "error": "folder_unavailable"})
    );
    assert_eq!(rig.connector.status().tunnels, 0);
    assert_eq!(rig.connector.status().state, State::Online);
    rig.connector.stop();
}

#[test]
fn challenge_reads_both_error_envelopes_and_ignores_ambiguous_refusals() {
    for key in ["detail", "data"] {
        let value = json!({(key): {"code":"clock_skew", "server_time":1234}});
        let refusal = Refused::from_response(403, &value);
        assert_eq!(refusal.code.as_deref(), Some("clock_skew"));
        assert_eq!(refusal.server_time, Some(1234));
    }
    for value in [
        json!({"message":"device_revoked"}),
        json!({"data":{"code":"device_revoked"},"detail":{"code":"different"}}),
    ] {
        assert!(Refused::from_response(403, &value).code.is_none());
    }
}

#[test]
fn a_terminal_close_before_ready_must_not_be_retried() {
    for (code, expected) in [
        (CLOSE_REVOKED, State::Off),
        (CLOSE_UNSUPPORTED, State::Outdated),
    ] {
        let rig = rig(Duration::from_secs(5));
        rig.connect();
        let end = rig.ends.recv_timeout(Duration::from_secs(10)).unwrap();
        runtime().block_on(async move {
            let mut cloud = tokio_tungstenite::accept_async(end).await.unwrap();
            let _hello = next(&mut cloud).await;
            cloud
                .send(Message::Close(Some(
                    tokio_tungstenite::tungstenite::protocol::CloseFrame {
                        code: CloseCode::from(code),
                        reason: "".into(),
                    },
                )))
                .await
                .unwrap();
        });
        rig.until("terminal close", |s| s.state == expected);
        assert!(!rig.connector.is_active());
        assert_eq!(rig.challenges(), 1);
    }
}
